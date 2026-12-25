//! The window with what each tab uses. It reads only while somebody can see it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::history::site;
use bruma_extensions::package::Id;

use crate::browser::command::Command;
use crate::browser::{Browser, NO_TAB};
use crate::page::sleep::Stays;
use crate::page::tab::Tab;
use crate::page::web_tab::WebTab;
use crate::ui::button::HandButton;
use crate::usage::{self, Column, Engine, Line, Meter, Order, Pid, Share, Use};

const SIZE: NSSize = NSSize::new(620.0, 460.0);
const MARGIN: f64 = 20.0;
const ROW_HEIGHT: f64 = 26.0;
const TOTAL_SIZE: f64 = 34.0;
/// In seconds.
const READ_EVERY: f64 = 2.0;

/// Identifier, title and width. The first one takes the space that is left.
const COLUMNS: [(&str, &str, f64, Column); 3] = [
    ("name", "Nombre", 300.0, Column::Name),
    ("memory", "Memoria", 100.0, Column::Memory),
    ("cpu", "Procesador", 100.0, Column::Cpu),
];
const NAME: &str = COLUMNS[0].0;

/// What a row is about.
#[derive(Clone, PartialEq)]
enum Who {
    Tab(Retained<WebTab>),
    Extension(Id),
    Bruma,
    Shared,
    Spare,
}

/// Something that uses processes, before anybody knows how much.
struct Owner {
    who: Who,
    name: String,
    details: Vec<String>,
    processes: Vec<Pid>,
}

impl Owner {
    fn new(who: Who, name: &str, detail: &str, processes: Vec<Pid>) -> Self {
        Self {
            who,
            name: name.into(),
            details: vec![detail.into()],
            processes,
        }
    }
}

/// The window in words, for the automation channel.
pub struct Shown {
    /// Whether it updates on its own, which it only does in sight.
    pub is_reading: bool,
    pub total: String,
    pub summary: String,
    /// Whether it says that the total is not whole.
    pub missing: bool,
    pub message: String,
    pub can_sleep: bool,
    pub rows: Vec<ShownRow>,
}

pub struct ShownRow {
    /// Name, detail, memory and share of a core.
    pub texts: [String; 4],
    pub is_chosen: bool,
}

pub struct Ivars {
    browser: Retained<Browser>,
    window: Retained<NSWindow>,
    total: Retained<NSTextField>,
    summary: Retained<NSTextField>,
    /// Says that the total is not whole.
    missing: Retained<NSTextField>,
    table: Retained<UsageTable>,
    message: Retained<NSTextField>,
    sleep: Retained<HandButton>,
    lines: RefCell<Vec<Line<Who>>>,
    order: Cell<Order>,
    chosen: RefCell<Option<Who>>,
    /// Whether the selection moves because the rows do.
    arranging: Cell<bool>,
    meter: RefCell<Meter>,
    /// Only while the window is in sight.
    timer: RefCell<Option<Retained<NSTimer>>>,
}

