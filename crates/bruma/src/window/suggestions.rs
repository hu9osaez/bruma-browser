//! What the address bar offers while somebody types: the end of a site, and a panel below with bookmarks, pages of the
//! history and what the engine says that others look for.
//!
//! The panel never gets the keyboard. The field keeps it, and what its keys do comes here first.

use std::cell::{Cell, RefCell};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel,
};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::address::{Address, with_end_of_host};
use bruma_core::history::{self, Completion};
use bruma_core::search::read_suggestions;

use crate::ask::Asked;
use crate::browser::Browser;
use crate::browser::command::Command;
use crate::ui::layout::activate;
use crate::ui::spoken::Spoken;

/// How many pages to show, and how many of them are for the history when the bookmarks have something too.
const MOST: usize = 6;
const VISITED: usize = 3;
/// How many rows to show, with what to search.
const MOST_ROWS: usize = 9;
/// How much of the name of a server is in a row, in characters.
const LONGEST_SITE: usize = 32;
/// How long to wait for the next key before asking the engine, in seconds.
const PAUSE: f64 = 0.1;
const ROW_HEIGHT: f64 = 30.0;
/// Between the capsule and the panel.
const GAP: f64 = 6.0;
const MARGIN: f64 = 6.0;
const RADIUS: f64 = 14.0;

/// What `Browser` keeps for the address bar.
#[derive(Default)]
pub struct Suggestions {
    /// `None` until a person changes the address, and after the panel closes.
    typing: RefCell<Option<Typing>>,
    /// Whether the change of the text comes from here and not from a person.
    is_filling: Cell<bool>,
    panel: Spoken<Retained<Panel>>,
}

/// A row of the panel.
#[derive(Clone, Debug, PartialEq)]
pub enum Suggested {
    Page(Page),
    /// Something to look for.
    Search(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub address: String,
    pub title: String,
    /// Whether it is a bookmark.
    pub is_kept: bool,
}

impl Suggested {
    /// What the field shows while it is selected.
    fn text(&self) -> &str {
        match self {
            Self::Page(page) => &page.address,
            Self::Search(text) => text,
        }
    }

    fn goal(&self) -> Option<Address> {
        match self {
            Self::Page(page) => Address::from_typed(&page.address),
            Self::Search(text) => Some(Address::Search(text.clone())),
        }
    }
}

impl Page {
    /// What to call it: a page can have no title.
    fn name(&self) -> &str {
        if self.title.is_empty() {
            &self.address
        } else {
            &self.title
        }
    }
}

/// The bookmarks and then the history, each address once. The history keeps some of the place.
fn mix(mut kept: Vec<Page>, visited: Vec<Page>) -> Vec<Page> {
    let is_in = |all: &[Page], one: &Page| all.iter().any(|a| a.address == one.address);
    let only_visited = visited.iter().filter(|one| !is_in(&kept, one)).count();
    kept.truncate(MOST - only_visited.min(VISITED));
    for one in visited {
        if !is_in(&kept, &one) {
            kept.push(one);
        }
    }
    kept.truncate(MOST);
    kept
}

struct Typing {
    text: String,
    /// What the field has selected after `text`.
    completion: Option<Completion>,
    /// The pages, and after them what to search.
    rows: Vec<Suggested>,
    /// Position of the row that the field shows in the place of `text`.
    selected: Option<usize>,
    /// The question to the engine, which ends with this.
    asked: Option<Asked>,
}

impl Typing {
    /// What the field has while nothing else changes it.
    fn shown(&self) -> String {
        match (self.selected, &self.completion) {
            (Some(row), _) => self.rows[row].text().into(),
            (None, Some(completion)) => format!("{}{}", self.text, completion.rest),
            (None, None) => self.text.clone(),
        }
    }

    /// Where Return goes, when it is not where the text of the field says.
    fn goal(&self) -> Option<Address> {
        match self.selected {
            Some(row) => self.rows[row].goal(),
            None => Address::from_typed(&self.completion.as_ref()?.address),
        }
    }

