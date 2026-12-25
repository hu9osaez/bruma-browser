//! The button and the list of the downloads. It only shows them: what its controls do are commands of the browser.

use std::cell::{OnceCell, RefCell};
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use crate::browser::Browser;
use crate::command::Command;
use crate::downloads::{Download, Reason, State};

const WIDTH: f64 = 380.0;
const ROW: f64 = 54.0;
const FOOTER: f64 = 44.0;
/// What the table leaves above the first row and under the last.
const EDGES: f64 = 20.0;
/// With more, the list scrolls.
const MOST_ROWS: usize = 6;
const ICON_SIZE: f64 = 32.0;
/// In seconds, and only while something runs and the list is open.
const REFRESH_EVERY: f64 = 0.5;
/// The tag of the line that says how a download is. A button has the number of its download, and other views have -1.
const LINE: NSInteger = NSInteger::MAX;

pub struct Ivars {
    browser: OnceCell<Retained<Browser>>,
    button: Retained<NSToolbarItem>,
    popover: Retained<NSPopover>,
    table: Retained<Table>,
    empty: Retained<NSTextField>,
    clear: Retained<NSButton>,
    /// What the table shows.
    rows: RefCell<Vec<Download>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
}

define_class!(
    /// A table where Return does the same as a double click.
    // SAFETY: NSTableView has no subclassing requirements, and `Table` does not implement `Drop`.
    #[unsafe(super(NSTableView))]
    #[thread_kind = MainThreadOnly]
    struct Table;

    impl Table {
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let key = event.charactersIgnoringModifiers().unwrap_or_default().to_string();
            // Return, and the one of the numbers.
            if ["\r", "\u{3}"].contains(&key.as_str()) {
                // SAFETY: the target of the table implements the action.
                unsafe { self.sendAction_to(self.doubleAction(), self.target().as_deref()) };
            } else {
                // SAFETY: the signature of the same method of NSTableView.
                let _: () = unsafe { msg_send![super(self), keyDown: event] };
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
            let one = self.ivars().rows.borrow().get(row as usize).cloned();
            one.map(|one| self.row(&one))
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
            self.run(Command::ShowDownloads);
        }

        #[unsafe(method(clear:))]
        fn clear(&self, _sender: &AnyObject) {
            self.run(Command::ClearDownloads);
        }

        #[unsafe(method(cancel:))]
        fn cancel(&self, button: &NSButton) {
            self.run(Command::CancelDownload(button.tag() as usize));
        }

        #[unsafe(method(resume:))]
        fn resume(&self, button: &NSButton) {
            self.run(Command::ResumeDownload(button.tag() as usize));
        }

        #[unsafe(method(reveal:))]
        fn reveal(&self, button: &NSButton) {
            self.run(Command::RevealDownload(button.tag() as usize));
        }

        #[unsafe(method(open:))]
        fn open(&self, table: &NSTableView) {
            // One is selected with the first click of two, and with the keys.
            let id = self.id_at(table.selectedRow());
            if let Some(id) = id {
                self.run(Command::OpenDownload(id));
            }
        }
    }
);