define_class!(
    /// A table where Return does the same as a double click.
    // SAFETY: NSTableView has no subclassing requirements, and `UsageTable` does not implement `Drop`.
    #[unsafe(super(NSTableView))]
    #[thread_kind = MainThreadOnly]
    struct UsageTable;

    impl UsageTable {
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let keys = event.charactersIgnoringModifiers().unwrap_or_default();
            if ["\r", "\u{3}"].contains(&keys.to_string().as_str()) {
                // SAFETY: the target implements it.
                unsafe { self.sendAction_to(Some(sel!(showChosen:)), self.target().as_deref()) };
            } else {
                unsafe { msg_send![super(self), keyDown: event] }
            }
        }
    }
);

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `UsageWindow` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct UsageWindow;

    unsafe impl NSObjectProtocol for UsageWindow {}

    unsafe impl NSWindowDelegate for UsageWindow {
        /// Minimized, behind other windows, or in sight again.
        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn sight_changed(&self, _notification: &NSNotification) {
            self.follow_sight();
        }

        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            let iv = self.ivars();
            self.stop();
            iv.chosen.take();
            self.write("");
            iv.lines.take();
            iv.table.reloadData();
        }
    }

    unsafe impl NSTableViewDataSource for UsageWindow {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            self.ivars().lines.borrow().len() as NSInteger
        }

        #[unsafe(method(tableView:sortDescriptorsDidChange:))]
        fn order_changed(&self, table: &NSTableView, _old: &NSArray<NSSortDescriptor>) {
            let Some(first) = table.sortDescriptors().firstObject() else { return };
            let key = first.key().unwrap_or_default().to_string();
            if let Some((.., by)) = COLUMNS.iter().find(|(name, ..)| *name == key) {
                self.ivars().order.set(Order { by: *by, ascending: first.ascending() });
                let lines = self.ivars().lines.borrow().clone();
                self.show_lines(lines);
            }
        }
    }

    unsafe impl NSControlTextEditingDelegate for UsageWindow {}

    unsafe impl NSTableViewDelegate for UsageWindow {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view(&self, table: &NSTableView, column: Option<&NSTableColumn>, row: NSInteger) -> Option<Retained<NSView>> {
            self.cell(table, column, row as usize).map(Retained::into_super)
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_changed(&self, _notification: &NSNotification) {
            let iv = self.ivars();
            if iv.arranging.get() {
                return;
            }
            let row = iv.table.selectedRow() as usize;
            let chosen = iv.lines.borrow().get(row).map(|line| line.who.clone());
            iv.chosen.replace(chosen);
            self.write("");
            self.show_what_can_sleep();
        }
    }

    impl UsageWindow {
        /// One on the titles of the columns is for no row.
        #[unsafe(method(doubleClicked:))]
        fn double_clicked(&self, table: &NSTableView) {
            if table.clickedRow() >= 0 {
                self.go_to_chosen();
            }
        }

        #[unsafe(method(showChosen:))]
        fn show_chosen(&self, _sender: &AnyObject) {
            self.go_to_chosen();
        }

        #[unsafe(method(sleepChosen:))]
        fn sleep_chosen(&self, _sender: &AnyObject) {
            if let Some((index, _)) = self.chosen_tab() {
                self.ivars().browser.run_from_window(Command::SleepTab(index));
            }
        }
    }
);

impl UsageWindow {
    fn new(browser: &Browser) -> Retained<Self> {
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
        window.setTitle(ns_string!("Consumo"));
        window.setContentMinSize(NSSize::new(440.0, 280.0));
        window.setRestorable(false);
        window.center();

        // SAFETY: the signature of NSView's designated initializer.
        let table: Retained<UsageTable> =
            unsafe { msg_send![UsageTable::alloc(mtm), initWithFrame: NSRect::ZERO] };
        let label = || NSTextField::labelWithString(ns_string!(""), mtm);
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            window,
            total: label(),
            summary: label(),
            missing: label(),
            table,
            message: label(),
            sleep: HandButton::empty(mtm),
            lines: RefCell::default(),
            order: Cell::new(Order {
                by: Column::Memory,
                ascending: false,
            }),
            chosen: RefCell::default(),
            arranging: Cell::new(false),
            meter: RefCell::default(),
            timer: RefCell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.prepare_table();
        this.fill_window();
        this
    }

