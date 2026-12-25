//! The history in a tab. It has in memory only what somebody saw of the list, and nothing when it is closed.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use serde_json::{Value, json};

use bruma_core::history::{self, Visited};

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::inner::InnerPage;
use crate::ui::button::HandButton;
use crate::ui::dates::{Dates, has_twelve_hours};
use crate::ui::layout::{Ground, Layout, activate, label};
use crate::ui::list::{Edge, List, ListCell, Parts, TITLE_HEIGHT};

const ROW_HEIGHT: f64 = 36.0;
const SEARCH_WIDTH: f64 = 260.0;
const TIME_WIDTH: f64 = 40.0;
/// With "a. m." or "p. m.".
const LONG_TIME_WIDTH: f64 = 70.0;
const ICON_SIDE: f64 = 16.0;
/// From the edge of the card.
const INSET: f64 = 12.0;
/// How many pages are read at a time.
const PART: usize = 200;
/// How many rows below the last one on the screen are always there.
const AHEAD: usize = 60;
/// Somebody may select everything and open it.
const MOST_TABS: usize = 20;
/// The name of a cell, to use it again.
const PAGE: &str = "page";

enum Line {
    /// Its name goes above its pages.
    Day(String),
    Page(Visited),
}

impl Line {
    fn page(&self) -> Option<&Visited> {
        match self {
            Self::Page(page) => Some(page),
            Self::Day(_) => None,
        }
    }
}

pub struct Ivars {
    browser: Retained<Browser>,
    ground: Retained<Ground>,
    search: Retained<NSSearchField>,
    list: Retained<List>,
    /// Takes the place of `clear` while something is chosen.
    remove: Retained<HandButton>,
    clear: Retained<HandButton>,
    /// Takes the place of an empty list.
    nothing: Retained<NSTextField>,
    lines: RefCell<Vec<Line>>,
    dates: Dates,
    /// By the site that the history says. `None` for one without an icon in any tab.
    icons: RefCell<HashMap<String, Option<Retained<NSImage>>>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `HistoryPage` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct HistoryPage;

    unsafe impl NSObjectProtocol for HistoryPage {}

    unsafe impl NSControlTextEditingDelegate for HistoryPage {
        #[unsafe(method(controlTextDidChange:))]
        fn search_changed(&self, _notification: &NSNotification) {
            self.read(PART);
            self.ivars().list.scrollRowToVisible(0);
        }

        /// From what was typed to the pages that it found.
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn search_key(&self, _control: &NSControl, _editor: &NSTextView, action: Sel) -> bool {
            let goes_down = action == sel!(moveDown:) || action == sel!(insertNewline:);
            if goes_down {
                self.select_page_from(0);
                self.focus(&self.ivars().list);
            }
            goes_down
        }
    }

    unsafe impl NSTextFieldDelegate for HistoryPage {}

    unsafe impl NSSearchFieldDelegate for HistoryPage {}

