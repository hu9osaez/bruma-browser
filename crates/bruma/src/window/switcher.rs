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
use crate::page::web_tab::WebTab;
use crate::window::suggestions::{List, Row as RowView, rounded_mask, say, short};

const WIDTH: f64 = 600.0;
/// Between the panel and the sides of the page, in a narrow window.
const SIDE: f64 = 20.0;
/// Between the panel and the top of the page.
const TOP: f64 = 72.0;
const FIELD: f64 = 48.0;
const ROW: f64 = 32.0;
/// With more, the list scrolls.
const MOST_ROWS: usize = 8;
const MARGIN: f64 = 6.0;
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
    line: Retained<NSBox>,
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
            address: tab.url().to_string(),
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
            // SAFETY: the signature of NSView's designated initializer.
            let row: Retained<RowView> = unsafe { msg_send![RowView::alloc(self.mtm()), initWithFrame: NSRect::ZERO] };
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
        // SAFETY: the signature of NSView's designated initializer.
        let table: Retained<List> =
            unsafe { msg_send![List::alloc(mtm), initWithFrame: NSRect::ZERO] };
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            window,
            field: NSTextField::new(mtm),
            line: NSBox::new(mtm),
            icon: NSImageView::new(mtm),
            nothing: NSTextField::labelWithString(ns_string!("Ninguna pestaña coincide"), mtm),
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
            .setAccessibilityLabel(Some(ns_string!("Buscar pestaña")));
        let back = NSVisualEffectView::new(mtm);
        back.setMaterial(NSVisualEffectMaterial::Menu);
        back.setState(NSVisualEffectState::Active);
        back.setMaskImage(Some(&rounded_mask()));
        iv.window.setContentView(Some(&back));

        iv.icon.setImage(symbol("magnifyingglass").as_deref());
        iv.icon
            .setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        iv.field.setBezeled(false);
        iv.field.setDrawsBackground(false);
        iv.field.setFocusRingType(NSFocusRingType::None);
        iv.field.setUsesSingleLineMode(true);
        iv.field.setFont(Some(&NSFont::systemFontOfSize(17.0)));
        iv.field
            .setPlaceholderString(Some(ns_string!("Busca una pestaña abierta")));
        iv.field
            .setAccessibilityLabel(Some(ns_string!("Buscar pestaña")));
        iv.line.setBoxType(NSBoxType::Separator);
        iv.nothing
            .setTextColor(Some(&NSColor::secondaryLabelColor()));
        iv.nothing.setAlignment(NSTextAlignment::Center);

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
            .setAccessibilityLabel(Some(ns_string!("Pestañas abiertas")));
        iv.scroll.setDrawsBackground(false);
        iv.scroll.setHasVerticalScroller(true);
        iv.scroll.setAutohidesScrollers(true);
        iv.scroll.setDocumentView(Some(&iv.table));
        let parts: [&NSView; 5] = [&iv.icon, &iv.field, &iv.line, &iv.nothing, &iv.scroll];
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
        let size = NSSize::new(width, FIELD + list + 2.0 * MARGIN);
        let corner = NSPoint::new(
            (page.origin.x + (page.size.width - width) / 2.0).round(),
            page.origin.y + page.size.height - TOP - size.height,
        );
        iv.window.setFrame_display(NSRect::new(corner, size), false);
        let rect =
            |x, y, width, height| NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
        let field = list + 2.0 * MARGIN;
        iv.icon
            .setFrame(rect(16.0, field + (FIELD - ICON) / 2.0, ICON, ICON));
        let text = iv.field.cell().map_or(22.0, |cell| cell.cellSize().height);
        iv.field.setFrame(rect(
            42.0,
            field + ((FIELD - text) / 2.0).round(),
            width - 42.0 - 16.0,
            text,
        ));
        iv.line.setFrame(rect(0.0, field - 1.0, width, 1.0));
        let inside = width - 2.0 * MARGIN;
        iv.scroll.setFrame(rect(MARGIN, MARGIN, inside, list));
        iv.nothing
            .setFrame(rect(MARGIN, MARGIN + (ROW - 17.0) / 2.0, inside, 17.0));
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

    /// To the tab that is selected.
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

/// The title, after it the address, which is what gives way, and at the end whether it sleeps.
fn cell(row: &Row, mtm: MainThreadMarker) -> Retained<NSView> {
    let label = |text: &str| {
        let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
        label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        label
    };
    let (title, address) = (label(&row.title), label(short(&row.address)));
    address.setTextColor(Some(&NSColor::secondaryLabelColor()));
    // The label of a page without a title is its address.
    address.setHidden(row.title == row.address);
    let across = NSLayoutConstraintOrientation::Horizontal;
    title.setContentCompressionResistancePriority_forOrientation(400.0, across);
    address.setContentCompressionResistancePriority_forOrientation(300.0, across);
    title.setContentHuggingPriority_forOrientation(400.0, across);
    let cell = NSStackView::new(mtm);
    cell.setSpacing(10.0);
    cell.setEdgeInsets(NSEdgeInsets {
        top: 0.0,
        left: 10.0,
        bottom: 0.0,
        right: 10.0,
    });
    cell.addView_inGravity(&title, NSStackViewGravity::Leading);
    cell.addView_inGravity(&address, NSStackViewGravity::Leading);
    title
        .widthAnchor()
        .constraintLessThanOrEqualToAnchor_multiplier(&cell.widthAnchor(), 0.7)
        .setActive(true);
    if row.is_asleep {
        let moon = NSImageView::new(mtm);
        moon.setImage(symbol("moon.fill").as_deref());
        moon.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
        moon.setToolTip(Some(ns_string!("Dormida para ahorrar memoria")));
        moon.setAccessibilityLabel(Some(ns_string!("Dormida")));
        cell.addView_inGravity(&moon, NSStackViewGravity::Trailing);
    }
    Retained::into_super(cell)
}

fn symbol(name: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)
}
