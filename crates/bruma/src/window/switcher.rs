//! The panel that looks for an open tab and goes to it. It exists only while it is open.
//!
//! It reads what the tabs already say of themselves, so looking for one that sleeps does not wake it.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::tabs::open_tabs::{self, OpenTab};

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::page::tab::address_to_show;
use crate::page::web_tab::WebTab;
use crate::ui::chosen::Row as RowView;
use crate::ui::theme;
use crate::window::suggestions::{self, BORDER, List, back, say, short};

const WIDTH: f64 = 600.0;
/// Between the panel and the sides of the page, in a narrow window.
const SIDE: f64 = 20.0;
/// Between the panel and the top of the page. Below zero it goes into the bar, where no page can draw.
const TOP: f64 = -8.0;
const FIELD: f64 = 44.0;
const ROW: f64 = 32.0;
/// With more, the list scrolls.
const MOST_ROWS: usize = 8;
const MARGIN: f64 = 8.0;
/// Between the field and the list.
const GAP: f64 = 4.0;
const ICON: f64 = 18.0;

/// A tab in the list.
#[derive(Clone, PartialEq)]
pub struct Row {
    web: Retained<WebTab>,
    pub title: String,
    pub address: String,
    is_asleep: bool,
}

pub struct Ivars {
    browser: Retained<Browser>,
    window: Retained<KeyPanel>,
    field: Retained<NSTextField>,
    /// Around the icon and the field.
    around: Retained<NSBox>,
    icon: Retained<NSImageView>,
    nothing: Retained<NSTextField>,
    scroll: Retained<NSScrollView>,
    table: Retained<List>,
    rows: RefCell<Vec<Row>>,
}

impl Browser {
    pub fn toggle_switcher(&self) -> Result<(), &'static str> {
        if self.close_switcher() {
            return Ok(());
        }
        if self.window().attachedSheet().is_some() {
            return Err("a question is open");
        }
        let switcher = Switcher::new(self);
        self.switcher().replace(Some(switcher.clone()));
        switcher.open();
        Ok(())
    }

    /// Whatever had the focus of the window gets the keyboard back. Returns whether the panel was open.
    pub fn close_switcher(&self) -> bool {
        let switcher = self.switcher().take();
        let was_open = switcher.is_some();
        if let Some(switcher) = switcher {
            switcher.close();
            // One of its own keys may be what closes it, and AppKit still has to come back from there.
            let _ = Retained::autorelease_ptr(switcher);
        }
        was_open
    }

    /// The tabs may have changed.
    pub fn refresh_switcher(&self) {
        let switcher = self.switcher().borrow().clone();
        if let Some(switcher) = switcher {
            switcher.refresh();
        }
    }

    /// `None` while it is closed.
    pub fn switcher_window(&self) -> Option<Retained<NSWindow>> {
        let switcher = self.switcher().borrow();
        let window = switcher.as_ref()?.ivars().window.clone();
        Some(Retained::into_super(Retained::into_super(window)))
    }

    fn tabs_with(&self, text: &str) -> Vec<Row> {
        let (tabs, front) = self.tabs();
        let open = tabs.iter().enumerate().map(|(index, tab)| OpenTab {
            title: tab.label().to_string(),
            address: address_to_show(&tab.url().to_string()),
            seen: tab.seen,
            is_front: index == front,
        });
        let open: Vec<_> = open.collect();
        let found = open_tabs::find(&open, text).into_iter();
        let row = |index: usize| Row {
            web: tabs[index].web.clone(),
            title: open[index].title.clone(),
            address: open[index].address.clone(),
            is_asleep: tabs[index].page().is_none(),
        };
        found.map(row).collect()
    }
}

