//! The window with the history. It has in memory only what somebody saw of the list, and nothing when it is closed.

use std::cell::RefCell;
use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::history::{self, Visited};

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::history::visits::command_is_down;

const SIZE: NSSize = NSSize::new(720.0, 520.0);
const MARGIN: f64 = 16.0;
const ROW_HEIGHT: f64 = 26.0;
/// How many pages are read at a time.
const PART: usize = 200;
/// How many rows below the last one on the screen are always there.
const AHEAD: usize = 60;
/// Somebody may select everything and open it.
const MOST_TABS: usize = 20;

const TITLE: &str = "title";
const SITE: &str = "site";
const TIME: &str = "time";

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
    window: Retained<NSWindow>,
    search: Retained<NSSearchField>,
    table: Retained<PageTable>,
    scroll: Retained<NSScrollView>,
    remove: Retained<NSButton>,
    /// Takes the place of an empty list.
    nothing: Retained<NSTextField>,
    lines: RefCell<Vec<Line>>,
    dates: Dates,
}

define_class!(
    /// A table where Return opens and Delete removes.
    // SAFETY: NSTableView has no subclassing requirements, and `PageTable` does not implement `Drop`.
    #[unsafe(super(NSTableView))]
    #[thread_kind = MainThreadOnly]
    struct PageTable;

    impl PageTable {
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            match action_of(event) {
                Some(action) => self.act(action),
                None => unsafe { msg_send![super(self), keyDown: event] },
            }
        }

        /// The keys with Command come here and not as the others.
        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, event: &NSEvent) -> Bool {
            let focus = self.window().and_then(|window| window.firstResponder());
            let has_focus = focus.is_some_and(|focus| ptr::addr_eq(&*focus, self));
            if has_focus && action_of(event) == Some(sel!(openInNewTabs:)) {
                self.act(sel!(openInNewTabs:));
                return Bool::YES;
            }
            unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }
    }
);

impl PageTable {
    fn act(&self, action: Sel) {
        // SAFETY: the target implements what `action_of` gives.
        unsafe { self.sendAction_to(Some(action), self.target().as_deref()) };
    }
}

fn action_of(event: &NSEvent) -> Option<Sel> {
    let keys = event.charactersIgnoringModifiers()?.to_string();
    match keys.chars().next()? {
        '\r' | '\u{3}' if command_is_down(event) => Some(sel!(openInNewTabs:)),
        '\r' | '\u{3}' => Some(sel!(openSelected:)),
        '\u{7f}' | '\u{f728}' => Some(sel!(removeSelected:)),
        _ => None,
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `HistoryWindow` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct HistoryWindow;

    unsafe impl NSObjectProtocol for HistoryWindow {}

    unsafe impl NSWindowDelegate for HistoryWindow {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            let iv = self.ivars();
            iv.search.setStringValue(ns_string!(""));
            iv.lines.take();
            iv.table.reloadData();
        }
    }

    unsafe impl NSControlTextEditingDelegate for HistoryWindow {
        #[unsafe(method(controlTextDidChange:))]
        fn search_changed(&self, _notification: &NSNotification) {
            self.search();
        }

        /// From what was typed to the pages that it found.
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn search_key(&self, _control: &NSControl, _editor: &NSTextView, action: Sel) -> bool {
            let goes_down = action == sel!(moveDown:) || action == sel!(insertNewline:);
            if goes_down {
                self.select_page_from(0);
                self.window().makeFirstResponder(Some(&self.ivars().table));
            }
            goes_down
        }
    }

    unsafe impl NSTextFieldDelegate for HistoryWindow {}

    unsafe impl NSSearchFieldDelegate for HistoryWindow {}

    unsafe impl NSTableViewDataSource for HistoryWindow {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            self.ivars().lines.borrow().len() as NSInteger
        }
    }

    unsafe impl NSTableViewDelegate for HistoryWindow {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view(&self, table: &NSTableView, column: Option<&NSTableColumn>, row: NSInteger) -> Option<Retained<NSView>> {
            self.cell(table, column, row as usize).map(Retained::into_super)
        }

        #[unsafe(method(tableView:isGroupRow:))]
        fn is_group_row(&self, _table: &NSTableView, row: NSInteger) -> bool {
            self.page_at(row).is_none()
        }

        #[unsafe(method(tableView:shouldSelectRow:))]
        fn should_select_row(&self, _table: &NSTableView, row: NSInteger) -> bool {
            self.page_at(row).is_some()
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_changed(&self, _notification: &NSNotification) {
            let iv = self.ivars();
            iv.remove.setEnabled(iv.table.numberOfSelectedRows() > 0);
        }
    }

    impl HistoryWindow {
        #[unsafe(method(scrolled:))]
        fn scrolled(&self, _notification: &NSNotification) {
            self.read_ahead();
        }

        /// One on the name of a day is for no page.
        #[unsafe(method(doubleClicked:))]
        fn double_clicked(&self, table: &NSTableView) {
            if self.page_at(table.clickedRow()).is_none() {
                return;
            }
            let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
            let in_new_tabs = event.is_some_and(|event| command_is_down(&event));
            self.open(in_new_tabs);
        }

        #[unsafe(method(openSelected:))]
        fn open_selected(&self, _sender: &AnyObject) {
            self.open(false);
        }

        #[unsafe(method(openInNewTabs:))]
        fn open_in_new_tabs(&self, _sender: &AnyObject) {
            self.open(true);
        }

        #[unsafe(method(removeSelected:))]
        fn remove_selected(&self, _sender: &AnyObject) {
            let iv = self.ivars();
            let first = iv.table.selectedRowIndexes().firstIndex();
            let addresses = self.selected();
            if !addresses.is_empty() {
                iv.browser.run_from_window(Command::ForgetPages(addresses));
                self.select_page_from(first);
            }
        }

        #[unsafe(method(clear:))]
        fn clear(&self, _sender: &AnyObject) {
            self.ivars().browser.run_from_window(Command::AskToClearHistory);
        }
    }
);

