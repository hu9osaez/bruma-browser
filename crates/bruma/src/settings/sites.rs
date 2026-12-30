//! The list of sites. It only makes the rows in sight: AppKit takes seconds and hundreds of MB to lay out hundreds of them.

use std::cell::{OnceCell, RefCell};
use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::language;
use bruma_core::sites::Rule;

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::sites::panel::state;
use crate::sites::rules::{is_on, title};
use crate::ui::button::HandButton;
use crate::ui::layout::{self, activate, column, label};
use crate::ui::theme;

const NAME: &str = "site";
/// In each row, for the keyboard: one box for each rule, and what takes the site away.
const CONTROLS: usize = Rule::SWITCHES.len() + 1;

pub struct Ivars {
    browser: Retained<Browser>,
    /// In the order of the rows, which is the one of the alphabet.
    sites: RefCell<Vec<String>>,
    height: OnceCell<Retained<NSLayoutConstraint>>,
    /// The rows from before a change, for the ones that the table asks for after it. It would make all of them again.
    old_rows: RefCell<Vec<Retained<SiteRow>>>,
}

define_class!(
    // SAFETY: NSTableView has no subclassing requirements, and `SiteList` does not implement `Drop`.
    #[unsafe(super(NSTableView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct SiteList;

    unsafe impl NSObjectProtocol for SiteList {}

    unsafe impl NSControlTextEditingDelegate for SiteList {}

    unsafe impl NSTableViewDataSource for SiteList {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            self.ivars().sites.borrow().len() as NSInteger
        }
    }

    unsafe impl NSTableViewDelegate for SiteList {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view(&self, _table: &NSTableView, _column: Option<&NSTableColumn>, row: NSInteger) -> Option<Retained<NSView>> {
            let old = self.ivars().old_rows.borrow_mut().pop();
            let used = || {
                // SAFETY: only `new_row` makes views for the table.
                let view = unsafe { self.makeViewWithIdentifier_owner(&NSString::from_str(NAME), None) };
                view?.downcast().ok()
            };
            let view = old.or_else(used).unwrap_or_else(|| self.new_row());
            self.fill(&view, row as usize);
            Some(Retained::into_super(Retained::into_super(view)))
        }

        /// Nobody chooses a row.
        #[unsafe(method(tableView:shouldSelectRow:))]
        fn may_select(&self, _table: &NSTableView, _row: NSInteger) -> bool {
            false
        }
    }

    impl SiteList {
        #[unsafe(method(toggle:))]
        fn toggle(&self, button: &NSButton) {
            if let Some(site) = button.identifier() {
                let rule = Rule::SWITCHES[button.tag() as usize];
                self.run(Command::ToggleRuleOf(site.to_string(), rule));
            }
        }

        #[unsafe(method(forget:))]
        fn forget(&self, button: &NSButton) {
            if let Some(site) = button.identifier() {
                self.run(Command::ForgetSite(site.to_string()));
            }
        }

        /// The one of the table looks for a row to choose or to move.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {}

        /// As its controls, which are not there while nobody sees them.
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_keyboard(&self) -> bool {
            let app = NSApplication::sharedApplication(self.mtm());
            app.isFullKeyboardAccessEnabled() && !self.ivars().sites.borrow().is_empty()
        }

        /// Gives the keyboard to the first control, or to the last one for who comes from below.
        #[unsafe(method(becomeFirstResponder))]
        fn gets_keyboard(&self) -> bool {
            let direction = self.window().map(|window| window.keyViewSelectionDirection());
            let count = self.ivars().sites.borrow().len();
            let last = (count * CONTROLS).saturating_sub(1);
            self.focus(if direction == Some(NSSelectionDirection::SelectingPrevious) { last } else { 0 })
        }

        /// Tab gets here from the controls, and the next one may be in a row that is not there yet. The other keys go on
        /// without the table, which would choose another row with an arrow or a letter and take the keyboard there.
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let keys = event.charactersIgnoringModifiers().unwrap_or_default();
            let done = match keys.to_string().as_str() {
                "\t" => self.step(true),
                "\u{19}" => self.step(false),
                _ => false,
            };
            // SAFETY: the next one is the view around the list.
            if !done && let Some(next) = unsafe { self.nextResponder() } {
                next.keyDown(event);
            }
        }
    }
);