    fn prepare_table(&self) {
        let (table, mtm) = (&self.ivars().table, self.mtm());
        for (name, title, width, by) in COLUMNS {
            let name = NSString::from_str(name);
            let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &name);
            column.setTitle(&NSString::from_str(title));
            column.setWidth(width);
            // The first click on a figure asks for the biggest one.
            let ascending = by == Column::Name;
            let order = NSSortDescriptor::sortDescriptorWithKey_ascending(Some(&name), ascending);
            column.setSortDescriptorPrototype(Some(&order));
            if by != Column::Name {
                column.headerCell().setAlignment(NSTextAlignment::Right);
            }
            if by == Column::Cpu {
                column.setHeaderToolTip(Some(ns_string!("100 % es un núcleo entero.")));
            }
            if by == Column::Memory {
                table.setSortDescriptors(&NSArray::from_retained_slice(&[order]));
            }
            table.addTableColumn(&column);
        }
        table.setColumnAutoresizingStyle(
            NSTableViewColumnAutoresizingStyle::FirstColumnOnlyAutoresizingStyle,
        );
        table.setAllowsColumnReordering(false);
        table.setRowHeight(ROW_HEIGHT);
        table.setAccessibilityLabel(Some(ns_string!("Consumo de cada pestaña")));
        // SAFETY: `UsageWindow` implements the actions, and lives as long as the table.
        unsafe {
            table.setDataSource(Some(ProtocolObject::from_ref(self)));
            table.setDelegate(Some(ProtocolObject::from_ref(self)));
            table.setTarget(Some(self));
            table.setDoubleAction(Some(sel!(doubleClicked:)));
        }
    }

    fn fill_window(&self) {
        let (iv, mtm) = (self.ivars(), self.mtm());
        iv.window.setDelegate(Some(ProtocolObject::from_ref(self)));
        // SAFETY: the weight is a constant of AppKit.
        let big = NSFont::monospacedDigitSystemFontOfSize_weight(TOTAL_SIZE, unsafe {
            NSFontWeightSemibold
        });
        iv.total.setFont(Some(&big));
        iv.total
            .setAccessibilityLabel(Some(ns_string!("Memoria total")));
        iv.missing.setStringValue(ns_string!(
            "Falta parte de lo que usan la red y los gráficos, porque macOS no dice cuánto es."
        ));
        iv.missing.setHidden(true);
        for label in [&iv.summary, &iv.missing, &iv.message] {
            label.setTextColor(Some(&NSColor::secondaryLabelColor()));
            label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            // The window can be narrower than the text.
            label.setContentCompressionResistancePriority_forOrientation(
                NSLayoutPriorityDefaultLow,
                NSLayoutConstraintOrientation::Horizontal,
            );
        }
        let top = NSStackView::new(mtm);
        top.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        top.setAlignment(NSLayoutAttribute::Leading);
        top.setSpacing(2.0);
        for label in [&iv.total, &iv.summary, &iv.missing] {
            top.addArrangedSubview(label);
        }
        iv.sleep.setTitle(ns_string!("Dormir"));
        iv.sleep.setBezelStyle(NSBezelStyle::Push);
        iv.sleep.setEnabled(false);
        let hint = "Libera la memoria de la pestaña. Vuelve a cargarse cuando la abres.";
        iv.sleep.setToolTip(Some(&NSString::from_str(hint)));
        // SAFETY: `UsageWindow` implements the action.
        unsafe {
            iv.sleep.setTarget(Some(self));
            iv.sleep.setAction(Some(sel!(sleepChosen:)));
        }
        let scroll = NSScrollView::new(mtm);
        scroll.setHasVerticalScroller(true);
        scroll.setDocumentView(Some(&iv.table));
        let line = NSBox::new(mtm);
        line.setBoxType(NSBoxType::Separator);

        let content = iv
            .window
            .contentView()
            .expect("a window has a content view");
        let parts: [&NSView; 5] = [&top, &scroll, &line, &iv.message, &iv.sleep];
        for part in parts {
            part.setTranslatesAutoresizingMaskIntoConstraints(false);
            content.addSubview(part);
        }
        let (left, right) = (content.leadingAnchor(), content.trailingAnchor());
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            top.topAnchor()
                .constraintEqualToAnchor_constant(&content.topAnchor(), 12.0),
            top.leadingAnchor()
                .constraintEqualToAnchor_constant(&left, MARGIN),
            top.trailingAnchor()
                .constraintEqualToAnchor_constant(&right, -MARGIN),
            scroll
                .topAnchor()
                .constraintEqualToAnchor_constant(&top.bottomAnchor(), 12.0),
            scroll.leadingAnchor().constraintEqualToAnchor(&left),
            scroll.trailingAnchor().constraintEqualToAnchor(&right),
            line.topAnchor()
                .constraintEqualToAnchor(&scroll.bottomAnchor()),
            line.leadingAnchor().constraintEqualToAnchor(&left),
            line.trailingAnchor().constraintEqualToAnchor(&right),
            iv.message
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&left, MARGIN),
            iv.message
                .trailingAnchor()
                .constraintLessThanOrEqualToAnchor_constant(&iv.sleep.leadingAnchor(), -12.0),
            iv.message
                .centerYAnchor()
                .constraintEqualToAnchor(&iv.sleep.centerYAnchor()),
            iv.sleep
                .topAnchor()
                .constraintEqualToAnchor_constant(&line.bottomAnchor(), 12.0),
            iv.sleep
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&right, -MARGIN),
            iv.sleep
                .bottomAnchor()
                .constraintEqualToAnchor_constant(&content.bottomAnchor(), -12.0),
        ]));
        content.layoutSubtreeIfNeeded();
        iv.table.sizeToFit();
        iv.window.setInitialFirstResponder(Some(&iv.table));
        // SAFETY: both live as long as the window.
        unsafe {
            iv.table.setNextKeyView(Some(&iv.sleep));
            iv.sleep.setNextKeyView(Some(&iv.table));
        }
    }

    pub fn window(&self) -> &NSWindow {
        &self.ivars().window
    }

    fn show(&self) {
        self.window().makeKeyAndOrderFront(None);
        self.follow_sight();
        // AppKit takes a moment to say that a new window is in sight.
        if !self.is_reading() {
            self.refresh();
        }
    }

    fn is_reading(&self) -> bool {
        self.ivars().timer.borrow().is_some()
    }

    fn follow_sight(&self) {
        let window = self.window();
        let visible = NSWindowOcclusionState::Visible;
        if !(window.isVisible() && window.occlusionState().contains(visible)) {
            return self.stop();
        }
        if self.is_reading() {
            return;
        }
        self.refresh();
        let this = self.retain();
        let read = RcBlock::new(move |_| this.refresh());
        // SAFETY: the main thread schedules the timer and runs it.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(READ_EVERY, true, &read)
        };
        timer.setTolerance(READ_EVERY / 10.0);
        self.ivars().timer.replace(Some(timer));
    }

    fn stop(&self) {
        if let Some(timer) = self.ivars().timer.take() {
            timer.invalidate();
        }
        // The next reading would say what happened while nobody was looking.
        self.ivars().meter.take();
    }

    /// Reads everything once more.
    fn refresh(&self) {
        let iv = self.ivars();
        if !iv.window.isVisible() {
            return;
        }
        let (owners, is_whole) = iv.browser.owners();
        let processes = owners.iter().flat_map(|owner| &owner.processes);
        let readings: HashMap<_, _> = processes
            .filter_map(|process| Some((*process, usage::read(*process)?)))
            .collect();
        let uses = iv.meter.borrow_mut().measure(readings);
        let lines = lines(owners, &uses);

        let total = usage::total(&lines);
        let total_text = NSString::from_str(&usage::total_text(total.memory));
        iv.total.setStringValue(&total_text);
        let summary = NSString::from_str(&summary(&iv.browser.tabs().0, total.cpu));
        iv.summary.setStringValue(&summary);
        iv.missing.setHidden(is_whole);
        self.show_lines(lines);
    }

    fn show_lines(&self, mut lines: Vec<Line<Who>>) {
        let iv = self.ivars();
        usage::sort(&mut lines, iv.order.get());
        let who = |lines: &[Line<Who>]| lines.iter().map(|l| l.who.clone()).collect::<Vec<_>>();
        let rows = who(&lines);
        let are_the_same = who(&iv.lines.borrow()) == rows;
        iv.lines.replace(lines);
        if are_the_same {
            // Keeps the cells, and with them where VoiceOver is.
            self.update_cells();
        } else {
            iv.arranging.set(true);
            iv.table.reloadData();
            let chosen = iv.chosen.borrow().clone();
            let row = rows.iter().position(|who| Some(who) == chosen.as_ref());
            let row = row.map_or_else(NSIndexSet::indexSet, NSIndexSet::indexSetWithIndex);
            iv.table.selectRowIndexes_byExtendingSelection(&row, false);
            iv.arranging.set(false);
        }
        self.show_what_can_sleep();
    }

    fn update_cells(&self) {
        let iv = self.ivars();
        let lines = iv.lines.borrow().clone();
        for (row, line) in lines.iter().enumerate() {
            for column in 0..COLUMNS.len() {
                // The ones out of sight are filled when they appear.
                let view = iv.table.viewAtColumn_row_makeIfNecessary(
                    column as NSInteger,
                    row as NSInteger,
                    false,
                );
                if let Some(cell) = view.and_then(|v| v.downcast::<NSTableCellView>().ok()) {
                    fill(&cell, line);
                }
            }
        }
    }

    fn cell(
        &self,
        table: &NSTableView,
        column: Option<&NSTableColumn>,
        row: usize,
    ) -> Option<Retained<NSTableCellView>> {
        let line = self.ivars().lines.borrow().get(row)?.clone();
        let name = column?.identifier();
        // SAFETY: only this function makes views for the table.
        let used = unsafe { table.makeViewWithIdentifier_owner(&name, None) };
        let cell = used
            .and_then(|view| view.downcast::<NSTableCellView>().ok())
            .unwrap_or_else(|| new_cell(&name, self.mtm()));
        fill(&cell, &line);
        Some(cell)
    }

    fn go_to_chosen(&self) {
        let browser = &self.ivars().browser;
        match self.chosen_tab() {
            Some((index, _)) => {
                browser.run_from_window(Command::SelectTab(index));
                browser.window().makeKeyAndOrderFront(None);
            }
            None => NSBeep(),
        }
    }

    /// With its position now.
    fn chosen_tab(&self) -> Option<(usize, Tab)> {
        let chosen = self.ivars().chosen.borrow().clone();
        let Who::Tab(web) = chosen? else {
            return None;
        };
        let browser = &self.ivars().browser;
        Some((browser.index_of(&web)?, browser.tab(&web)?))
    }

    fn show_what_can_sleep(&self) {
        let front = self.ivars().browser.tabs().1;
        let tab = self.chosen_tab();
        let can = tab.is_some_and(|(index, tab)| index != front && tab.page().is_some());
        self.ivars().sleep.setEnabled(can);
    }

    fn write(&self, text: &str) {
        let message = &self.ivars().message;
        let text = NSString::from_str(text);
        message.setStringValue(&text);
        message.setToolTip(Some(&text));
    }

    /// VoiceOver reads it too.
    fn say(&self, text: &str) {
        let iv = self.ivars();
        if !iv.window.isVisible() {
            return;
        }
        self.write(text);
        let text = NSString::from_str(text);
        // SAFETY: the names are constants of AppKit, and the value of the key is a string.
        unsafe {
            let said =
                NSDictionary::from_slices(&[NSAccessibilityAnnouncementKey], &[text.as_ref()]);
            NSAccessibilityPostNotificationWithUserInfo(
                &iv.window,
                NSAccessibilityAnnouncementRequestedNotification,
                Some(&said),
            );
        }
    }

    /// A window that is covered, as those of a test can be, reads first.
    pub fn shown(&self) -> Shown {
        if !self.is_reading() {
            self.refresh();
        }
        let iv = self.ivars();
        let chosen = iv.chosen.borrow().clone();
        let lines = iv.lines.borrow().clone();
        let rows = lines.iter().map(|line| ShownRow {
            texts: texts(line),
            is_chosen: Some(&line.who) == chosen.as_ref(),
        });
        Shown {
            is_reading: self.is_reading(),
            total: iv.total.stringValue().to_string(),
            summary: iv.summary.stringValue().to_string(),
            missing: !iv.missing.isHidden(),
            message: iv.message.stringValue().to_string(),
            can_sleep: iv.sleep.isEnabled(),
            rows: rows.collect(),
        }
    }
}