    /// Return already searches the text itself.
    fn set_searches(&mut self, searches: impl IntoIterator<Item = String>) {
        let typed = self.text.trim().to_lowercase();
        let is_new = |text: &String| text.to_lowercase() != typed;
        self.rows.retain(|row| matches!(row, Suggested::Page(_)));
        let searches = searches.into_iter().filter(is_new).map(Suggested::Search);
        self.rows.extend(searches);
        self.rows.truncate(MOST_ROWS);
    }

    /// Those that are still good after more letters, so that the panel does not blink while the engine answers.
    fn searches_like(&self, text: &str) -> Vec<String> {
        let text = text.trim_start().to_lowercase();
        let rows = self.rows.iter().filter_map(|row| match row {
            Suggested::Search(search) => Some(search),
            Suggested::Page(_) => None,
        });
        rows.filter(|search| search.to_lowercase().starts_with(&text))
            .cloned()
            .collect()
    }

    /// Past each end of the rows is what the person typed.
    fn next(&self, is_down: bool) -> Option<usize> {
        if is_down {
            let next = self.selected.map_or(0, |row| row + 1);
            (next < self.rows.len()).then_some(next)
        } else {
            self.selected.unwrap_or(self.rows.len()).checked_sub(1)
        }
    }
}

impl Browser {
    /// For every change that a person makes in the address bar.
    pub fn address_typed(&self) {
        let suggestions = self.suggestions();
        let Some(editor) = self.address_editor() else {
            return;
        };
        // What an input method is putting together is not a text yet.
        if suggestions.is_filling.get() || NSTextInputClient::hasMarkedText(&*editor) {
            return;
        }
        let text = editor.string();
        let is_at_the_end =
            NSTextInputClient::selectedRange(&*editor) == NSRange::new(text.length(), 0);
        let end = text.length();
        let text = text.to_string();
        let (history, now) = (&self.visits().history, history::now());
        let pages = self.pages_like(&text, now).into_iter();
        let question = self.question(&text);
        // An answer may only bring rows for what somebody is still writing.
        let old = self.typing(|typing| typing.searches_like(&text));
        let searches = old.filter(|_| question.is_some()).unwrap_or_default();
        // Somebody who deletes the end does not want it back, and a whole name may be a site that is new.
        let can_complete =
            is_at_the_end && self.address_field().has_grown() && !Address::is_host(&text);
        let completion = can_complete.then(|| history.complete(&text, now)).flatten();
        if let Some(completion) = &completion {
            self.fill_address(&editor, &completion.rest, NSRange::new(end, 0));
            let rest = NSString::from_str(&completion.rest).length();
            editor.setSelectedRange(NSRange::new(end, rest));
        }
        let mut typing = Typing {
            text: text.clone(),
            completion,
            rows: pages.map(Suggested::Page).collect(),
            selected: None,
            asked: None,
        };
        typing.set_searches(searches);
        suggestions.typing.replace(Some(typing));
        self.show_suggestions();
        if let Some(question) = question {
            self.ask_soon(question, text);
        }
    }

    /// Where to ask what others look for. A private tab tells nobody what is written in it.
    fn question(&self, text: &str) -> Option<String> {
        let search = self.settings().now().search;
        let (tabs, front) = self.tabs();
        let can_ask = search.suggests && !tabs[front].is_private();
        can_ask.then(|| search.engine.suggestions(text))?
    }

    /// Asks when nobody writes more for a moment.
    fn ask_soon(&self, question: String, text: String) {
        let this = self.retain();
        let ask = RcBlock::new(move |_| {
            let is_same = this.typing(|typing| typing.text == text);
            if is_same != Some(true) {
                return;
            }
            let (browser, text) = (this.clone(), text.clone());
            let asked = this.asker().get(&question, move |answer| {
                browser.show_searches(&text, &answer.unwrap_or_default());
            });
            this.typing(|typing| typing.asked = Some(asked));
        });
        // SAFETY: the main thread schedules the timer and runs it.
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(PAUSE, false, &ask) };
    }

    /// Nothing moves under somebody who is already choosing.
    fn show_searches(&self, text: &str, answer: &[u8]) {
        let changes = self.typing(|typing| {
            let is_wanted = typing.text == text && typing.selected.is_none();
            if is_wanted {
                typing.set_searches(read_suggestions(answer));
            }
            is_wanted
        });
        if changes == Some(true) {
            self.show_suggestions();
        }
    }