impl HistoryWindow {
    pub fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;
        // SAFETY: `Ivars` owns the window, so closing it must not release it.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::ZERO, SIZE),
                style,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.setTitle(ns_string!("Historial"));
        window.setContentMinSize(NSSize::new(460.0, 260.0));
        window.setRestorable(false);
        window.center();

        // SAFETY: the signature of NSView's designated initializer.
        let table: Retained<PageTable> =
            unsafe { msg_send![PageTable::alloc(mtm), initWithFrame: NSRect::ZERO] };
        let nothing = NSTextField::labelWithString(ns_string!(""), mtm);
        nothing.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            window,
            search: NSSearchField::new(mtm),
            table,
            scroll: NSScrollView::new(mtm),
            remove: NSButton::new(mtm),
            nothing,
            lines: RefCell::default(),
            dates: Dates::new(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.prepare_table();
        this.fill_window();
        this
    }

    fn prepare_table(&self) {
        let iv = self.ivars();
        let (table, mtm) = (&iv.table, self.mtm());
        for (name, title, width) in [
            (TITLE, "Título", 420.0),
            (SITE, "Sitio", 180.0),
            (TIME, "Hora", 52.0),
        ] {
            let name = NSString::from_str(name);
            let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &name);
            // Nobody sees it, but VoiceOver says it.
            column.setTitle(&NSString::from_str(title));
            column.setWidth(width);
            table.addTableColumn(&column);
        }
        table.setHeaderView(None);
        table.setColumnAutoresizingStyle(
            NSTableViewColumnAutoresizingStyle::FirstColumnOnlyAutoresizingStyle,
        );
        table.setRowHeight(ROW_HEIGHT);
        table.setAllowsMultipleSelection(true);
        table.setAccessibilityLabel(Some(ns_string!("Páginas visitadas")));
        // SAFETY: `HistoryWindow` implements the actions, and lives as long as the table.
        unsafe {
            table.setDataSource(Some(ProtocolObject::from_ref(self)));
            table.setDelegate(Some(ProtocolObject::from_ref(self)));
            table.setTarget(Some(self));
            table.setDoubleAction(Some(sel!(doubleClicked:)));
        }
        iv.scroll.setHasVerticalScroller(true);
        iv.scroll.setDocumentView(Some(table));
        let clip = iv.scroll.contentView();
        clip.setPostsBoundsChangedNotifications(true);
        // SAFETY: `HistoryWindow` implements the method, and lives as long as the app.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                self,
                sel!(scrolled:),
                Some(NSViewBoundsDidChangeNotification),
                Some(&clip),
            );
        }
    }

    fn fill_window(&self) {
        let iv = self.ivars();
        iv.window.setDelegate(Some(ProtocolObject::from_ref(self)));
        // SAFETY: `HistoryWindow` outlives the field.
        unsafe { iv.search.setDelegate(Some(ProtocolObject::from_ref(self))) };
        let hint = ns_string!("Buscar por título o dirección");
        iv.search.setPlaceholderString(Some(hint));
        iv.search.setAccessibilityLabel(Some(hint));
        let clear = NSButton::new(self.mtm());
        for (button, title, action) in [
            (&iv.remove, "Quitar", sel!(removeSelected:)),
            (&clear, "Borrar historial…", sel!(clear:)),
        ] {
            button.setTitle(&NSString::from_str(title));
            button.setBezelStyle(NSBezelStyle::Push);
            // SAFETY: `HistoryWindow` implements both actions.
            unsafe {
                button.setTarget(Some(self));
                button.setAction(Some(action));
            }
        }
        iv.remove.setEnabled(false);
        let line = NSBox::new(self.mtm());
        line.setBoxType(NSBoxType::Separator);

        let content = iv
            .window
            .contentView()
            .expect("a window has a content view");
        let parts: [&NSView; 6] = [
            &iv.search,
            &iv.scroll,
            &iv.nothing,
            &line,
            &iv.remove,
            &clear,
        ];
        for part in parts {
            part.setTranslatesAutoresizingMaskIntoConstraints(false);
            content.addSubview(part);
        }
        let (left, right) = (content.leadingAnchor(), content.trailingAnchor());
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            iv.search
                .topAnchor()
                .constraintEqualToAnchor_constant(&content.topAnchor(), 12.0),
            iv.search
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&left, MARGIN),
            iv.search
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&right, -MARGIN),
            iv.scroll
                .topAnchor()
                .constraintEqualToAnchor_constant(&iv.search.bottomAnchor(), 12.0),
            iv.scroll.leadingAnchor().constraintEqualToAnchor(&left),
            iv.scroll.trailingAnchor().constraintEqualToAnchor(&right),
            iv.nothing
                .centerXAnchor()
                .constraintEqualToAnchor(&iv.scroll.centerXAnchor()),
            iv.nothing
                .centerYAnchor()
                .constraintEqualToAnchor(&iv.scroll.centerYAnchor()),
            line.topAnchor()
                .constraintEqualToAnchor(&iv.scroll.bottomAnchor()),
            line.leadingAnchor().constraintEqualToAnchor(&left),
            line.trailingAnchor().constraintEqualToAnchor(&right),
            iv.remove
                .topAnchor()
                .constraintEqualToAnchor_constant(&line.bottomAnchor(), 12.0),
            iv.remove
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&left, MARGIN),
            clear
                .centerYAnchor()
                .constraintEqualToAnchor(&iv.remove.centerYAnchor()),
            clear
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&right, -MARGIN),
            iv.remove
                .bottomAnchor()
                .constraintEqualToAnchor_constant(&content.bottomAnchor(), -12.0),
        ]));
        iv.window.setInitialFirstResponder(Some(&iv.search));
        // Tab goes through these. AppKit can find out on its own, but that takes as long as making the window.
        let stops: [&NSView; 4] = [&iv.search, &iv.table, &iv.remove, &clear];
        for (index, stop) in stops.iter().enumerate() {
            // SAFETY: all of them live as long as the window.
            unsafe { stop.setNextKeyView(Some(stops[(index + 1) % stops.len()])) };
        }
    }

    pub fn window(&self) -> &NSWindow {
        &self.ivars().window
    }

    /// Ready to search, with what there is now when it was closed.
    pub fn show(&self) {
        if !self.window().isVisible() {
            self.search();
        }
        self.window().makeKeyAndOrderFront(None);
        self.window().makeFirstResponder(Some(&self.ivars().search));
    }

    /// Reads again what it was showing. A closed window reads when it opens.
    pub fn refresh(&self) {
        if self.window().isVisible() {
            let pages = |lines: &[Line]| lines.iter().filter_map(Line::page).count();
            let shown = pages(&self.ivars().lines.borrow());
            self.read(shown.max(PART));
        }
    }

    fn search(&self) {
        self.read(PART);
        self.ivars().table.scrollRowToVisible(0);
    }

    /// The first `count` pages, in the place of what there was.
    fn read(&self, count: usize) {
        let iv = self.ivars();
        unsafe { iv.table.deselectAll(None) };
        iv.lines.take();
        self.add(count);
        let is_empty = iv.lines.borrow().is_empty();
        iv.nothing.setHidden(!is_empty);
        iv.nothing
            .setStringValue(if iv.search.stringValue().is_empty() {
                ns_string!("Aquí aparecen las páginas que visitas.")
            } else {
                ns_string!("Ninguna página tiene esas palabras.")
            });
        iv.table.reloadData();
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
        let seen = iv.table.rowsInRect(iv.table.visibleRect());
        let lines = iv.lines.borrow().len();
        if lines > 0 && seen.location + seen.length + AHEAD > lines && self.add(PART) {
            iv.table.noteNumberOfRowsChanged();
        }
    }

    /// Without new tabs it opens only the first one, in the tab in front.
    fn open(&self, in_new_tabs: bool) {
        let browser = &self.ivars().browser;
        let most = if in_new_tabs { MOST_TABS } else { 1 };
        for address in self.selected().into_iter().take(most) {
            browser.open_visited(&address, in_new_tabs);
        }
        // Somebody who opens new tabs may be choosing several.
        if !in_new_tabs {
            browser.window().makeKeyAndOrderFront(None);
        }
    }

    fn page_at(&self, row: NSInteger) -> Option<Visited> {
        let lines = self.ivars().lines.borrow();
        lines.get(row as usize)?.page().cloned()
    }

    fn selected(&self) -> Vec<String> {
        let rows = self.ivars().table.selectedRowIndexes();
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
            let table = &self.ivars().table;
            table.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(row), false);
            table.scrollRowToVisible(row as NSInteger);
        }
    }

    fn cell(
        &self,
        table: &NSTableView,
        column: Option<&NSTableColumn>,
        row: usize,
    ) -> Option<Retained<NSTableCellView>> {
        // The name of a day is as wide as the table, and has no column.
        let name = column.map_or_else(|| ns_string!("day").into(), |column| column.identifier());
        let (text, hint) = match (self.ivars().lines.borrow().get(row)?, &*name.to_string()) {
            (Line::Day(day), _) => (day.clone(), None),
            (Line::Page(page), TITLE) => (page.name().into(), Some(page.address.clone())),
            (Line::Page(page), SITE) => (history::site(&page.address).into(), None),
            (Line::Page(page), _) => (self.ivars().dates.time(page.last), None),
        };
        // SAFETY: only this function makes views for the table.
        let used = unsafe { table.makeViewWithIdentifier_owner(&name, None) };
        let cell = used
            .and_then(|view| view.downcast::<NSTableCellView>().ok())
            .unwrap_or_else(|| new_cell(&name, self.mtm()));
        if let Some(field) = unsafe { cell.textField() } {
            field.setStringValue(&NSString::from_str(&text));
        }
        cell.setToolTip(hint.map(|hint| NSString::from_str(&hint)).as_deref());
        Some(cell)
    }
}

