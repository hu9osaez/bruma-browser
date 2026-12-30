//! The button of the downloads and the short list under it, which has the ones of this run. It only shows them: what its
//! controls do are commands of the browser.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use serde_json::{Value, json};

use bruma_core::language;

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::browser::dock::Shown;
use crate::downloads::Download;
use crate::downloads::row::{self, Hands, can_open, is_same_row};
use crate::ui::button::HandButton;
use crate::ui::chosen::Row;
use crate::ui::layout::{activate, popover_background};
use crate::ui::list::Parts;
use crate::window::bar::{BarButton, Ring, closes_with, open_under};

const WIDTH: f64 = 380.0;
const ROW: f64 = 56.0;
const FOOTER: f64 = 44.0;
const MARGIN: f64 = 16.0;
/// What the table leaves above the first row and under the last.
const EDGES: f64 = 20.0;
/// With more, the list scrolls.
const MOST_ROWS: usize = 6;
/// The size of the arrow inside the ring.
const ARROW: f64 = 8.0;

pub struct Ivars {
    browser: Retained<Browser>,
    button: Retained<BarButton>,
    popover: Retained<NSPopover>,
    table: Retained<Table>,
    hands: Retained<Hands>,
    rows: RefCell<Vec<Download>>,
    /// What changes in each row while it runs, by the number of its download.
    cells: RefCell<HashMap<usize, Parts>>,
    label: RefCell<String>,
    /// Closes it when it opened on its own. Without one, somebody opened it.
    clock: RefCell<Option<Retained<NSTimer>>>,
    /// While it fades away AppKit says that it is still there.
    is_closing: Cell<bool>,
    /// A file came meanwhile, and it has to come back for this long.
    returns: Cell<Option<Duration>>,
}

#[derive(Default)]
struct TableIvars {
    /// Which rows open something.
    opens: RefCell<Vec<bool>>,
    /// The button of the mouse went down in the chosen row, and is still down.
    is_held: Cell<bool>,
}

define_class!(
    /// A table where Return does the same as a click. It takes its clicks itself, because AppKit only makes an action of
    /// them while the window has the keyboard, and else they are lost without a word.
    // SAFETY: NSTableView has no subclassing requirements, and `Table` does not implement `Drop`.
    #[unsafe(super(NSTableView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TableIvars]
    struct Table;

    impl Table {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        /// AppKit asks the view under the mouse whether it takes the first click. The buttons keep theirs.
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> Option<Retained<NSView>> {
            let hit: Option<Retained<NSView>> = unsafe { msg_send![super(self), hitTest: point] };
            if hit.as_ref().is_none_or(|view| view.downcast_ref::<HandButton>().is_some()) {
                hit
            } else {
                Some(Retained::into_super(Retained::into_super(Retained::into_super(self.retain()))))
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if let Some(window) = self.window() {
                window.makeFirstResponder(Some(self));
            }
            let row = self.row_under(event);
            if let Some(row) = row {
                let only = NSIndexSet::indexSetWithIndex(row as usize);
                self.selectRowIndexes_byExtendingSelection(&only, false);
            }
            self.ivars().is_held.set(row.is_some());
        }

        /// The chosen row moves when a file comes meanwhile, and then the one under the mouse is another.
        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let is_held = self.ivars().is_held.take();
            if is_held && self.row_under(event) == Some(self.selectedRow()) {
                self.open_selected();
            }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let key = event.charactersIgnoringModifiers().unwrap_or_default().to_string();
            // Return, and the one of the numbers.
            if ["\r", "\u{3}"].contains(&key.as_str()) {
                self.open_selected();
            } else {
                // SAFETY: the signature of the same method of NSTableView.
                let _: () = unsafe { msg_send![super(self), keyDown: event] };
            }
        }

        #[unsafe(method(resetCursorRects))]
        fn hand(&self) {
            for (row, _) in self.ivars().opens.borrow().iter().enumerate().filter(|(_, opens)| **opens) {
                let rect = self.rectOfRow(row as NSInteger);
                self.addCursorRect_cursor(rect, &NSCursor::pointingHandCursor());
            }
        }
    }
);

impl Table {
    /// `None` below the last one.
    fn row_under(&self, event: &NSEvent) -> Option<NSInteger> {
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        Some(self.rowAtPoint(point)).filter(|row| *row >= 0)
    }

    fn open_selected(&self) {
        // SAFETY: the target of the table implements the action.
        unsafe { self.sendAction_to(Some(sel!(openSelected:)), self.target().as_deref()) };
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `DownloadList` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct DownloadList;

    unsafe impl NSObjectProtocol for DownloadList {}

    unsafe impl NSControlTextEditingDelegate for DownloadList {}

    unsafe impl NSTableViewDataSource for DownloadList {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            self.ivars().rows.borrow().len() as NSInteger
        }
    }

