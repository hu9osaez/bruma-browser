//! The button of the downloads and the short list under it, which has the ones of this run. It only shows them: what its
//! controls do are commands of the browser.

use std::cell::RefCell;
use std::collections::HashMap;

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
use crate::ui::layout::activate;
use crate::ui::list::Parts;
use crate::window::bar::{BarButton, Ring, closes_with, open_under};

const WIDTH: f64 = 380.0;
const ROW: f64 = 54.0;
const FOOTER: f64 = 44.0;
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
    /// What the table shows.
    rows: RefCell<Vec<Download>>,
    /// What changes in each row while it runs, by the number of its download.
    cells: RefCell<HashMap<usize, Parts>>,
    /// What the button says.
    label: RefCell<String>,
}

define_class!(
    /// A table where Return does the same as a click.
    // SAFETY: NSTableView has no subclassing requirements, and `Table` does not implement `Drop`.
    #[unsafe(super(NSTableView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RefCell<Vec<bool>>]
    struct Table;

    impl Table {
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let key = event.charactersIgnoringModifiers().unwrap_or_default().to_string();
            // Return, and the one of the numbers.
            if ["\r", "\u{3}"].contains(&key.as_str()) {
                // SAFETY: the target of the table implements the action.
                unsafe { self.sendAction_to(Some(sel!(openSelected:)), self.target().as_deref()) };
            } else {
                // SAFETY: the signature of the same method of NSTableView.
                let _: () = unsafe { msg_send![super(self), keyDown: event] };
            }
        }

        /// Its ivars say which rows open something.
        #[unsafe(method(resetCursorRects))]
        fn hand(&self) {
            for (row, _) in self.ivars().borrow().iter().enumerate().filter(|(_, opens)| **opens) {
                let rect = self.rectOfRow(row as NSInteger);
                self.addCursorRect_cursor(rect, &NSCursor::pointingHandCursor());
            }
        }
    }
);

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
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view(&self, _table: &NSTableView, _column: Option<&NSTableColumn>, row: NSInteger) -> Option<Retained<NSView>> {
            self.cell(row as usize)
        }
    }

    unsafe impl NSPopoverDelegate for DownloadList {
        #[unsafe(method(popoverDidClose:))]
        fn popover_closed(&self, _notification: &NSNotification) {
            self.refresh();
        }
    }

    impl DownloadList {
        #[unsafe(method(show:))]
        fn show_list(&self, _sender: &AnyObject) {
            self.run(Command::ToggleDownloadList);
        }

        #[unsafe(method(showAll:))]
        fn show_all(&self, _sender: &AnyObject) {
            self.close();
            self.run(Command::ShowDownloads);
        }

        #[unsafe(method(open:))]
        fn open(&self, table: &NSTableView) {
            // Below the last row there is none.
            self.open_row(table.clickedRow());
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
        let table: Retained<Table> =
            unsafe { msg_send![super(Table::alloc(mtm).set_ivars(RefCell::default())), init] };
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
            iv.table.setAction(Some(sel!(open:)));
            iv.button.setTarget(Some(self));
            iv.button.setAction(Some(sel!(show:)));
        }

        // The popover lets through what is behind it, and over a white page nobody could read white text.
        let content = NSBox::new(mtm);
        content.setBoxType(NSBoxType::Custom);
        content.setBorderWidth(0.0);
        content.setContentViewMargins(NSSize::ZERO);
        content.setFillColor(&NSColor::windowBackgroundColor());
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
        center(&all, FOOTER / 2.0);
        content.addSubview(&scroll);
        content.addSubview(&all);

        let controller = NSViewController::new(mtm);
        controller.setView(&content);
        iv.popover.setContentViewController(Some(&controller));
        iv.popover.setBehavior(closes_with(self.browser()));
        iv.popover.setDelegate(Some(ProtocolObject::from_ref(self)));
    }

    fn browser(&self) -> &Browser {
        &self.ivars().browser
    }

    /// Not while it has nothing new to say.
    pub fn button(&self) -> Option<Retained<BarButton>> {
        let iv = self.ivars();
        let is_wanted = iv.popover.isShown() || self.browser().downloads().are_recent();
        is_wanted.then(|| iv.button.clone())
    }

    /// Opens the list under its button, or closes it.
    pub fn toggle(&self) -> Result<(), &'static str> {
        let iv = self.ivars();
        if iv.popover.isShown() {
            self.close();
            return Ok(());
        }
        let button = self.button().ok_or("no recent downloads")?;
        self.resize();
        if self.browser().is_automated() {
            self.browser().window().orderFrontRegardless();
        }
        open_under(&iv.popover, &button);
        self.refresh();
        if let Some(window) = iv.table.window() {
            window.makeFirstResponder(Some(&iv.table));
        }
        Ok(())
    }

    pub fn close(&self) {
        // SAFETY: the popover takes any sender.
        unsafe { self.ivars().popover.performClose(None) };
    }

    /// Shows the downloads as they are now.
    pub fn refresh(&self) {
        let iv = self.ivars();
        let new = self.browser().downloads().all();
        let is_open = iv.popover.isShown();
        if is_open && new.is_empty() {
            // Its button goes away. This comes back here once it is closed.
            iv.rows.take();
            return iv.popover.close();
        }
        if is_open {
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
        iv.table.ivars().replace(opens);
        iv.cells.take();
        iv.table.reloadData();
        if let Some(place) = place {
            let place = NSIndexSet::indexSetWithIndex(place);
            iv.table
                .selectRowIndexes_byExtendingSelection(&place, false);
        }
        self.resize();
    }

    /// While something runs it is a ring, and else the usual symbol.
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

    /// What is in the popover, while it is open.
    pub fn open_view(&self) -> Option<Retained<NSView>> {
        let popover = &self.ivars().popover;
        let content = popover.contentViewController();
        content.filter(|_| popover.isShown()).map(|it| it.view())
    }

    fn resize(&self) {
        let rows = self.browser().downloads().all().len();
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
        if let Some(id) = self.id_at(row) {
            self.run(Command::OpenDownload(id));
        }
    }

    fn run(&self, command: Command) {
        self.browser().run_from_window(command);
    }
}

fn center(view: &NSView, y: f64) {
    let size = view.frame().size;
    view.setFrameOrigin(NSPoint::new(
        (WIDTH - size.width) / 2.0,
        y - size.height / 2.0,
    ));
}