define_class!(
    /// AppKit gives the keyboard to no window without a title.
    // SAFETY: NSPanel has no subclassing requirements, and `KeyPanel` does not implement `Drop`.
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    struct KeyPanel;

    impl KeyPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }
    }
);

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Switcher` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Switcher;

    unsafe impl NSObjectProtocol for Switcher {}

    unsafe impl NSControlTextEditingDelegate for Switcher {
        #[unsafe(method(controlTextDidChange:))]
        fn text_changed(&self, _notification: &NSNotification) {
            self.look();
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn key(&self, _control: &NSControl, _editor: &NSTextView, action: Sel) -> bool {
            self.press(action)
        }
    }

    unsafe impl NSTextFieldDelegate for Switcher {}

    unsafe impl NSWindowDelegate for Switcher {
        /// Somebody went somewhere else.
        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _notification: &NSNotification) {
            self.ivars().browser.close_switcher();
        }
    }

    unsafe impl NSTableViewDataSource for Switcher {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            self.ivars().rows.borrow().len() as NSInteger
        }
    }

    unsafe impl NSTableViewDelegate for Switcher {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view(&self, _table: &NSTableView, _column: Option<&NSTableColumn>, row: NSInteger) -> Option<Retained<NSView>> {
            let row = self.ivars().rows.borrow().get(row as usize).cloned();
            row.map(|row| cell(&row, self.mtm()))
        }

        #[unsafe(method_id(tableView:rowViewForRow:))]
        fn row_view(&self, _table: &NSTableView, _row: NSInteger) -> Option<Retained<NSTableRowView>> {
            let row = RowView::new(self.mtm());
            Some(Retained::into_super(row))
        }
    }

    impl Switcher {
        #[unsafe(method(clicked:))]
        fn clicked(&self, table: &NSTableView) {
            if table.clickedRow() >= 0 {
                self.go();
            }
        }
    }
);

impl Switcher {
    fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        // SAFETY: the signature of NSWindow's designated initializer. `Ivars` owns the window, so closing it must not release it.
        let window: Retained<KeyPanel> = unsafe {
            let window: Retained<KeyPanel> = msg_send![
                KeyPanel::alloc(mtm),
                initWithContentRect: NSRect::ZERO,
                styleMask: NSWindowStyleMask::Borderless,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ];
            window.setReleasedWhenClosed(false);
            window
        };
        let table = List::new(mtm);
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            window,
            field: NSTextField::new(mtm),
            around: theme::filled(theme::PAPER, theme::CARD_RADIUS, mtm),
            icon: NSImageView::new(mtm),
            nothing: theme::label(&say!("switcher.none_found"), mtm),
            scroll: NSScrollView::new(mtm),
            table,
            rows: RefCell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.fill();
        this
    }

    fn fill(&self) {
        let iv = self.ivars();
        let mtm = self.mtm();
        iv.window.setOpaque(false);
        iv.window.setBackgroundColor(Some(&NSColor::clearColor()));
        iv.window.setHasShadow(true);
        iv.window.setHidesOnDeactivate(false);
        iv.window
            .setAccessibilityLabel(Some(&say!("switcher.title")));
        let back = back(mtm);
        iv.window.setContentView(Some(&back));

        iv.around.setBorderWidth(1.0);
        iv.around.setBorderColor(&theme::color(theme::EDGE));
        iv.icon.setImage(symbol("magnifyingglass").as_deref());
        iv.icon.setContentTintColor(Some(&theme::second()));
        iv.field.setBezeled(false);
        iv.field.setDrawsBackground(false);
        iv.field.setFocusRingType(NSFocusRingType::None);
        iv.field.setUsesSingleLineMode(true);
        iv.field.setTextColor(Some(&theme::text()));
        iv.field
            .setFont(Some(&NSFont::systemFontOfSize(theme::SECTION)));
        iv.field.setPlaceholderString(Some(&say!("switcher.hint")));
        iv.field
            .setAccessibilityLabel(Some(&say!("switcher.title")));
        iv.nothing.setTextColor(Some(&theme::second()));

        let column =
            NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), ns_string!("tab"));
        iv.table.addTableColumn(&column);
        iv.table.setHeaderView(None);
        iv.table.setStyle(NSTableViewStyle::Plain);
        iv.table.setBackgroundColor(&NSColor::clearColor());
        iv.table.setRowHeight(ROW);
        iv.table.setIntercellSpacing(NSSize::ZERO);
        iv.table.setRefusesFirstResponder(true);
        iv.table
            .setAccessibilityLabel(Some(&say!("switcher.open_tabs")));
        iv.scroll.setDrawsBackground(false);
        iv.scroll.setHasVerticalScroller(true);
        iv.scroll.setAutohidesScrollers(true);
        iv.scroll.setDocumentView(Some(&iv.table));
        let parts: [&NSView; 5] = [&iv.around, &iv.icon, &iv.field, &iv.nothing, &iv.scroll];
        for part in parts {
            back.addSubview(part);
        }
        // SAFETY: `Switcher` implements the action, and lives as long as its window.
        unsafe {
            iv.window.setDelegate(Some(ProtocolObject::from_ref(self)));
            iv.field.setDelegate(Some(ProtocolObject::from_ref(self)));
            iv.table.setDataSource(Some(ProtocolObject::from_ref(self)));
            iv.table.setDelegate(Some(ProtocolObject::from_ref(self)));
            iv.table.setTarget(Some(self));
            iv.table.setAction(Some(sel!(clicked:)));
        }
    }

    fn open(&self) {
        let Ivars {
            browser,
            window,
            field,
            ..
        } = self.ivars();
        self.look();
        // SAFETY: a panel that is in no other window.
        unsafe {
            browser
                .window()
                .addChildWindow_ordered(window, NSWindowOrderingMode::Above);
        }
        window.makeKeyWindow();
        window.makeFirstResponder(Some(field));
    }

    fn close(&self) {
        let Ivars {
            browser, window, ..
        } = self.ivars();
        // Not when the keyboard is already somewhere else.
        let had_keyboard = window.isKeyWindow();
        browser.window().removeChildWindow(window);
        window.orderOut(None);
        if had_keyboard {
            browser.window().makeKeyWindow();
        }
    }

    /// The tabs in the list, and which one is selected.
    pub fn shown(&self) -> (Vec<Row>, Option<usize>) {
        let row = self.ivars().table.selectedRow();
        (self.ivars().rows.borrow().clone(), row.try_into().ok())
    }

    /// Shows the tabs with the text of the field, the first one selected.
    fn look(&self) {
        let text = self.ivars().field.stringValue().to_string();
        self.show(self.ivars().browser.tabs_with(&text), 0);
    }

    /// The same tab stays selected while it is there.
    fn refresh(&self) {
        let text = self.ivars().field.stringValue().to_string();
        let new = self.ivars().browser.tabs_with(&text);
        let (old, row) = self.shown();
        if new != old {
            let row = row.unwrap_or(0);
            let same = |tab: &Row| old.get(row).is_some_and(|old| old.web == tab.web);
            let place = new.iter().position(same);
            self.show(new, place.unwrap_or(row));
        }
    }

    fn show(&self, rows: Vec<Row>, selected: usize) {
        let count = rows.len();
        self.ivars().rows.replace(rows);
        self.place(count);
        self.ivars().table.reloadData();
        if count > 0 {
            self.select(selected.min(count - 1));
        }
    }

    /// The top stays in its place while the list changes.
    fn place(&self, count: usize) {
        let iv = self.ivars();
        let page = iv.browser.page_on_screen();
        let width = WIDTH.min(page.size.width - 2.0 * SIDE);
        let list = count.clamp(1, MOST_ROWS) as f64 * ROW;
        let size = NSSize::new(width, FIELD + GAP + list + 2.0 * MARGIN);
        let corner = NSPoint::new(
            (page.origin.x + (page.size.width - width) / 2.0).round(),
            page.origin.y + page.size.height - TOP - size.height,
        );
        iv.window.setFrame_display(NSRect::new(corner, size), false);
        let rect = |x, y, width, height| {
            let corner = NSPoint::new(MARGIN + x - BORDER, MARGIN + y - BORDER);
            NSRect::new(corner, NSSize::new(width, height))
        };
        let inside = width - 2.0 * MARGIN;
        let field = list + GAP;
        iv.around.setFrame(rect(0.0, field, inside, FIELD));
        iv.icon
            .setFrame(rect(14.0, field + (FIELD - ICON) / 2.0, ICON, ICON));
        let text = iv.field.cell().map_or(22.0, |cell| cell.cellSize().height);
        iv.field.setFrame(rect(
            38.0,
            field + ((FIELD - text) / 2.0).round(),
            inside - 38.0 - 14.0,
            text,
        ));
        iv.scroll.setFrame(rect(0.0, 0.0, inside, list));
        iv.nothing
            .setFrame(rect(12.0, (ROW - 17.0) / 2.0, inside - 24.0, 17.0));
        iv.nothing.setHidden(count > 0);
        iv.scroll.setHidden(count == 0);
        for column in iv.table.tableColumns() {
            column.setWidth(inside);
        }
        iv.window.invalidateShadow();
    }

    /// Returns whether the key was for the list.
    fn press(&self, action: Sel) -> bool {
        if action == sel!(insertNewline:) {
            self.go();
        } else if action == sel!(cancelOperation:) {
            self.ivars().browser.close_switcher();
        } else if action == sel!(moveDown:) {
            self.step(true);
        } else if action == sel!(moveUp:) {
            self.step(false);
        } else {
            return false;
        }
        true
    }

    /// Past each end is the other one.
    fn step(&self, is_down: bool) {
        let (rows, row) = self.shown();
        if let Some(row) = row {
            let step = if is_down { 1 } else { rows.len() - 1 };
            self.select((row + step) % rows.len());
        }
    }

    fn select(&self, row: usize) {
        let Ivars {
            table,
            rows,
            window,
            ..
        } = self.ivars();
        let rows = rows.borrow().clone();
        table.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(row), false);
        table.scrollRowToVisible(row as NSInteger);
        let Row { title, address, .. } = &rows[row];
        say(&format!("{title}, {}", short(address)), window);
    }

    fn go(&self) {
        let (rows, row) = self.shown();
        let browser = &self.ivars().browser;
        if let Some(index) = row.and_then(|row| browser.index_of(&rows[row].web)) {
            browser.run_from_window(Command::SelectTab(index));
        } else {
            NSBeep();
        }
    }
}

/// The title, and at the end whether it sleeps and its address.
fn cell(row: &Row, mtm: MainThreadMarker) -> Retained<NSView> {
    let address = short(&row.address);
    // The label of a page without a title is its address.
    let (title, address) = match row.title == row.address {
        true => (address, None),
        false => (row.title.clone(), Some(address)),
    };
    let asleep = row.is_asleep.then(|| t!("switcher.asleep").to_string());
    let details = [asleep, address.filter(|address| !address.is_empty())];
    let details: Vec<_> = details.into_iter().flatten().collect();
    let cell = suggestions::cell(&title, &details.join(" · "), 12.0, mtm);
    if row.is_asleep {
        cell.setToolTip(Some(&say!("switcher.asleep_help")));
    }
    Retained::into_super(cell)
}

fn symbol(name: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)
}