    unsafe impl NSTableViewDataSource for HistoryPage {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            self.ivars().lines.borrow().len() as NSInteger
        }
    }

    unsafe impl NSTableViewDelegate for HistoryPage {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view(&self, _table: &NSTableView, _column: Option<&NSTableColumn>, row: NSInteger) -> Option<Retained<NSView>> {
            self.cell(row as usize).map(|cell| Retained::into_super(Retained::into_super(cell)))
        }

        #[unsafe(method_id(tableView:rowViewForRow:))]
        fn row_view(&self, _table: &NSTableView, row: NSInteger) -> Option<Retained<NSTableRowView>> {
            let row = row as usize;
            let edge = self.edge(row);
            Some(Retained::into_super(self.ivars().list.row(row, edge, edge != Edge::Outside)))
        }

        #[unsafe(method(tableView:heightOfRow:))]
        fn height(&self, _table: &NSTableView, row: NSInteger) -> f64 {
            if self.is_page(row as usize) { ROW_HEIGHT } else { TITLE_HEIGHT }
        }

        #[unsafe(method(tableView:shouldSelectRow:))]
        fn should_select_row(&self, _table: &NSTableView, row: NSInteger) -> bool {
            self.is_page(row as usize)
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_changed(&self, _notification: &NSNotification) {
            self.show_tools();
        }
    }

    impl HistoryPage {
        /// Something may have been visited or deleted while the tab was behind.
        #[unsafe(method(listAppeared:))]
        fn appeared(&self, _list: &List) {
            self.read_again();
        }

        #[unsafe(method(scrolled:))]
        fn scrolled(&self, _notification: &NSNotification) {
            self.read_ahead();
            self.ivars().list.hover_again();
        }

        #[unsafe(method(pressRow:))]
        fn press_row(&self, list: &List) {
            let Some(press) = list.pressed() else { return };
            if let Some(page) = self.page_at(press.row) {
                self.open(&[page.address], press.behind);
            }
        }

        #[unsafe(method(openSelected:))]
        fn open_selected(&self, _sender: &AnyObject) {
            let first: Vec<_> = self.selected().into_iter().take(1).collect();
            self.open(&first, false);
        }

        #[unsafe(method(openInNewTabs:))]
        fn open_in_new_tabs(&self, _sender: &AnyObject) {
            self.open(&self.selected(), true);
        }

        #[unsafe(method(openBehind:))]
        fn open_behind(&self, button: &NSButton) {
            if let Some(page) = self.page_of(button) {
                self.open(&[page.address], true);
            }
        }

        #[unsafe(method(toggleRow:))]
        fn toggle_row(&self, check: &NSButton) {
            let list = &self.ivars().list;
            if let Some(row) = list.row_of(check) {
                list.toggle(row);
                // The keys go on from there.
                self.focus(list);
            }
        }

        #[unsafe(method(removeRow:))]
        fn remove_row(&self, button: &NSButton) {
            if let Some(page) = self.page_of(button) {
                self.run(Command::ForgetPages(vec![page.address]));
            }
        }

        #[unsafe(method(removeSelected:))]
        fn remove_selected(&self, sender: &AnyObject) {
            let list = &self.ivars().list;
            let first = list.selectedRowIndexes().firstIndex();
            let addresses = self.selected();
            if !addresses.is_empty() {
                self.run(Command::ForgetPages(addresses));
                // With the keys somebody goes on from there. With the button they are done.
                if sender.downcast_ref::<List>().is_some() {
                    self.select_page_from(first);
                }
                self.focus(list);
            }
        }

        #[unsafe(method(clear:))]
        fn clear(&self, _sender: &AnyObject) {
            self.run(Command::AskToClearHistory);
        }
    }
);

impl InnerPage for Retained<HistoryPage> {
    fn view(&self) -> &NSView {
        &self.ivars().ground
    }

    /// Behind it waits: it reads when its tab comes back.
    fn refresh(&self) {
        if self.ivars().list.window().is_some() {
            self.read_again();
        }
    }

    fn first(&self) -> Option<&NSResponder> {
        Some(&self.ivars().search)
    }

    fn search(&self) -> bool {
        self.focus(&self.ivars().search);
        true
    }

    /// `read` is how many pages are in memory, and `rows` has the ones in sight with a point of each.
    fn state(&self) -> Value {
        let iv = self.ivars();
        let lines = iv.lines.borrow();
        let rows = iv.list.rows_in_sight().filter_map(|row| {
            let at = iv.list.middle_of(row, &iv.ground);
            Some(match lines.get(row)? {
                Line::Day(day) => json!({ "day": day, "at": at }),
                Line::Page(page) => json!({
                    "url": page.address,
                    "title": page.name(),
                    "chosen": iv.list.isRowSelected(row as NSInteger),
                    "at": at,
                }),
            })
        });
        json!({
            "read": lines.iter().filter_map(Line::page).count(),
            "rows": rows.collect::<Vec<_>>(),
        })
    }
}

