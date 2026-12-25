//! All the downloads in a tab, with what the other runs finished.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use serde_json::{Value, json};

use bruma_core::history::{searchable, words};

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::downloads::Download;
use crate::downloads::row::{self, Hands, can_open};
use crate::inner::InnerPage;
use crate::ui::button::HandButton;
use crate::ui::dates::Dates;
use crate::ui::layout::{Ground, Layout, activate, label};
use crate::ui::list::{Edge, List, ListCell, TITLE_HEIGHT};

const ROW_HEIGHT: f64 = 56.0;
const RUNNING_HEIGHT: f64 = 68.0;
const SEARCH_WIDTH: f64 = 220.0;
/// From the edge of the card.
const INSET: f64 = 14.0;
/// With fewer, all of them are in sight and nobody has to look for one.
const MANY: usize = 10;

enum Line {
    /// Its name goes above its files.
    Day(String),
    File(Box<Download>),
}

impl Line {
    fn file(&self) -> Option<&Download> {
        match self {
            Self::File(one) => Some(one),
            Self::Day(_) => None,
        }
    }

    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Day(day), Self::Day(other)) => day == other,
            (Self::File(one), Self::File(other)) => row::is_same_row(one, other),
            _ => false,
        }
    }
}

pub struct Ivars {
    browser: Retained<Browser>,
    hands: Retained<Hands>,
    ground: Retained<Ground>,
    search: Retained<NSSearchField>,
    clear: Retained<HandButton>,
    list: Retained<List>,
    /// Takes the place of an empty list.
    nothing: Retained<NSTextField>,
    lines: RefCell<Vec<Line>>,
    dates: Dates,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `DownloadsPage` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct DownloadsPage;

    unsafe impl NSObjectProtocol for DownloadsPage {}

    unsafe impl NSControlTextEditingDelegate for DownloadsPage {
        #[unsafe(method(controlTextDidChange:))]
        fn search_changed(&self, _notification: &NSNotification) {
            self.read();
        }
    }

    unsafe impl NSTextFieldDelegate for DownloadsPage {}

    unsafe impl NSSearchFieldDelegate for DownloadsPage {}

    unsafe impl NSTableViewDataSource for DownloadsPage {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            self.ivars().lines.borrow().len() as NSInteger
        }
    }

    unsafe impl NSTableViewDelegate for DownloadsPage {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view(&self, _table: &NSTableView, _column: Option<&NSTableColumn>, row: NSInteger) -> Option<Retained<NSView>> {
            self.cell(row as usize).map(|cell| Retained::into_super(Retained::into_super(cell)))
        }

        #[unsafe(method_id(tableView:rowViewForRow:))]
        fn row_view(&self, _table: &NSTableView, row: NSInteger) -> Option<Retained<NSTableRowView>> {
            let row = row as usize;
            let opens = self.file(row).is_some_and(|one| can_open(&one));
            Some(Retained::into_super(self.ivars().list.row(row, self.edge(row), opens)))
        }

        #[unsafe(method(tableView:heightOfRow:))]
        fn height(&self, _table: &NSTableView, row: NSInteger) -> f64 {
            match self.file(row as usize) {
                None => TITLE_HEIGHT,
                Some(one) if row::has_bar(&one) => RUNNING_HEIGHT,
                Some(_) => ROW_HEIGHT,
            }
        }

        #[unsafe(method(tableView:shouldSelectRow:))]
        fn should_select_row(&self, _table: &NSTableView, row: NSInteger) -> bool {
            self.file(row as usize).is_some()
        }
    }

    impl DownloadsPage {
        /// The files may have gone somewhere else while the tab was behind.
        #[unsafe(method(listAppeared:))]
        fn appeared(&self, _list: &List) {
            self.read();
            let browser = &self.ivars().browser;
            if browser.downloads().were_seen() {
                browser.download_list().refresh();
            }
        }

        #[unsafe(method(scrolled:))]
        fn scrolled(&self, _notification: &NSNotification) {
            self.ivars().list.hover_again();
        }

        #[unsafe(method(pressRow:))]
        fn press_row(&self, list: &List) {
            if let Some(press) = list.pressed() {
                self.open(press.row);
            }
        }

        #[unsafe(method(openSelected:))]
        fn open_selected(&self, _sender: &AnyObject) {
            if let Some(row) = self.selected() {
                self.open(row);
            }
        }

        #[unsafe(method(removeSelected:))]
        fn remove_selected(&self, _sender: &AnyObject) {
            let Some(row) = self.selected() else { return };
            if let Some(one) = self.file(row) {
                self.run(Command::ForgetDownload(one.id));
                self.select_from(row);
            }
        }

        #[unsafe(method(clear:))]
        fn clear(&self, _sender: &AnyObject) {
            self.run(Command::ClearDownloads);
        }
    }
);