impl Browser {
    pub fn show_usage(&self) {
        let window = self.usage_window().borrow().clone();
        let window = window.unwrap_or_else(|| {
            let window = UsageWindow::new(self);
            self.usage_window().replace(Some(window.clone()));
            window
        });
        window.show();
    }

    /// The private tabs ended, and the window can still have their names.
    pub fn forget_usage(&self) {
        let window = self.usage_window().borrow().clone();
        if let Some(window) = window {
            window.write("");
            window.ivars().lines.take();
            window.ivars().table.reloadData();
            window.refresh();
        }
    }

    /// The window with the consumption says how it went.
    pub fn ask_to_sleep(&self, index: usize) -> Result<(), &'static str> {
        let window = self.usage_window().borrow().clone();
        let tab = self.tabs().0.into_iter().nth(index);
        let name = tab.ok_or(NO_TAB)?.label().to_string();
        if let Some(window) = &window {
            // It stays there when the page does not answer.
            window.write("Comprobando que no se pierda nada…");
        }
        self.sleep_tab(
            index,
            Rc::new(move |result: Result<(), Stays>| {
                let Some(window) = &window else { return };
                window.say(&match result {
                    Ok(()) => format!("«{name}» duerme."),
                    Err(why) => format!("«{name}» sigue despierta: {}.", why.text()),
                });
                window.refresh();
            }),
        )
    }

    /// Everything that uses processes, and whether that is all.
    fn owners(&self) -> (Vec<Owner>, bool) {
        let running = self.running_extensions().into_iter();
        let mut owners: Vec<_> = running
            .map(|(id, name, process)| {
                Owner::new(Who::Extension(id), &name, "Extensión", vec![process])
            })
            .collect();
        let (tabs, front) = self.tabs();
        let names: Vec<_> = tabs.iter().map(|tab| tab.label().to_string()).collect();
        for (index, tab) in tabs.iter().enumerate() {
            let name = names[index].clone();
            let mut details = Vec::new();
            let url = tab.url().to_string();
            if names.iter().filter(|other| **other == name).count() > 1 && !url.is_empty() {
                details.push(site(&url).into());
            }
            if tab.is_private() {
                details.push("Privada".into());
            }
            if index == front {
                details.push("Al frente".into());
            }
            if tab.page().is_none() {
                details.push("Dormida".into());
            }
            owners.push(Owner {
                who: Who::Tab(tab.web.clone()),
                name,
                details,
                processes: tab
                    .views()
                    .filter_map(|view| usage::process_of(view))
                    .collect(),
            });
        }
        let own = vec![std::process::id() as Pid];
        owners.push(Owner::new(Who::Bruma, "Bruma", "El navegador", own));
        let (engine, helpers) = (usage::engine(), usage::helpers());
        // They include the ones that WebKit knows.
        let is_whole = helpers.is_some();
        let Engine { mut shared, pages } = engine.unwrap_or_default();
        let has_owner = |process: &Pid| owners.iter().any(|o| o.processes.contains(process));
        let spare: Vec<_> = pages.into_iter().filter(|p| !has_owner(p)).collect();
        for helper in helpers.unwrap_or_default() {
            if !has_owner(&helper) && !spare.contains(&helper) && !shared.contains(&helper) {
                shared.push(helper);
            }
        }
        let what = "Para todas las pestañas";
        owners.push(Owner::new(Who::Shared, "Red y gráficos", what, shared));
        if !spare.is_empty() {
            let what = "Para abrir páginas y volver más rápido";
            owners.push(Owner::new(Who::Spare, "Reserva", what, spare));
        }
        (owners, is_whole)
    }
}