    fn pages_like(&self, text: &str, now: i64) -> Vec<Page> {
        let tree = self.bookmarks().kept.now();
        let kept = tree.suggest(text, MOST).into_iter().map(|node| Page {
            address: node.address().unwrap_or_default().into(),
            title: node.name.clone(),
            is_kept: true,
        });
        let visited = self.visits().history.suggest(text, MOST, now).into_iter();
        let visited = visited.map(|page| Page {
            is_kept: tree.of_address(&page.address).is_some(),
            address: page.address,
            title: page.title,
        });
        mix(kept.collect(), visited.collect())
    }

    /// Returns whether the key was for the suggestions.
    pub fn press_in_suggestions(&self, editor: &NSTextView, action: Sel) -> bool {
        let Some(shown) = self.typing(|typing| typing.shown()) else {
            return false;
        };
        // Nobody says when Undo changes the text.
        if shown != editor.string().to_string() {
            self.close_suggestions();
            return false;
        }
        if action == sel!(insertNewline:) {
            let goal = self.typing(|typing| typing.goal()).flatten();
            let is_something = goal.is_some();
            if let Some(address) = goal {
                self.run_from_window(Command::Go(address));
            }
            return is_something;
        }
        let is_escape = action == sel!(cancelOperation:);
        let is_down = action == sel!(moveDown:);
        let has_rows = self.typing(|typing| !typing.rows.is_empty());
        if has_rows != Some(true) || !is_escape && !is_down && action != sel!(moveUp:) {
            return false;
        }
        let shown = self.typing(|typing| {
            typing.completion = None;
            typing.selected = if is_escape {
                None
            } else {
                typing.next(is_down)
            };
            typing.shown()
        });
        self.fill_address(
            editor,
            &shown.unwrap_or_default(),
            NSRange::new(0, editor.string().length()),
        );
        if is_escape {
            self.close_suggestions();
        } else {
            self.suggestions_panel().show_selected();
        }
        true
    }

    /// `None` until a person changes the address, and after the panel closes.
    fn typing<T>(&self, look: impl FnOnce(&mut Typing) -> T) -> Option<T> {
        self.suggestions().typing.borrow_mut().as_mut().map(look)
    }

    pub fn close_suggestions(&self) {
        self.suggestions().typing.take();
        self.show_suggestions();
    }

    /// The panel is there only while it has something, and nobody pays for it before.
    fn show_suggestions(&self) {
        if !self.suggested().0.is_empty() {
            self.suggestions_panel().show();
        } else if let Some(panel) = self.suggestions().panel.get() {
            panel.close();
        }
    }

    /// The rows of the panel, and which one is selected.
    pub fn suggested(&self) -> (Vec<Suggested>, Option<usize>) {
        self.typing(|typing| (typing.rows.clone(), typing.selected))
            .unwrap_or_default()
    }

    /// `None` when nobody is writing in the address bar.
    pub fn address_editor(&self) -> Option<Retained<NSTextView>> {
        self.address_field().currentEditor()?.downcast().ok()
    }

    /// As if somebody typed it, so that Undo keeps working.
    fn fill_address(&self, editor: &NSTextView, text: &str, place: NSRange) {
        let is_filling = &self.suggestions().is_filling;
        is_filling.set(true);
        // SAFETY: the method takes a string.
        unsafe { editor.insertText_replacementRange(&NSString::from_str(text), place) };
        is_filling.set(false);
    }

    fn suggestions_panel(&self) -> Retained<Panel> {
        let panel = &self.suggestions().panel;
        panel.get_or_make(|| Panel::new(self))
    }
}

pub struct Ivars {
    browser: Retained<Browser>,
    window: Retained<NSPanel>,
    table: Retained<List>,
}

define_class!(
    /// The first click on a window that is never the one in use has to count.
    // SAFETY: NSTableView has no subclassing requirements, and `List` does not implement `Drop`.
    #[unsafe(super(NSTableView))]
    #[thread_kind = MainThreadOnly]
    pub struct List;

    impl List {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        /// The panel is never the window in use, and only that one has the usual cursors.
        #[unsafe(method(cursorUpdate:))]
        fn cursor(&self, _event: &NSEvent) {
            NSCursor::pointingHandCursor().set();
        }
    }
);