impl DownloadList {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let button = NSToolbarItem::initWithItemIdentifier(
            NSToolbarItem::alloc(mtm),
            ns_string!("downloads"),
        );
        // SAFETY: the signature of NSView's initializer.
        let table: Retained<Table> = unsafe { msg_send![Table::alloc(mtm), init] };
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: OnceCell::new(),
            button,
            popover: NSPopover::new(mtm),
            table,
            empty: NSTextField::labelWithString(ns_string!("No hay descargas"), mtm),
            clear: NSButton::new(mtm),
            rows: RefCell::default(),
            timer: RefCell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.fill();
        this
    }

    fn fill(&self) {
        let iv = self.ivars();
        let mtm = self.mtm();
        let label = ns_string!("Descargas");
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            ns_string!("arrow.down.circle"),
            Some(label),
        );
        iv.button.setImage(image.as_deref());
        iv.button.setLabel(label);
        iv.button.setToolTip(Some(label));
        iv.button.setBordered(true);
        iv.button.setAutovalidates(false);

        let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), label);
        column.setWidth(WIDTH);
        iv.table.addTableColumn(&column);
        iv.table.setHeaderView(None);
        iv.table.setStyle(NSTableViewStyle::Inset);
        iv.table.setRowHeight(ROW);
        iv.table.setIntercellSpacing(NSSize::ZERO);
        iv.table.setBackgroundColor(&NSColor::clearColor());
        iv.table.setAccessibilityLabel(Some(label));
        // SAFETY: `DownloadList` implements the actions, and lives as long as the app.
        unsafe {
            iv.table.setDataSource(Some(ProtocolObject::from_ref(self)));
            iv.table.setDelegate(Some(ProtocolObject::from_ref(self)));
            iv.table.setTarget(Some(self));
            iv.table.setDoubleAction(Some(sel!(open:)));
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

        iv.empty.setTextColor(Some(&NSColor::secondaryLabelColor()));
        iv.empty.sizeToFit();
        center(&iv.empty, (ROW + EDGES + FOOTER) / 2.0);
        iv.clear.setTitle(ns_string!("Quitar de la lista"));
        iv.clear.setBezelStyle(NSBezelStyle::Push);
        iv.clear
            .setToolTip(Some(ns_string!("Los archivos se quedan donde están")));
        self.connect(&iv.clear, sel!(clear:));
        iv.clear.sizeToFit();
        center(&iv.clear, FOOTER / 2.0);
        let parts: [&NSView; 3] = [&scroll, &iv.empty, &iv.clear];
        for part in parts {
            content.addSubview(part);
        }

        let controller = NSViewController::new(mtm);
        controller.setView(&content);
        iv.popover.setContentViewController(Some(&controller));
        iv.popover.setBehavior(NSPopoverBehavior::Transient);
        iv.popover.setDelegate(Some(ProtocolObject::from_ref(self)));
    }

    /// Nobody opens the list before this. In an automated run other apps do not close it.
    pub fn connect_browser(&self, browser: &Browser, automated: bool) {
        let _ = self.ivars().browser.set(browser.retain());
        if automated {
            let stays = NSPopoverBehavior::ApplicationDefined;
            self.ivars().popover.setBehavior(stays);
        }
    }

    fn browser(&self) -> &Browser {
        self.ivars().browser.get().expect("the browser is open")
    }

    /// Only with something to show.
    pub fn button(&self) -> Option<Retained<NSToolbarItem>> {
        let iv = self.ivars();
        (!iv.rows.borrow().is_empty()).then(|| iv.button.clone())
    }

    /// Opens the list, or closes it. Without a button it opens from the last one of the toolbar.
    pub fn toggle(&self) {
        let iv = self.ivars();
        if iv.popover.isShown() {
            // SAFETY: the popover takes any sender.
            return unsafe { iv.popover.performClose(None) };
        }
        let last = self.browser().last_button();
        self.resize();
        if iv.popover.behavior() == NSPopoverBehavior::ApplicationDefined {
            // An automated run starts behind the other windows.
            self.browser().window().orderFrontRegardless();
        }
        iv.popover
            .showRelativeToToolbarItem(&self.button().unwrap_or(last));
        self.refresh();
        if let Some(window) = iv.table.window() {
            window.makeFirstResponder(Some(&iv.table));
        }
    }

    /// Shows the downloads as they are now.
    pub fn refresh(&self) {
        let iv = self.ivars();
        let rows = self.browser().downloads().all();
        let running = rows.iter().filter(|one| one.is_running()).count();
        let badge = (running > 0).then(|| NSItemBadge::badgeWithCount(running as NSInteger));
        iv.button.setBadge(badge.as_deref());
        let selected = self.id_at(iv.table.selectedRow());
        let is_empty = rows.is_empty();
        let was_empty = iv.rows.replace(rows).is_empty();
        if is_empty && !was_empty && iv.popover.isShown() {
            // Its button goes away.
            iv.popover.close();
        }
        self.browser().place_buttons();

        let is_open = iv.popover.isShown();
        if is_open {
            iv.table.reloadData();
            let place = iv
                .rows
                .borrow()
                .iter()
                .position(|one| Some(one.id) == selected);
            if let Some(place) = place {
                let place = NSIndexSet::indexSetWithIndex(place);
                iv.table
                    .selectRowIndexes_byExtendingSelection(&place, false);
            }
            self.resize();
        }
        self.keep_time(is_open && running > 0);
    }

    fn resize(&self) {
        let iv = self.ivars();
        let rows = iv.rows.borrow();
        let is_running = |one: &Download| matches!(one.state, State::Running(..) | State::Changing);
        iv.empty.setHidden(!rows.is_empty());
        iv.clear.setHidden(rows.is_empty());
        iv.clear.setEnabled(!rows.iter().all(is_running));
        let height = ROW * rows.len().clamp(1, MOST_ROWS) as f64 + EDGES + FOOTER;
        iv.popover.setContentSize(NSSize::new(WIDTH, height));
    }

    /// Without a timer when there is nothing to follow.
    fn keep_time(&self, needed: bool) {
        let iv = self.ivars();
        if !needed {
            if let Some(timer) = iv.timer.take() {
                timer.invalidate();
            }
            return;
        }
        if iv.timer.borrow().is_some() {
            return;
        }
        let this = self.retain();
        let tick = RcBlock::new(move |_| this.refresh_lines());
        // SAFETY: the main thread schedules the timer and runs it.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(REFRESH_EVERY, true, &tick)
        };
        timer.setTolerance(REFRESH_EVERY / 5.0);
        iv.timer.replace(Some(timer));
    }

    fn refresh_lines(&self) {
        let rows = self.ivars().rows.borrow().clone();
        for (row, one) in rows.iter().enumerate().filter(|(_, one)| one.is_running()) {
            let table = &self.ivars().table;
            let view = table.viewAtColumn_row_makeIfNecessary(0, row as NSInteger, false);
            let line = view.and_then(|view| view.viewWithTag(LINE));
            if let Some(line) = line.and_then(|line| line.downcast::<NSTextField>().ok()) {
                line.setStringValue(&NSString::from_str(&describe(one)));
            }
        }
    }

    fn id_at(&self, row: NSInteger) -> Option<usize> {
        let rows = self.ivars().rows.borrow();
        Some(rows.get(usize::try_from(row).ok()?)?.id)
    }

    fn row(&self, one: &Download) -> Retained<NSView> {
        let mtm = self.mtm();
        let icon = NSImageView::new(mtm);
        icon.setImage(Some(&icon_of(&one.name)));
        for side in [icon.widthAnchor(), icon.heightAnchor()] {
            side.constraintEqualToConstant(ICON_SIZE).setActive(true);
        }

        let name = NSTextField::labelWithString(&NSString::from_str(&one.name), mtm);
        // The end says what kind of file it is.
        name.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        name.setToolTip(Some(&NSString::from_str(&one.name)));
        let line = NSTextField::labelWithString(&NSString::from_str(&describe(one)), mtm);
        line.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        line.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(
            NSFont::smallSystemFontSize(),
            // SAFETY: AppKit defines the constant.
            unsafe { NSFontWeightRegular },
        )));
        line.setTextColor(Some(&NSColor::secondaryLabelColor()));
        line.setTag(LINE);
        let text = NSStackView::new(mtm);
        text.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        text.setAlignment(NSLayoutAttribute::Leading);
        text.setSpacing(2.0);
        for label in [&name, &line] {
            // The buttons keep their size, and the text is what gives way.
            label.setContentCompressionResistancePriority_forOrientation(
                NSLayoutPriorityDefaultLow,
                NSLayoutConstraintOrientation::Horizontal,
            );
            text.addArrangedSubview(label);
        }

        let row = NSStackView::new(mtm);
        row.setSpacing(8.0);
        row.addView_inGravity(&icon, NSStackViewGravity::Leading);
        row.addView_inGravity(&text, NSStackViewGravity::Leading);
        let button = match &one.state {
            State::Running(..) => Some(("xmark.circle", "Cancelar", sel!(cancel:))),
            State::Done => Some(("magnifyingglass", "Mostrar en el Finder", sel!(reveal:))),
            State::Stopped(_, Some(_)) => Some(("arrow.clockwise", "Continuar", sel!(resume:))),
            State::Stopped(_, None) if one.can_go_on() => {
                Some(("arrow.clockwise", "Volver a intentar", sel!(resume:)))
            }
            _ => None,
        };
        if let Some((symbol, label, action)) = button {
            let button = self.symbol_button(symbol, label, action, one);
            row.addView_inGravity(&button, NSStackViewGravity::Trailing);
        }

        // The table gives it its size, and its colors when it is selected.
        let cell = NSTableCellView::new(mtm);
        row.setTranslatesAutoresizingMaskIntoConstraints(false);
        cell.addSubview(&row);
        // SAFETY: the name is in the cell, which is what keeps it.
        unsafe { cell.setTextField(Some(&name)) };
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            row.leadingAnchor()
                .constraintEqualToAnchor(&cell.leadingAnchor()),
            row.trailingAnchor()
                .constraintEqualToAnchor(&cell.trailingAnchor()),
            row.centerYAnchor()
                .constraintEqualToAnchor(&cell.centerYAnchor()),
        ]));
        Retained::into_super(cell)
    }

    fn symbol_button(
        &self,
        symbol: &str,
        label: &str,
        action: Sel,
        one: &Download,
    ) -> Retained<NSButton> {
        let spoken = NSString::from_str(&format!("{label}: {}", one.name));
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(symbol),
            Some(&spoken),
        );
        let button = NSButton::new(self.mtm());
        button.setTitle(ns_string!(""));
        button.setImage(image.as_deref());
        button.setBezelStyle(NSBezelStyle::AccessoryBarAction);
        button.setToolTip(Some(&NSString::from_str(label)));
        button.setAccessibilityLabel(Some(&spoken));
        button.setTag(one.id as NSInteger);
        self.connect(&button, action);
        button
    }

    fn connect(&self, control: &NSControl, action: Sel) {
        // SAFETY: `DownloadList` implements every action.
        unsafe {
            control.setTarget(Some(self));
            control.setAction(Some(action));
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

/// The one that the Finder has for files with that extension.
#[expect(
    deprecated,
    reason = "the new way needs another framework to say the same"
)]
fn icon_of(name: &str) -> Retained<NSImage> {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    NSWorkspace::sharedWorkspace().iconForFileType(&NSString::from_str(extension))
}