impl SiteList {
    pub fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            sites: RefCell::default(),
            height: OnceCell::new(),
            old_rows: RefCell::default(),
        });
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        let column =
            NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &NSString::from_str(NAME));
        this.addTableColumn(&column);
        this.setHeaderView(None);
        this.setStyle(NSTableViewStyle::Plain);
        this.setColumnAutoresizingStyle(
            NSTableViewColumnAutoresizingStyle::LastColumnOnlyAutoresizingStyle,
        );
        this.setIntercellSpacing(NSSize::ZERO);
        this.setBackgroundColor(&NSColor::clearColor());
        this.setFocusRingType(NSFocusRingType::None);
        this.setAccessibilityLabel(Some(&say!("settings.sites")));
        this.setTranslatesAutoresizingMaskIntoConstraints(false);
        // SAFETY: the table does not keep them, and it is both.
        unsafe {
            this.setDataSource(Some(ProtocolObject::from_ref(&*this)));
            this.setDelegate(Some(ProtocolObject::from_ref(&*this)));
        }
        this
    }

    /// In the order of the rows.
    pub fn names(&self) -> Vec<String> {
        self.ivars().sites.borrow().clone()
    }

    /// All the rows get their sites again: taking out only the one that goes away can leave a hole in the list after the
    /// keyboard has gone far away.
    pub fn set(&self, sites: Vec<String>) {
        // A row that is used again would have the keyboard for another site.
        if let Some(window) = self.window()
            && self.focused(&window).is_some()
        {
            window.makeFirstResponder(None);
        }
        if !sites.is_empty() {
            let height = self.ivars().height.get_or_init(|| {
                self.setRowHeight(self.new_row().fittingSize().height);
                let height = self.heightAnchor().constraintEqualToConstant(0.0);
                height.setActive(true);
                height
            });
            // Without the line of the last one.
            height.setConstant(sites.len() as f64 * self.rowHeight() - 1.0);
        }
        let old_rows = if sites.is_empty() {
            Vec::new()
        } else {
            self.rows()
        };
        self.ivars().old_rows.replace(old_rows);
        self.ivars().sites.replace(sites);
        self.reloadData();
    }

    pub fn show_rules(&self) {
        for view in self.rows() {
            self.fill(&view, self.rowForView(&view) as usize);
        }
    }

    /// Every one that there is, because AppKit has some ready before they are in sight.
    fn rows(&self) -> Vec<Retained<SiteRow>> {
        let rows = 0..self.ivars().sites.borrow().len();
        rows.filter_map(|row| self.row(row, false)).collect()
    }

    /// Of each row that there is, from the first one: its name, where it is and what its boxes and its size say.
    pub fn shown(&self) -> Vec<(String, NSRect, Vec<bool>, Option<String>)> {
        // Not from the table, which may believe that a row is somewhere else.
        let rows = self.subviews().into_iter().filter(|row| !row.isHidden());
        let rows = rows.flat_map(|row| row.subviews());
        let rows = rows.filter_map(|row| row.downcast::<SiteRow>().ok());
        let mut rows: Vec<_> = rows
            .map(|row| {
                let Parts {
                    name, zoom, boxes, ..
                } = row.ivars();
                let boxes = boxes.iter().map(|one| one.state() == NSControlStateValueOn);
                let zoom = (!zoom.isHidden()).then(|| zoom.stringValue().to_string());
                (
                    name.stringValue().to_string(),
                    row.convertRect_toView(row.bounds(), Some(self)),
                    boxes.collect(),
                    zoom,
                )
            })
            .collect();
        rows.sort_by(|(_, one, ..), (_, other, ..)| one.origin.y.total_cmp(&other.origin.y));
        rows
    }

    /// Gives the keyboard to the first box of `site`.
    pub fn show(&self, site: &str) -> bool {
        let row = self.names().iter().position(|one| one == site);
        row.is_some_and(|row| self.focus(row * CONTROLS))
    }

    fn row(&self, row: usize, make: bool) -> Option<Retained<SiteRow>> {
        let view = self.viewAtColumn_row_makeIfNecessary(0, row as NSInteger, make)?;
        view.downcast().ok()
    }

    /// Which control has the keyboard, from the first one of the first row.
    fn focused(&self, window: &NSWindow) -> Option<usize> {
        let view = window.firstResponder()?.downcast::<NSView>().ok()?;
        let row: usize = self.rowForView(&view).try_into().ok()?;
        let own = self.row(row, false)?;
        let mut controls = own.controls().into_iter();
        let index = controls.position(|one| ptr::addr_eq(one, &*view))?;
        Some(row * CONTROLS + index)
    }

    fn focus(&self, control: usize) -> bool {
        let row = control / CONTROLS;
        self.scrollRowToVisible(row as NSInteger);
        let (Some(window), Some(view)) = (self.window(), self.row(row, true)) else {
            return false;
        };
        window.makeFirstResponder(Some(view.controls()[control % CONTROLS]))
    }

    /// Gives the keyboard to the next control or to the one before, out of the list after the last one.
    fn step(&self, forward: bool) -> bool {
        let Some(window) = self.window() else {
            return false;
        };
        let Some(now) = self.focused(&window) else {
            return false;
        };
        let next = now.checked_add_signed(if forward { 1 } else { -1 });
        let count = self.ivars().sites.borrow().len() * CONTROLS;
        if let Some(next) = next.filter(|next| *next < count) {
            return self.focus(next);
        }
        // SAFETY: the views are in the window.
        let out = unsafe {
            if forward {
                self.nextValidKeyView()
            } else {
                self.previousValidKeyView()
            }
        };
        out.is_some_and(|out| window.makeFirstResponder(Some(&out)))
    }

    /// Without a site, which `fill` gives it.
    fn new_row(&self) -> Retained<SiteRow> {
        let mtm = self.mtm();
        let name = label("", &NSFont::systemFontOfSize(theme::BASE), mtm);
        name.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        let zoom = label("", &NSFont::systemFontOfSize(theme::NOTE), mtm);
        zoom.setTextColor(Some(&theme::second()));
        let first = NSStackView::new(mtm);
        first.setAlignment(NSLayoutAttribute::FirstBaseline);
        first.addArrangedSubview(&name);
        first.addArrangedSubview(&zoom);
        let choices = NSStackView::new(mtm);
        choices.setSpacing(16.0);
        let boxes = Rule::SWITCHES.iter().enumerate().map(|(index, rule)| {
            let one = HandButton::checkbox(&title(*rule), self, sel!(toggle:), mtm);
            one.setControlSize(NSControlSize::Small);
            one.setFont(Some(&NSFont::systemFontOfSize(theme::NOTE)));
            one.setTag(index as NSInteger);
            choices.addArrangedSubview(&one);
            one
        });
        let boxes = boxes.collect();
        let remove = HandButton::new(&t!("common.remove"), self, sel!(forget:), mtm);
        let texts = column(4.0, mtm);
        texts.addArrangedSubview(&first);
        texts.addArrangedSubview(&choices);
        let content = layout::line(&[&texts], &[&remove], mtm);
        let line = theme::tall_line(mtm);
        let new = SiteRow::alloc(mtm).set_ivars(Parts {
            name,
            zoom,
            boxes,
            remove,
            line: line.clone(),
        });
        // SAFETY: the signature of NSView's designated initializer.
        let new: Retained<SiteRow> = unsafe { msg_send![super(new), initWithFrame: NSRect::ZERO] };
        new.setIdentifier(Some(&NSString::from_str(NAME)));
        let parts: [&NSView; 2] = [&content, &line];
        for part in parts {
            part.setTranslatesAutoresizingMaskIntoConstraints(false);
            new.addSubview(part);
            activate(&[
                part.leadingAnchor()
                    .constraintEqualToAnchor(&new.leadingAnchor()),
                part.trailingAnchor()
                    .constraintEqualToAnchor(&new.trailingAnchor()),
            ]);
        }
        activate(&[
            content
                .topAnchor()
                .constraintEqualToAnchor(&new.topAnchor()),
            line.topAnchor()
                .constraintEqualToAnchor(&content.bottomAnchor()),
            line.bottomAnchor()
                .constraintEqualToAnchor(&new.bottomAnchor()),
        ]);
        new
    }

    /// Shows the site of `row` in `view`, with its rules as they are now.
    fn fill(&self, view: &SiteRow, row: usize) {
        let sites = self.ivars().sites.borrow();
        let Some(site) = sites.get(row) else { return };
        let settings = self.ivars().browser.settings().now();
        let Parts {
            name,
            zoom,
            boxes,
            remove,
            line,
        } = view.ivars();
        let id = NSString::from_str(site);
        name.setStringValue(&id);
        for (one, rule) in boxes.iter().zip(Rule::SWITCHES) {
            one.setState(state(is_on(&settings.sites, site, rule)));
            one.setIdentifier(Some(&id));
            let label = t!("settings.rule_on", rule = title(rule), site = site);
            one.setAccessibilityLabel(Some(&NSString::from_str(&label)));
        }
        let size = settings.zooms.of(site);
        zoom.setHidden(size == 1.0);
        let size = t!(
            "settings.size",
            percent = language::percent(format!("{:.0}", size * 100.0))
        );
        zoom.setStringValue(&NSString::from_str(&size));
        remove.setIdentifier(Some(&id));
        let label = t!("settings.forget", site = site);
        remove.setAccessibilityLabel(Some(&NSString::from_str(&label)));
        line.setHidden(row + 1 == sites.len());
    }

    fn run(&self, command: Command) {
        self.ivars().browser.run_from_window(command);
    }
}

pub struct Parts {
    name: Retained<NSTextField>,
    zoom: Retained<NSTextField>,
    /// One for each one of `Rule::SWITCHES`.
    boxes: Vec<Retained<HandButton>>,
    remove: Retained<HandButton>,
    /// Between it and the next one.
    line: Retained<NSBox>,
}

define_class!(
    // SAFETY: NSTableCellView has no subclassing requirements, and `SiteRow` does not implement `Drop`.
    #[unsafe(super(NSTableCellView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Parts]
    struct SiteRow;
);

impl SiteRow {
    /// In the order of the keyboard. There are `CONTROLS`.
    fn controls(&self) -> Vec<&HandButton> {
        let Parts { boxes, remove, .. } = self.ivars();
        boxes.iter().chain([remove]).map(|one| &**one).collect()
    }
}