    unsafe impl NSTableViewDelegate for DownloadList {
        #[unsafe(method_id(tableView:rowViewForRow:))]
        fn row_view(&self, _table: &NSTableView, _row: NSInteger) -> Option<Retained<NSTableRowView>> {
            Some(Retained::into_super(Row::new(self.mtm())))
        }

        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view(&self, _table: &NSTableView, _column: Option<&NSTableColumn>, row: NSInteger) -> Option<Retained<NSView>> {
            self.cell(row as usize)
        }
    }

    unsafe impl NSPopoverDelegate for DownloadList {
        #[unsafe(method(popoverWillClose:))]
        fn popover_closes(&self, _notification: &NSNotification) {
            self.ivars().is_closing.set(true);
        }

        #[unsafe(method(popoverDidClose:))]
        fn popover_closed(&self, _notification: &NSNotification) {
            self.ivars().is_closing.set(false);
            self.stop_clock();
            // The next time another file is in the row that somebody chose.
            // SAFETY: the table takes any sender.
            unsafe { self.ivars().table.deselectAll(None) };
            self.refresh();
            if let Some(time) = self.ivars().returns.take() {
                self.show_briefly(time);
            }
        }
    }

    impl DownloadList {
        #[unsafe(method(show:))]
        fn show_list(&self, _sender: &AnyObject) {
            self.browser().run_from_window(Command::ToggleDownloadList);
        }

        #[unsafe(method(showAll:))]
        fn show_all(&self, _sender: &AnyObject) {
            self.close();
            self.browser().run_from_window(Command::ShowDownloads);
        }

        #[unsafe(method(openSelected:))]
        fn open_selected(&self, table: &NSTableView) {
            self.open_row(table.selectedRow());
        }
    }
);