/// The line under the name.
pub fn describe(one: &Download) -> String {
    match &one.state {
        State::Stopped(Reason::Cancelled, _) => "Cancelada".into(),
        State::Stopped(Reason::Failed(reason), _) => reason.clone(),
        State::Done => match one.site() {
            Some(site) => format!("{} · {site}", size(one.received())),
            None => size(one.received()),
        },
        _ if one.path.is_none() => "Conectando…".into(),
        _ => {
            let received = size(one.received());
            match (one.total(), one.time_left()) {
                (Some(total), Some(time)) => {
                    format!("{received} de {} · {}", size(total), left(time))
                }
                (Some(total), None) => format!("{received} de {}", size(total)),
                (None, _) => received,
            }
        }
    }
}

/// As the Finder says it.
fn size(bytes: u64) -> String {
    let mut amount = bytes as f64 / 1000.0;
    let mut units = ["KB", "MB", "GB"].into_iter().peekable();
    let mut unit = units.next().unwrap_or_default();
    // From here on it would be written as 1000.
    while amount >= 999.5 && units.peek().is_some() {
        amount /= 1000.0;
        unit = units.next().unwrap_or_default();
    }
    if bytes < 1000 {
        format!("{bytes} bytes")
    } else if unit == "KB" || amount >= 99.95 {
        format!("{amount:.0} {unit}")
    } else {
        let amount = format!("{amount:.1}").replace('.', ",");
        format!("{} {unit}", amount.trim_end_matches(",0"))
    }
}

fn left(time: Duration) -> String {
    let seconds = time.as_secs_f64().ceil() as u64;
    let (n, unit) = match seconds {
        0..60 => (seconds.max(1), "s"),
        60..3600 => (seconds.div_ceil(60), "min"),
        _ => (seconds.div_ceil(3600), "h"),
    };
    let verb = if n == 1 { "queda" } else { "quedan" };
    format!("{verb} {n} {unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_short() {
        for (bytes, text) in [
            (0, "0 bytes"),
            (999, "999 bytes"),
            (1_000, "1 KB"),
            (999_600, "1 MB"),
            (12_340_000, "12,3 MB"),
            (99_960_000, "100 MB"),
            (5_000_000_000_000, "5000 GB"),
        ] {
            assert_eq!(size(bytes), text);
        }
    }

    #[test]
    fn the_time_left_is_rounded_up() {
        for (seconds, text) in [
            (0.0, "queda 1 s"),
            (9.2, "quedan 10 s"),
            (61.0, "quedan 2 min"),
            (3600.0, "queda 1 h"),
        ] {
            assert_eq!(left(Duration::from_secs_f64(seconds)), text);
        }
    }
}