fn lines(owners: Vec<Owner>, uses: &HashMap<Pid, Use>) -> Vec<Line<Who>> {
    let processes: Vec<_> = owners.iter().map(|owner| owner.processes.clone()).collect();
    let shares = usage::share(&processes, uses);
    let own = |index: usize| match shares[index] {
        Share::Own(uses) => uses,
        Share::With(_) => Use::default(),
    };
    let names: Vec<_> = owners.iter().map(|owner| owner.name.clone()).collect();
    let line = |(index, owner): (usize, Owner)| {
        let mut details = owner.details;
        let (uses, counts) = match shares[index] {
            Share::Own(uses) => (uses, true),
            Share::With(first) => {
                details.push(format!("Se cuenta en «{}»", names[first]));
                (own(first), false)
            }
        };
        let guests = shares.iter().zip(&names);
        let guests = guests.filter(|(share, _)| **share == Share::With(index));
        let guests: Vec<_> = guests.map(|(_, name)| format!("«{name}»")).collect();
        if !guests.is_empty() {
            details.push(format!("Incluye {}", guests.join(", ")));
        }
        Line {
            who: owner.who,
            name: owner.name,
            detail: details.join(" · "),
            uses,
            counts,
        }
    };
    owners.into_iter().enumerate().map(line).collect()
}