impl List {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> =
            unsafe { msg_send![Self::alloc(mtm), initWithFrame: NSRect::ZERO] };
        let options = NSTrackingAreaOptions::CursorUpdate
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the table has the area, which does not own it, and there is no other information.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(&this),
                None,
            )
        };
        this.addTrackingArea(&area);
        this
    }
}

define_class!(
    /// AppKit would draw the selection square, and in gray because the field is what has the keyboard.
    // SAFETY: NSTableRowView has no subclassing requirements, and `Row` does not implement `Drop`.
    #[unsafe(super(NSTableRowView))]
    #[thread_kind = MainThreadOnly]
    pub struct Row;

    impl Row {
        #[unsafe(method(isEmphasized))]
        fn is_emphasized(&self) -> bool {
            true
        }

        #[unsafe(method(drawSelectionInRect:))]
        fn draw_selection(&self, _dirty: NSRect) {
            NSColor::selectedContentBackgroundColor().set();
            let radius = RADIUS - MARGIN;
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(self.bounds(), radius, radius).fill();
        }
    }
);

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Panel` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Panel;

    unsafe impl NSObjectProtocol for Panel {}

    unsafe impl NSControlTextEditingDelegate for Panel {}

    unsafe impl NSTableViewDataSource for Panel {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            self.ivars().browser.suggested().0.len() as NSInteger
        }
    }

    unsafe impl NSTableViewDelegate for Panel {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view(&self, _table: &NSTableView, _column: Option<&NSTableColumn>, row: NSInteger) -> Option<Retained<NSView>> {
            let rows = self.ivars().browser.suggested().0;
            rows.get(row as usize).map(|row| self.cell(row))
        }

        #[unsafe(method_id(tableView:rowViewForRow:))]
        fn row(&self, _table: &NSTableView, _row: NSInteger) -> Option<Retained<NSTableRowView>> {
            // SAFETY: the signature of NSView's designated initializer.
            let row: Retained<Row> = unsafe { msg_send![Row::alloc(self.mtm()), initWithFrame: NSRect::ZERO] };
            Some(Retained::into_super(row))
        }
    }

    impl Panel {
        #[unsafe(method(clicked:))]
        fn clicked(&self, table: &NSTableView) {
            let browser = &self.ivars().browser;
            match browser.suggested().0.into_iter().nth(table.clickedRow() as usize) {
                Some(Suggested::Page(page)) => browser.open_visited(&page.address, false),
                Some(Suggested::Search(text)) => browser.run_from_window(Command::Go(Address::Search(text))),
                None => {}
            }
        }
    }
);

impl Panel {
    fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        // SAFETY: `Ivars` owns the window, so closing it must not release it.
        let window = unsafe {
            let window = NSPanel::initWithContentRect_styleMask_backing_defer(
                NSPanel::alloc(mtm),
                NSRect::ZERO,
                NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(true);
        window.setHidesOnDeactivate(false);

        let back = NSVisualEffectView::new(mtm);
        back.setMaterial(NSVisualEffectMaterial::Menu);
        back.setState(NSVisualEffectState::Active);
        back.setMaskImage(Some(&rounded_mask()));
        window.setContentView(Some(&back));

        let table = List::new(mtm);
        let column =
            NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), ns_string!("page"));
        table.addTableColumn(&column);
        table.setHeaderView(None);
        table.setStyle(NSTableViewStyle::Plain);
        table.setBackgroundColor(&NSColor::clearColor());
        table.setRowHeight(ROW_HEIGHT);
        table.setIntercellSpacing(NSSize::ZERO);
        table.setRefusesFirstResponder(true);
        table.setAccessibilityLabel(Some(&say!("suggestions.title")));
        back.addSubview(&table);

        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            window,
            table,
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: `Panel` implements the action, and lives as long as the table.
        unsafe {
            let table = &this.ivars().table;
            table.setDataSource(Some(ProtocolObject::from_ref(&*this)));
            table.setDelegate(Some(ProtocolObject::from_ref(&*this)));
            table.setTarget(Some(&this));
            table.setAction(Some(sel!(clicked:)));
        }
        this
    }

    /// Below the address bar, with what there is to suggest now.
    fn show(&self) {
        let Ivars {
            browser,
            window,
            table,
        } = self.ivars();
        let bar = browser.address_field().capsule_on_screen();
        let rows = browser.suggested().0.len() as f64;
        let size = NSSize::new(bar.size.width, rows * ROW_HEIGHT + 2.0 * MARGIN);
        let corner = NSPoint::new(bar.origin.x, bar.origin.y - GAP - size.height);
        window.setFrame_display(NSRect::new(corner, size), false);
        let width = size.width - 2.0 * MARGIN;
        for column in table.tableColumns() {
            column.setWidth(width);
        }
        table.setFrame(NSRect::new(
            NSPoint::new(MARGIN, MARGIN),
            NSSize::new(width, rows * ROW_HEIGHT),
        ));
        table.reloadData();
        window.invalidateShadow();
        if window.parentWindow().is_none() {
            // SAFETY: a panel that is in no other window.
            unsafe {
                browser
                    .window()
                    .addChildWindow_ordered(window, NSWindowOrderingMode::Above);
            }
        }
    }

    fn show_selected(&self) {
        let Ivars { browser, table, .. } = self.ivars();
        let (rows, selected) = browser.suggested();
        let places = selected.map_or_else(NSIndexSet::new, NSIndexSet::indexSetWithIndex);
        table.selectRowIndexes_byExtendingSelection(&places, false);
        if let Some(row) = selected {
            let text = match &rows[row] {
                Suggested::Page(page) => {
                    let text = format!("{}, {}", page.name(), short(&page.address));
                    if page.is_kept {
                        format!("{text}, {}", t!("suggestions.is_kept"))
                    } else {
                        text
                    }
                }
                Suggested::Search(text) => t!("suggestions.search_for", text = text).into(),
            };
            say(&text, browser.window());
        }
    }

    fn close(&self) {
        let Ivars {
            browser, window, ..
        } = self.ivars();
        if window.parentWindow().is_some() {
            browser.window().removeChildWindow(window);
            window.orderOut(None);
        }
    }

    /// What it is, its title, and after it the address, which is what gives way.
    fn cell(&self, row: &Suggested) -> Retained<NSView> {
        let mtm = self.mtm();
        let (symbol, kind, title, address) = match row {
            Suggested::Page(page) => {
                let (symbol, kind) = match page.is_kept {
                    true => ("star.fill", t!("suggestions.bookmark")),
                    false => ("clock", t!("common.history")),
                };
                let has_title = !page.title.is_empty();
                let address = has_title.then(|| short(&page.address));
                let name = match has_title {
                    true => page.title.clone(),
                    false => short(&page.address),
                };
                (symbol, kind, name, address)
            }
            Suggested::Search(text) => (
                "magnifyingglass",
                t!("suggestions.search"),
                text.clone(),
                None,
            ),
        };
        let label = |text: &str| {
            let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
            label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            label.setTranslatesAutoresizingMaskIntoConstraints(false);
            label
        };
        let (title, address) = (label(&title), label(&address.unwrap_or_default()));
        address.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let across = NSLayoutConstraintOrientation::Horizontal;
        title.setContentCompressionResistancePriority_forOrientation(400.0, across);
        address.setContentCompressionResistancePriority_forOrientation(300.0, across);
        title.setContentHuggingPriority_forOrientation(400.0, across);
        let cell = NSTableCellView::new(mtm);
        add_symbol(&cell, symbol, &kind);
        cell.addSubview(&title);
        cell.addSubview(&address);
        activate(&[
            title
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&cell.leadingAnchor(), 34.0),
            title
                .centerYAnchor()
                .constraintEqualToAnchor(&cell.centerYAnchor()),
            title
                .widthAnchor()
                .constraintLessThanOrEqualToAnchor_multiplier(&cell.widthAnchor(), 0.65),
            address
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&title.trailingAnchor(), 10.0),
            address
                .firstBaselineAnchor()
                .constraintEqualToAnchor(&title.firstBaselineAnchor()),
            address
                .trailingAnchor()
                .constraintLessThanOrEqualToAnchor_constant(&cell.trailingAnchor(), -10.0),
        ]);
        Retained::into_super(cell)
    }
}

/// At the start of a row, in the middle of its own column.
fn add_symbol(cell: &NSTableCellView, symbol: &str, label: &str) {
    let (symbol, label) = (NSString::from_str(symbol), NSString::from_str(label));
    let Some(image) =
        NSImage::imageWithSystemSymbolName_accessibilityDescription(&symbol, Some(&label))
    else {
        return;
    };
    let symbol = NSImageView::imageViewWithImage(&image, cell.mtm());
    symbol.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    symbol.setTranslatesAutoresizingMaskIntoConstraints(false);
    cell.addSubview(&symbol);
    activate(&[
        symbol
            .centerXAnchor()
            .constraintEqualToAnchor_constant(&cell.leadingAnchor(), 18.0),
        symbol
            .centerYAnchor()
            .constraintEqualToAnchor(&cell.centerYAnchor()),
        symbol.widthAnchor().constraintEqualToConstant(14.0),
    ]);
}

/// The address as people read it. The end of its server says whose it is, so the start of a long one goes.
pub fn short(address: &str) -> String {
    let fits = |text: &str| history::without_scheme_and_www(text).chars().count() <= LONGEST_SITE;
    let cut = with_end_of_host(address, fits);
    let rest = history::without_scheme_and_www(cut.as_deref().unwrap_or(address));
    rest.strip_suffix('/').unwrap_or(rest).into()
}

/// VoiceOver follows the keyboard, which stays in the field.
pub fn say(text: &str, window: &NSWindow) {
    let text = NSString::from_str(text);
    // SAFETY: the keys and the notification are constants of AppKit, and the value of the key is a string.
    unsafe {
        let text: &AnyObject = &text;
        let info = NSDictionary::from_slices(&[NSAccessibilityAnnouncementKey], &[text]);
        NSAccessibilityPostNotificationWithUserInfo(
            window,
            NSAccessibilityAnnouncementRequestedNotification,
            Some(&info),
        );
    }
}

/// An image that stretches from its middle to any size.
pub fn rounded_mask() -> Retained<NSImage> {
    let side = 2.0 * RADIUS + 1.0;
    let size = NSSize::new(side, side);
    let draw = RcBlock::new(|rect: NSRect| {
        NSColor::blackColor().set();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, RADIUS, RADIUS).fill();
        true.into()
    });
    let mask = NSImage::imageWithSize_flipped_drawingHandler(size, false, &draw);
    mask.setCapInsets(NSEdgeInsets {
        top: RADIUS,
        left: RADIUS,
        bottom: RADIUS,
        right: RADIUS,
    });
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_says_whose_it_is() {
        assert_eq!(short("https://www.a.test/"), "a.test");
        let long = short(&format!("https://bank.test.{}.bad.test/in", "x".repeat(60)));
        assert!(
            long.starts_with('…') && long.ends_with("x.bad.test/in"),
            "{long}"
        );
    }

    #[test]
    fn bookmarks_go_first_and_leave_room_for_the_history() {
        let all = |names: &str, is_kept| -> Vec<Page> {
            let one = |name: char| Page {
                address: name.into(),
                title: String::new(),
                is_kept,
            };
            names.chars().map(one).collect()
        };
        for (kept, visited, wanted) in [
            ("ab", "cd", "ABcd"),
            ("abcdef", "uvwxyz", "ABCuvw"),
            ("abcdef", "u", "ABCDEu"),
            ("abcdef", "", "ABCDEF"),
            ("a", "uvwxyz", "Auvwxy"),
            ("ab", "bcda", "ABcd"),
            ("abcdef", "fedcba", "ABCDEF"),
            ("", "ab", "ab"),
        ] {
            let mixed = mix(all(kept, true), all(visited, false)).into_iter();
            let mixed: String = mixed
                .map(|one| match one.is_kept {
                    true => one.address.to_uppercase(),
                    false => one.address,
                })
                .collect();
            assert_eq!(mixed, wanted, "{kept} and {visited}");
        }
    }
}