impl InnerPage for Retained<DownloadsPage> {
    fn view(&self) -> &NSView {
        &self.ivars().ground
    }

    /// Behind it waits: it reads when its tab comes back.
    fn refresh(&self) {
        let iv = self.ivars();
        if iv.list.window().is_none() {
            return;
        }
        iv.browser.downloads().were_seen();
        let new = self.lines();
        let is_same = {
            let old = iv.lines.borrow();
            old.len() == new.len() && old.iter().zip(&new).all(|(old, new)| old.is_same(new))
        };
        if !is_same {
            return self.show(new);
        }
        // The rows stay, and a button in one of them can be under a finger.
        for row in iv.list.rows_in_sight() {
            let one = new.get(row).and_then(Line::file);
            if let Some((one, cell)) = one.zip(iv.list.cell(row)) {
                row::update(cell.parts(), one);
            }
        }
        iv.lines.replace(new);
    }

    fn first(&self) -> Option<&NSResponder> {
        Some(&self.ivars().list)
    }

    fn search(&self) -> bool {
        let iv = self.ivars();
        if let Some(window) = iv.ground.window().filter(|_| !iv.search.isHidden()) {
            window.makeFirstResponder(Some(&iv.search));
        }
        // Without its box there is still nothing else to look in.
        true
    }

    fn state(&self) -> Value {
        let iv = self.ivars();
        let lines = iv.lines.borrow();
        let rows = lines.iter().enumerate().map(|(row, line)| match line {
            Line::Day(day) => json!({ "day": day }),
            Line::File(one) => json!({
                "id": one.id,
                "name": one.name,
                "line": row::describe(one),
                "part": iv.list.cell(row).and_then(|cell| Some(cell.parts().bar.as_ref()?.doubleValue())),
                "at": iv.list.middle_of(row, &iv.ground),
            }),
        });
        json!({ "rows": rows.collect::<Vec<_>>() })
    }
}

impl DownloadsPage {
    pub fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        let search = NSSearchField::new(mtm);
        let list = List::new("Descargas", mtm);
        let nothing = label("", &NSFont::systemFontOfSize(NSFont::systemFontSize()), mtm);
        nothing.setTextColor(Some(&NSColor::secondaryLabelColor()));
        // The button needs the page, which does not exist yet.
        let clear = HandButton::new("Vaciar la lista", &NSObject::new(), sel!(clear:), mtm);
        clear.setToolTip(Some(ns_string!("Los archivos se quedan donde están")));
        let scroll = NSScrollView::new(mtm);
        let ground = Layout::with_list("Descargas", &[&search, &clear], &scroll, mtm);
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            hands: Hands::new(browser),
            ground,
            search,
            clear,
            list,
            nothing,
            lines: RefCell::default(),
            dates: Dates::new(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.fill(&scroll);
        this
    }

    fn fill(&self, scroll: &NSScrollView) {
        let iv = self.ivars();
        // SAFETY: `DownloadsPage` implements the action, and the field does not keep its delegate.
        unsafe {
            iv.clear.setTarget(Some(self));
            iv.search.setDelegate(Some(ProtocolObject::from_ref(self)));
        }
        let hint = ns_string!("Buscar por nombre o sitio");
        iv.search.setPlaceholderString(Some(hint));
        iv.search.setAccessibilityLabel(Some(hint));
        let width = iv.search.widthAnchor();
        let width = width.constraintEqualToConstant(SEARCH_WIDTH);
        width.setPriority(NSLayoutPriorityDefaultLow);
        activate(&[width]);
        iv.list.connect(
            ProtocolObject::from_ref(self),
            ProtocolObject::from_ref(self),
            self,
        );
        iv.list.put_in(scroll, self);
        iv.nothing
            .setTranslatesAutoresizingMaskIntoConstraints(false);
        iv.ground.addSubview(&iv.nothing);
        let (across, down) = (iv.nothing.centerXAnchor(), iv.nothing.centerYAnchor());
        activate(&[
            across.constraintEqualToAnchor(&iv.ground.centerXAnchor()),
            down.constraintEqualToAnchor(&scroll.centerYAnchor()),
        ]);
    }