impl HistoryPage {
    pub fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        let search = NSSearchField::new(mtm);
        let list = List::new("Páginas visitadas", mtm);
        let nothing = label("", &NSFont::systemFontOfSize(NSFont::systemFontSize()), mtm);
        nothing.setTextColor(Some(&NSColor::secondaryLabelColor()));
        // The controls need the page, which does not exist yet.
        let nobody = NSObject::new();
        let button = |title: &str, action| HandButton::new(title, nobody.as_ref(), action, mtm);
        let (remove, clear) = (
            button("Quitar", sel!(removeSelected:)),
            button("Borrar historial…", sel!(clear:)),
        );
        let scroll = NSScrollView::new(mtm);
        let ground = Layout::with_list("Historial", &[&search, &remove, &clear], &scroll, mtm);
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            ground,
            search,
            list,
            remove,
            clear,
            nothing,
            lines: RefCell::default(),
            dates: Dates::new(),
            icons: RefCell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.fill(&scroll);
        this
    }

    fn fill(&self, scroll: &NSScrollView) {
        let iv = self.ivars();
        for button in [&iv.remove, &iv.clear] {
            // SAFETY: `HistoryPage` implements both actions.
            unsafe { button.setTarget(Some(self)) };
        }
        // SAFETY: the field does not keep its delegate.
        unsafe { iv.search.setDelegate(Some(ProtocolObject::from_ref(self))) };
        let hint = ns_string!("Buscar en el historial");
        iv.search.setPlaceholderString(Some(hint));
        iv.search.setAccessibilityLabel(Some(hint));
        let width = iv
            .search
            .widthAnchor()
            .constraintEqualToConstant(SEARCH_WIDTH);
        width.setPriority(NSLayoutPriorityDefaultLow);
        activate(&[width]);
        iv.list.connect(
            ProtocolObject::from_ref(self),
            ProtocolObject::from_ref(self),
            self,
        );
        iv.list.setAllowsMultipleSelection(true);
        iv.list.put_in(scroll, self);
        iv.nothing
            .setTranslatesAutoresizingMaskIntoConstraints(false);
        iv.ground.addSubview(&iv.nothing);
        activate(&[
            iv.nothing
                .centerXAnchor()
                .constraintEqualToAnchor(&iv.ground.centerXAnchor()),
            iv.nothing
                .centerYAnchor()
                .constraintEqualToAnchor(&scroll.centerYAnchor()),
        ]);
        self.show_tools();
    }

    fn focus(&self, view: &NSView) {
        if let Some(window) = self.ivars().ground.window() {
            window.makeFirstResponder(Some(view));
        }
    }

    fn run(&self, command: Command) {
        self.ivars().browser.run_from_window(command);
    }

    /// What can be done with the pages that are chosen, or with all of them.
    fn show_tools(&self) {
        let iv = self.ivars();
        let chosen = iv.list.numberOfSelectedRows();
        iv.remove.setHidden(chosen == 0);
        iv.clear.setHidden(chosen > 0);
        let title = match chosen {
            1 => "Quitar 1 página".into(),
            n => format!("Quitar {n} páginas"),
        };
        iv.remove.setTitle(&NSString::from_str(&title));
    }

    /// The same part of the list, with what there is now. What was chosen stays so.
    fn read_again(&self) {
        let iv = self.ivars();
        let chosen: HashSet<_> = self.selected().into_iter().collect();
        let pages = iv.lines.borrow().iter().filter_map(Line::page).count();
        self.read(pages.max(PART));
        if !chosen.is_empty() {
            let rows = NSMutableIndexSet::new();
            for (row, line) in iv.lines.borrow().iter().enumerate() {
                if line
                    .page()
                    .is_some_and(|page| chosen.contains(&page.address))
                {
                    rows.addIndex(row);
                }
            }
            iv.list.selectRowIndexes_byExtendingSelection(&rows, false);
        }
    }

    /// The first `count` pages, in the place of what there was.
    fn read(&self, count: usize) {
        let iv = self.ivars();
        // SAFETY: it takes any sender.
        unsafe { iv.list.deselectAll(None) };
        iv.lines.take();
        // Another tab may have brought some.
        iv.icons.take();
        self.add(count);
        let is_empty = iv.lines.borrow().is_empty();
        iv.nothing.setHidden(!is_empty);
        iv.nothing
            .setStringValue(if iv.search.stringValue().is_empty() {
                ns_string!("Aquí aparecen las páginas que visitas.")
            } else {
                ns_string!("Ninguna página tiene esas palabras.")
            });
        iv.list.reloadData();
        iv.list.hover_again();
    }

    /// Reads the next pages, with the name of each day before its first one.
    fn add(&self, count: usize) -> bool {
        let iv = self.ivars();
        let last = iv.lines.borrow().last().and_then(Line::page).cloned();
        let text = iv.search.stringValue().to_string();
        let history = &iv.browser.visits().history;
        let pages = history.find(&text, last.as_ref(), count);
        let is_something = !pages.is_empty();
        // Asking the calendar for each page would take most of the time.
        let mut day = last.map_or(i64::MAX, |page| iv.dates.start_of_day(page.last));
        let mut lines = Vec::with_capacity(pages.len());
        for page in pages {
            if page.last < day {
                day = iv.dates.start_of_day(page.last);
                lines.push(Line::Day(iv.dates.day(page.last)));
            }
            lines.push(Line::Page(page));
        }
        iv.lines.borrow_mut().extend(lines);
        is_something
    }

    /// Years of history open at once because nobody reads them before somebody gets there.
    fn read_ahead(&self) {
        let iv = self.ivars();
        let lines = iv.lines.borrow().len();
        if lines > 0 && iv.list.rows_in_sight().end + AHEAD > lines && self.add(PART) {
            iv.list.noteNumberOfRowsChanged();
            // The day of the last one may go on.
            if let Some(view) = iv.list.row_view(lines - 1) {
                view.set_edge(self.edge(lines - 1));
            }
        }
    }

    /// The ones in new tabs stay behind, because somebody may be choosing several.
    fn open(&self, addresses: &[String], behind: bool) {
        let browser = &self.ivars().browser;
        if !behind {
            if let Some(address) = addresses.first() {
                browser.open_visited(address, false);
            }
            return;
        }
        // Each one goes next to this tab, so the first one is the last to open.
        for address in addresses.iter().take(MOST_TABS).rev() {
            browser.open_visited_behind(address);
        }
    }

    fn page_at(&self, row: usize) -> Option<Visited> {
        self.ivars().lines.borrow().get(row)?.page().cloned()
    }

    fn is_page(&self, row: usize) -> bool {
        let lines = self.ivars().lines.borrow();
        lines.get(row).is_some_and(|line| line.page().is_some())
    }

    /// The page of the row where a control is.
    fn page_of(&self, control: &NSButton) -> Option<Visited> {
        self.page_at(self.ivars().list.row_of(control)?)
    }

    fn edge(&self, row: usize) -> Edge {
        if !self.is_page(row) {
            return Edge::Outside;
        }
        Edge::between(row > 0 && self.is_page(row - 1), self.is_page(row + 1))
    }

    fn selected(&self) -> Vec<String> {
        let rows = self.ivars().list.selectedRowIndexes();
        let lines = self.ivars().lines.borrow();
        let pages = lines.iter().enumerate();
        pages
            .filter(|(row, _)| rows.containsIndex(*row))
            .filter_map(|(_, line)| Some(line.page()?.address.clone()))
            .collect()
    }

    /// The first page that is not above `row`, or the last one.
    fn select_page_from(&self, row: usize) {
        let lines = self.ivars().lines.borrow();
        let is_page = |row: &usize| lines[*row].page().is_some();
        let next = (row..lines.len()).find(is_page);
        let found = next.or_else(|| (0..lines.len()).rev().find(is_page));
        drop(lines);
        if let Some(row) = found {
            self.ivars().list.select(row);
        }
    }

    fn cell(&self, row: usize) -> Option<Retained<ListCell>> {
        let iv = self.ivars();
        let page = match iv.lines.borrow().get(row)? {
            Line::Day(day) => return Some(iv.list.title(day)),
            Line::Page(page) => page.clone(),
        };
        let name = NSString::from_str(PAGE);
        let cell = iv.list.used_cell(&name);
        let cell = cell.unwrap_or_else(|| self.new_cell(&name));
        let parts = cell.parts();
        let texts = [
            &iv.dates.time(page.last),
            page.name(),
            history::site(&page.address),
        ];
        for (field, text) in parts.texts.iter().zip(texts) {
            field.setStringValue(&NSString::from_str(text));
        }
        cell.setToolTip(Some(&NSString::from_str(&page.address)));
        let icon = self.icon(&page.address);
        if let Some(view) = &parts.icon {
            view.setImage(icon.or_else(globe).as_deref());
        }
        let buttons = parts.check.iter().chain(&parts.quiet);
        for (button, what) in buttons.zip(["Elegir", "Abrir en otra pestaña", "Quitar"]) {
            let text = format!("{what}: {}", page.name());
            button.setAccessibilityLabel(Some(&NSString::from_str(&text)));
        }
        Some(cell)
    }

    fn new_cell(&self, name: &NSString) -> Retained<ListCell> {
        let mtm = self.mtm();
        let size = NSFont::systemFontSize();
        // SAFETY: the weight is a constant of AppKit.
        let digits = NSFont::monospacedDigitSystemFontOfSize_weight(size - 1.0, unsafe {
            NSFontWeightRegular
        });
        let time = label("", &digits, mtm);
        time.setAlignment(NSTextAlignment::Right);
        let time_width = if has_twelve_hours() {
            LONG_TIME_WIDTH
        } else {
            TIME_WIDTH
        };
        let title = label("", &NSFont::systemFontOfSize(size), mtm);
        let site = label("", &NSFont::systemFontOfSize(size - 1.0), mtm);
        for text in [&time, &site] {
            text.setTextColor(Some(&NSColor::secondaryLabelColor()));
        }
        // A long title gives way to the site.
        site.setContentCompressionResistancePriority_forOrientation(
            NSLayoutPriorityDefaultLow + 1.0,
            NSLayoutConstraintOrientation::Horizontal,
        );
        let icon = NSImageView::new(mtm);
        icon.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
        let check = HandButton::checkbox("", self, sel!(toggleRow:), mtm);
        let button = |symbol, label, action| HandButton::symbol(symbol, label, self, action, mtm);
        let quiet = vec![
            button(
                "plus.square.on.square",
                "Abrir en otra pestaña",
                sel!(openBehind:),
            ),
            button("xmark", "Quitar del historial", sel!(removeRow:)),
        ];

        let row = NSStackView::new(mtm);
        row.setSpacing(10.0);
        row.setEdgeInsets(NSEdgeInsets {
            top: 0.0,
            left: INSET,
            bottom: 0.0,
            right: INSET,
        });
        let first: [&NSView; 5] = [&check, &time, &icon, &title, &site];
        for view in first {
            row.addView_inGravity(view, NSStackViewGravity::Leading);
        }
        for button in &quiet {
            row.addView_inGravity(button, NSStackViewGravity::Trailing);
        }
        row.setCustomSpacing_afterView(2.0, &quiet[0]);
        activate(&[
            time.widthAnchor().constraintEqualToConstant(time_width),
            icon.widthAnchor().constraintEqualToConstant(ICON_SIDE),
            icon.heightAnchor().constraintEqualToConstant(ICON_SIDE),
        ]);
        let parts = Parts {
            texts: vec![time, title, site],
            icon: Some(icon),
            check: Some(check),
            quiet,
            ..Parts::default()
        };
        let cell = ListCell::new(Some(name), parts, mtm);
        cell.hold(&row);
        cell
    }

    fn icon(&self, address: &str) -> Option<Retained<NSImage>> {
        let iv = self.ivars();
        let site = history::site(address);
        if let Some(known) = iv.icons.borrow().get(site) {
            return known.clone();
        }
        let url = NSURL::URLWithString(&NSString::from_str(address));
        let icon = url.and_then(|url| iv.browser.icon_of(&url));
        iv.icons.borrow_mut().insert(site.into(), icon.clone());
        icon
    }
}

/// For a site without an icon. It has the color of the view.
fn globe() -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(ns_string!("globe"), None)
}