impl DownloadList {
    pub fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        // SAFETY: the signature of NSView's initializer.
        let table: Retained<Table> = unsafe {
            msg_send![
                super(Table::alloc(mtm).set_ivars(TableIvars::default())),
                init
            ]
        };
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            // Its action needs the list, which does not exist yet.
            button: BarButton::new(None, sel!(show:), mtm),
            popover: NSPopover::new(mtm),
            table,
            hands: Hands::new(browser),
            rows: RefCell::default(),
            cells: RefCell::default(),
            label: RefCell::default(),
            clock: RefCell::default(),
            is_closing: Cell::default(),
            returns: Cell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.fill();
        this
    }

    fn fill(&self) {
        let iv = self.ivars();
        let mtm = self.mtm();
        let name = ns_string!("downloads");
        let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), name);
        column.setWidth(WIDTH);
        iv.table.addTableColumn(&column);
        iv.table.setHeaderView(None);
        iv.table.setStyle(NSTableViewStyle::Inset);
        iv.table.setRowHeight(ROW);
        iv.table.setIntercellSpacing(NSSize::ZERO);
        iv.table.setBackgroundColor(&NSColor::clearColor());
        iv.table
            .setAccessibilityLabel(Some(&say!("common.downloads")));
        // SAFETY: `DownloadList` implements the actions, and lives as long as the app.
        unsafe {
            iv.table.setDataSource(Some(ProtocolObject::from_ref(self)));
            iv.table.setDelegate(Some(ProtocolObject::from_ref(self)));
            iv.table.setTarget(Some(self));
            iv.button.setTarget(Some(self));
        }

        let content = popover_background(mtm);
        content.setFrameSize(NSSize::new(WIDTH, ROW + EDGES + FOOTER));
        let scroll = NSScrollView::new(mtm);
        scroll.setFrame(NSRect::new(
            NSPoint::new(0.0, FOOTER),
            NSSize::new(WIDTH, ROW + EDGES),
        ));
        scroll.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        scroll.setDrawsBackground(false);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDocumentView(Some(&iv.table));

        let all = HandButton::new(&t!("downloads.show_all"), self, sel!(showAll:), mtm);
        all.sizeToFit();
        let own = all.frame().size;
        all.setFrameOrigin(NSPoint::new(
            WIDTH - own.width - MARGIN,
            (FOOTER - own.height) / 2.0,
        ));
        content.addSubview(&scroll);
        content.addSubview(&all);

        let controller = NSViewController::new(mtm);
        controller.setView(&content);
        iv.popover.setContentViewController(Some(&controller));
        iv.popover.setDelegate(Some(ProtocolObject::from_ref(self)));
    }

    fn browser(&self) -> &Browser {
        &self.ivars().browser
    }

    pub fn button(&self) -> Option<Retained<BarButton>> {
        let iv = self.ivars();
        let is_wanted = iv.popover.isShown() || self.browser().downloads().are_recent();
        is_wanted.then(|| iv.button.clone())
    }

    pub fn toggle(&self) -> Result<(), &'static str> {
        let iv = self.ivars();
        if iv.popover.isShown() {
            self.close();
            return Ok(());
        }
        let button = self.button().ok_or("no recent downloads")?;
        self.open_from(&button, closes_with(self.browser()));
        self.refresh();
        if let Some(window) = iv.table.window() {
            window.makeFirstResponder(Some(&iv.table));
        }
        Ok(())
    }

    fn open_from(&self, button: &BarButton, behavior: NSPopoverBehavior) {
        let popover = &self.ivars().popover;
        self.resize();
        if self.browser().is_automated() {
            self.browser().window().orderFrontRegardless();
        }
        popover.setBehavior(behavior);
        open_under(popover, button);
    }

    /// For a file that comes. It takes neither the keys nor a click from the page, and goes away on its own.
    /// Not at once: whoever says yes to a question still has its sheet, and the button of a list that closes is not done.
    pub fn show_briefly(&self, time: Duration) {
        let this = self.retain();
        let show = RcBlock::new(move |_| this.show_now(time));
        // SAFETY: the main thread schedules the timer and runs it.
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.0, false, &show) };
    }

    fn show_now(&self, time: Duration) {
        let iv = self.ivars();
        if iv.is_closing.get() {
            return iv.returns.set(Some(time));
        }
        let is_open = iv.popover.isShown();
        let is_brief = iv.clock.borrow().is_some();
        if is_open && !is_brief {
            return;
        }
        if !is_open {
            let window = self.browser().window();
            let is_there = window.isVisible() && window.attachedSheet().is_none();
            let button = self.button().filter(|button| button.window().is_some());
            let Some(button) = button.filter(|_| is_there) else {
                return;
            };
            // Else AppKit takes the keys from the page, or from the address, to give them to the list.
            iv.table.setRefusesFirstResponder(true);
            self.open_from(&button, NSPopoverBehavior::ApplicationDefined);
            iv.table.setRefusesFirstResponder(false);
        }
        self.start_clock(time);
        self.refresh();
    }

    fn start_clock(&self, time: Duration) {
        self.stop_clock();
        let this = self.retain();
        let end = RcBlock::new(move |_| {
            if this.has_pointer() {
                this.start_clock(time);
            } else {
                this.close();
            }
        });
        // SAFETY: the main thread schedules the timer and runs it.
        let clock = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(time.as_secs_f64(), false, &end)
        };
        self.ivars().clock.replace(Some(clock));
    }

    fn stop_clock(&self) {
        if let Some(clock) = self.ivars().clock.take() {
            clock.invalidate();
        }
    }

    /// Somebody is about to press something in it. The pointer of who runs a test is not in the test.
    fn has_pointer(&self) -> bool {
        let window = self.ivars().table.window();
        !self.browser().is_automated()
            && window.is_some_and(|window| {
                let frame = window.frame();
                let at = NSEvent::mouseLocation();
                (frame.min().x..frame.max().x).contains(&at.x)
                    && (frame.min().y..frame.max().y).contains(&at.y)
            })
    }

    pub fn close(&self) {
        // SAFETY: the popover takes any sender.
        unsafe { self.ivars().popover.performClose(None) };
    }

    pub fn refresh(&self) {
        let iv = self.ivars();
        let new = self.browser().downloads().of_this_run().into_iter();
        let new: Vec<_> = new.map(Download::looked_at).collect();
        let is_open = iv.popover.isShown();
        if is_open && new.is_empty() {
            // Its button goes away. This comes back here once it is closed.
            iv.rows.take();
            return iv.popover.close();
        }
        // Nobody asked to see it when it opens on its own.
        if is_open && iv.clock.borrow().is_none() {
            self.browser().downloads().were_seen();
        }
        self.show_button();
        let is_same = {
            let old = iv.rows.borrow();
            let same = old.iter().zip(&new).all(|(old, new)| is_same_row(old, new));
            old.len() == new.len() && same
        };
        let selected = self.id_at(iv.table.selectedRow());
        let opens = new.iter().map(can_open).collect();
        let place = new.iter().position(|one| Some(one.id) == selected);
        iv.rows.replace(new);
        if !is_open {
            // It has no rows until it opens.
            iv.cells.take();
            return;
        }
        if is_same && !iv.cells.borrow().is_empty() {
            for one in iv.rows.borrow().iter() {
                if let Some(parts) = iv.cells.borrow().get(&one.id) {
                    row::update(parts, one);
                }
            }
            return;
        }
        iv.table.ivars().opens.replace(opens);
        iv.cells.take();
        iv.table.reloadData();
        if let Some(place) = place {
            let place = NSIndexSet::indexSetWithIndex(place);
            iv.table
                .selectRowIndexes_byExtendingSelection(&place, false);
        }
        self.resize();
    }

    fn show_button(&self) {
        let iv = self.ivars();
        let shown = self.browser().running_now();
        let has_failed = self.browser().downloads().has_failed();
        let label = match shown {
            Some(Shown { running, percent }) => {
                let how_far =
                    percent.map_or_else(|| t!("downloads.running").into(), language::percent);
                match running {
                    1 => t!("downloads.button_one", how_far = how_far),
                    n => t!("downloads.button_many", count = n, how_far = how_far),
                }
            }
            None if has_failed => t!("downloads.button_failed"),
            None => t!("common.downloads"),
        };
        let label = label.into_owned();
        let is_running = shown.is_some();
        if iv.label.replace(label.clone()) != label {
            let label = NSString::from_str(&label);
            let symbol = if is_running {
                ns_string!("arrow.down")
            } else {
                ns_string!("arrow.down.circle")
            };
            let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(symbol, None);
            let small = NSImageSymbolConfiguration::configurationWithPointSize_weight(
                ARROW,
                // SAFETY: AppKit defines the weight.
                unsafe { NSFontWeightBold },
            );
            let image = if is_running {
                image.and_then(|image| image.imageWithSymbolConfiguration(&small))
            } else {
                image
            };
            iv.button.dress(image.as_deref(), &label);
        }
        iv.button.set_ring(shown.map(|shown| {
            let part = |percent| Ring::Part(f64::from(percent) / 100.0);
            shown.percent.map_or(Ring::Unknown, part)
        }));
        iv.button.set_badge(if has_failed { "!" } else { "" });
        self.browser().place_buttons();
    }

    /// What a test wants to know: null without a button.
    pub fn shown(&self) -> Value {
        let iv = self.ivars();
        self.button().map_or(Value::Null, |_| {
            json!({
                "label": *iv.label.borrow(),
                "failed": self.browser().downloads().has_failed(),
                "open": iv.popover.isShown(),
            })
        })
    }

    pub fn open_view(&self) -> Option<Retained<NSView>> {
        let popover = &self.ivars().popover;
        let content = popover.contentViewController();
        content.filter(|_| popover.isShown()).map(|it| it.view())
    }

    fn resize(&self) {
        let rows = self.browser().downloads().of_this_run().len();
        let height = ROW * rows.clamp(1, MOST_ROWS) as f64 + EDGES + FOOTER;
        let popover = &self.ivars().popover;
        popover.setContentSize(NSSize::new(WIDTH, height));
    }

    fn id_at(&self, row: NSInteger) -> Option<usize> {
        let rows = self.ivars().rows.borrow();
        Some(rows.get(usize::try_from(row).ok()?)?.id)
    }

    fn cell(&self, row: usize) -> Option<Retained<NSView>> {
        let one = self.ivars().rows.borrow().get(row).cloned()?;
        let (row, parts) = self.ivars().hands.row(&one, false);
        // The table gives it its size, and its colors when it is selected.
        let cell = NSTableCellView::new(self.mtm());
        row.setTranslatesAutoresizingMaskIntoConstraints(false);
        cell.addSubview(&row);
        // SAFETY: the name is in the cell, which is what keeps it.
        unsafe { cell.setTextField(parts.texts.first().map(|name| &**name)) };
        activate(&[
            row.leadingAnchor()
                .constraintEqualToAnchor(&cell.leadingAnchor()),
            row.trailingAnchor()
                .constraintEqualToAnchor(&cell.trailingAnchor()),
            row.centerYAnchor()
                .constraintEqualToAnchor(&cell.centerYAnchor()),
        ]);
        self.ivars().cells.borrow_mut().insert(one.id, parts);
        Some(Retained::into_super(cell))
    }

    fn open_row(&self, row: NSInteger) {
        let can = usize::try_from(row)
            .ok()
            .and_then(|row| self.ivars().rows.borrow().get(row).cloned())
            .is_some_and(|one| can_open(&one));
        if can && let Some(id) = self.id_at(row) {
            // What opens is under it, or in another app.
            self.close();
            self.browser().run_from_window(Command::OpenDownload(id));
        }
    }
}