    fn run(&self, command: Command) {
        self.ivars().browser.run_from_window(command);
    }

    fn read(&self) {
        self.show(self.lines());
    }

    /// The ones with what somebody looks for, and the name of each day before its first one.
    fn lines(&self) -> Vec<Line> {
        let iv = self.ivars();
        let all = iv.browser.downloads().with_earlier();
        iv.search.setHidden(all.len() <= MANY);
        iv.clear.setHidden(!all.iter().any(Download::is_over));
        let text = if iv.search.isHidden() {
            String::new()
        } else {
            iv.search.stringValue().to_string()
        };
        let wanted = words(&text);
        let mut day = i64::MAX;
        let mut lines = Vec::with_capacity(all.len());
        for one in all {
            let own = searchable(&one.site().unwrap_or_default(), &one.name);
            if !wanted.iter().all(|word| own.contains(word.as_str())) {
                continue;
            }
            if one.at < day {
                day = iv.dates.start_of_day(one.at);
                lines.push(Line::Day(iv.dates.day(one.at)));
            }
            lines.push(Line::File(Box::new(one)));
        }
        lines
    }

    /// What was chosen stays so.
    fn show(&self, lines: Vec<Line>) {
        let iv = self.ivars();
        let chosen = self.selected().and_then(|row| self.file(row));
        iv.nothing.setHidden(!lines.is_empty());
        iv.nothing.setStringValue(if iv.search.isHidden() {
            ns_string!("Aquí aparecen los archivos que descargas.")
        } else {
            ns_string!("Ninguna descarga tiene esas palabras.")
        });
        let is_chosen = |line: &Line| {
            line.file()
                .zip(chosen.as_ref())
                .is_some_and(|(a, b)| a.id == b.id)
        };
        let row = lines.iter().position(is_chosen);
        iv.lines.replace(lines);
        iv.list.reloadData();
        if let Some(row) = row {
            iv.list.select(row);
        }
        iv.list.hover_again();
    }

    fn file(&self, row: usize) -> Option<Download> {
        self.ivars().lines.borrow().get(row)?.file().cloned()
    }

    fn selected(&self) -> Option<usize> {
        self.ivars().list.selectedRow().try_into().ok()
    }

    /// The first file that is not above `row`, or the last one.
    fn select_from(&self, row: usize) {
        let count = self.ivars().lines.borrow().len();
        let mut rows = (row..count).chain((0..row.min(count)).rev());
        if let Some(row) = rows.find(|row| self.file(*row).is_some()) {
            self.ivars().list.select(row);
        }
    }

    fn open(&self, row: usize) {
        if let Some(one) = self.file(row).filter(can_open) {
            self.run(Command::OpenDownload(one.id));
        }
    }

    fn edge(&self, row: usize) -> Edge {
        let lines = self.ivars().lines.borrow();
        let is_file = |row: usize| lines.get(row).is_some_and(|line| line.file().is_some());
        if is_file(row) {
            Edge::between(row > 0 && is_file(row - 1), is_file(row + 1))
        } else {
            Edge::Outside
        }
    }

    fn cell(&self, row: usize) -> Option<Retained<ListCell>> {
        let iv = self.ivars();
        let one = match iv.lines.borrow().get(row)? {
            Line::Day(day) => return Some(iv.list.title(day)),
            Line::File(one) => one.clone(),
        };
        let (view, parts) = iv.hands.row(&one, true);
        view.setEdgeInsets(NSEdgeInsets {
            top: 0.0,
            left: INSET,
            bottom: 0.0,
            right: INSET,
        });
        // What it has depends on how the download is, so no other can use it.
        let cell = ListCell::new(None, parts, self.mtm());
        cell.hold(&view);
        Some(cell)
    }
}