fn new_cell(name: &NSString, mtm: MainThreadMarker) -> Retained<NSTableCellView> {
    let field = NSTextField::labelWithString(ns_string!(""), mtm);
    field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    let size = NSFont::systemFontSize();
    match name.to_string().as_str() {
        TITLE => (),
        SITE => field.setTextColor(Some(&NSColor::secondaryLabelColor())),
        TIME => {
            field.setTextColor(Some(&NSColor::secondaryLabelColor()));
            field.setAlignment(NSTextAlignment::Right);
            // SAFETY: the weight is a constant of AppKit.
            let font = NSFont::monospacedDigitSystemFontOfSize_weight(size, unsafe {
                NSFontWeightRegular
            });
            field.setFont(Some(&font));
        }
        _ => field.setFont(Some(&NSFont::boldSystemFontOfSize(size))),
    }
    let cell = NSTableCellView::new(mtm);
    cell.setIdentifier(Some(name));
    field.setTranslatesAutoresizingMaskIntoConstraints(false);
    cell.addSubview(&field);
    // SAFETY: the field is in the cell, which keeps it.
    unsafe { cell.setTextField(Some(&field)) };
    NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
        field
            .leadingAnchor()
            .constraintEqualToAnchor(&cell.leadingAnchor()),
        field
            .trailingAnchor()
            .constraintEqualToAnchor(&cell.trailingAnchor()),
        field
            .centerYAnchor()
            .constraintEqualToAnchor(&cell.centerYAnchor()),
    ]));
    cell
}