fn summary(tabs: &[Tab], cpu: Option<f64>) -> String {
    let asleep = tabs.iter().filter(|tab| tab.page().is_none()).count();
    let tabs = match tabs.len() {
        1 => "1 pestaña".into(),
        count => format!("{count} pestañas"),
    };
    let asleep = match asleep {
        0 => String::new(),
        1 => ", 1 dormida".into(),
        count => format!(", {count} dormidas"),
    };
    let cpu = cpu.map_or_else(String::new, |cpu| {
        format!(" · {} de un núcleo", usage::cpu_text(Some(cpu)))
    });
    format!("Memoria de Bruma con {tabs}{asleep}{cpu}")
}

/// Name, detail, memory and share of a core. The figures of a line that counts in another one are there.
fn texts(line: &Line<Who>) -> [String; 4] {
    let (memory, cpu) = if line.counts {
        let uses = line.uses;
        (usage::memory_text(uses.memory), usage::cpu_text(uses.cpu))
    } else {
        Default::default()
    };
    [line.name.clone(), line.detail.clone(), memory, cpu]
}

fn new_cell(name: &NSString, mtm: MainThreadMarker) -> Retained<NSTableCellView> {
    let cell = NSTableCellView::new(mtm);
    cell.setIdentifier(Some(name));
    let label = || {
        let label = NSTextField::labelWithString(ns_string!(""), mtm);
        label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        label.setTranslatesAutoresizingMaskIntoConstraints(false);
        cell.addSubview(&label);
        let middle = label.centerYAnchor();
        middle
            .constraintEqualToAnchor(&cell.centerYAnchor())
            .setActive(true);
        label
    };
    let text = label();
    // SAFETY: the text is in the cell, which keeps it.
    unsafe { cell.setTextField(Some(&text)) };
    // Where the titles of the columns start.
    let starts = text
        .leadingAnchor()
        .constraintEqualToAnchor_constant(&cell.leadingAnchor(), 2.0);
    let ends = |label: &NSTextField| {
        label
            .trailingAnchor()
            .constraintEqualToAnchor(&cell.trailingAnchor())
    };
    if name.to_string() != NAME {
        text.setAlignment(NSTextAlignment::Right);
        // SAFETY: the weight is a constant of AppKit.
        let font =
            NSFont::monospacedDigitSystemFontOfSize_weight(NSFont::systemFontSize(), unsafe {
                NSFontWeightRegular
            });
        text.setFont(Some(&font));
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            starts,
            ends(&text),
        ]));
        return cell;
    }
    let detail = label();
    detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let small = NSFont::systemFontOfSize(NSFont::smallSystemFontSize());
    detail.setFont(Some(&small));
    // A long title gives way first, but keeps almost half of the cell.
    for (label, resistance) in [(&text, 250.0), (&detail, 500.0)] {
        let horizontal = NSLayoutConstraintOrientation::Horizontal;
        label.setContentCompressionResistancePriority_forOrientation(resistance, horizontal);
        label.setContentHuggingPriority_forOrientation(750.0, horizontal);
    }
    NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
        starts,
        detail
            .leadingAnchor()
            .constraintEqualToAnchor_constant(&text.trailingAnchor(), 8.0),
        detail
            .trailingAnchor()
            .constraintLessThanOrEqualToAnchor(&cell.trailingAnchor()),
        detail
            .widthAnchor()
            .constraintLessThanOrEqualToAnchor_multiplier(&cell.widthAnchor(), 0.55),
    ]));
    cell
}

fn fill(cell: &NSTableCellView, line: &Line<Who>) {
    let [name, detail, memory, cpu] = texts(line);
    let own = match cell.identifier().unwrap_or_default().to_string().as_str() {
        NAME => vec![name.clone(), detail.clone()],
        "memory" => vec![memory],
        _ => vec![cpu],
    };
    let labels = cell.subviews();
    let labels = labels
        .iter()
        .filter_map(|view| view.downcast::<NSTextField>().ok());
    for (label, text) in labels.zip(&own) {
        label.setStringValue(&NSString::from_str(text));
    }
    if own.len() > 1 {
        let whole = NSString::from_str(format!("{name}\n{detail}").trim_end());
        cell.setToolTip(Some(&whole));
    }
}