/// How the list says when.
struct Dates {
    calendar: Retained<NSCalendar>,
    day: Retained<NSDateFormatter>,
    day_of_a_year: Retained<NSDateFormatter>,
    time: Retained<NSDateFormatter>,
}

impl Dates {
    fn new() -> Self {
        let formatter = |format: &str| {
            let formatter = NSDateFormatter::new();
            let spanish = NSLocale::localeWithLocaleIdentifier(ns_string!("es"));
            formatter.setLocale(Some(&spanish));
            formatter.setDateFormat(Some(&NSString::from_str(format)));
            formatter
        };
        Self {
            calendar: NSCalendar::currentCalendar(),
            day: formatter("EEEE d 'de' MMMM"),
            day_of_a_year: formatter("EEEE d 'de' MMMM 'de' yyyy"),
            time: formatter("H:mm"),
        }
    }

    fn start_of_day(&self, time: i64) -> i64 {
        let start = self.calendar.startOfDayForDate(&date(time));
        (start.timeIntervalSince1970() * 1000.0) as i64
    }

    fn day(&self, time: i64) -> String {
        let date = date(time);
        if self.calendar.isDateInToday(&date) {
            return "Hoy".into();
        }
        if self.calendar.isDateInYesterday(&date) {
            return "Ayer".into();
        }
        let year = NSCalendarUnit::Year;
        let this_year =
            self.calendar
                .isDate_equalToDate_toUnitGranularity(&date, &NSDate::now(), year);
        let format = if this_year {
            &self.day
        } else {
            &self.day_of_a_year
        };
        format.stringFromDate(&date).to_string()
    }

    fn time(&self, time: i64) -> String {
        self.time.stringFromDate(&date(time)).to_string()
    }
}

fn date(time: i64) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(time as f64 / 1000.0)
}
