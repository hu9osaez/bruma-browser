//! The window with the settings, in sections. It only shows them: what its controls do are commands of the browser.

use std::cell::RefCell;
use std::time::Duration;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use crate::browser::Browser;
use crate::command::Command;
use crate::manager::List;
use crate::memory::CHOICES;
use crate::quirks::{Date, QUIRKS, Quirk};
use crate::settings::Side;
use crate::site_panel::{small_text, state};
use crate::site_rules::{is_on, title};
use crate::sites::Rule;

const SIZE: NSSize = NSSize::new(600.0, 440.0);
const MARGIN: f64 = 20.0;
/// Between two sections.
const SECTION: f64 = 32.0;
/// Where the tabs can be, the column last.
const PLACES: [&str; 2] = ["Arriba, sobre la dirección", "A un costado de la página"];
const SLEEP_DETAIL: &str = "Una pestaña dormida no usa memoria y se vuelve a cargar al mostrarla. La que estás usando no se duerme, ni las que suenan o tienen texto sin enviar.";
/// The tag of the choice that has no time.
const NEVER: u64 = 0;
const NO_SITES: &str = "Ningún sitio tiene ajustes propios. Para agregar uno, ábrelo y presiona el escudo que está junto a la dirección.";

pub struct Ivars {
    browser: Retained<Browser>,
    window: Retained<NSWindow>,
    list: Retained<List>,
    /// In the order of `PLACES`.
    places: RefCell<Vec<Retained<NSButton>>>,
    /// How long an unused tab waits to sleep. Its items have the seconds as their tags, and the last one has none.
    sleep: Retained<NSPopUpButton>,
    /// The sites in the list, with a box for each one of `Rule::SWITCHES`.
    rows: RefCell<Vec<(String, Vec<Retained<NSButton>>)>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `SettingsWindow` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct SettingsWindow;

    impl SettingsWindow {
        #[unsafe(method(placeTabs:))]
        fn place_tabs(&self, button: &NSButton) {
            if (button.tag() == 1) != self.has_column() {
                self.run(Command::ToggleColumn);
            }
        }

        #[unsafe(method(sleepAfter:))]
        fn sleep_after(&self, choices: &NSPopUpButton) {
            let seconds = choices.selectedTag() as u64;
            let idle = (seconds != NEVER).then(|| Duration::from_secs(seconds));
            self.run(Command::SleepAfter(idle));
        }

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
    }
);

impl SettingsWindow {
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
        window.setTitle(ns_string!("Configuración"));
        window.setContentMinSize(NSSize::new(SIZE.width, 260.0));
        window.setRestorable(false);
        window.center();

        // SAFETY: the signature of NSView's initializer.
        let list: Retained<List> = unsafe { msg_send![List::alloc(mtm), init] };
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            window,
            list,
            places: RefCell::default(),
            sleep: NSPopUpButton::new(mtm),
            rows: RefCell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.fill_window();
        this.fill_sleep();
        this
    }

    fn fill_window(&self) {
        let iv = self.ivars();
        iv.list
            .setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        iv.list.setAlignment(NSLayoutAttribute::Leading);
        iv.list.setSpacing(16.0);
        iv.list.setEdgeInsets(NSEdgeInsets {
            top: MARGIN,
            left: MARGIN,
            bottom: MARGIN,
            right: MARGIN,
        });
        iv.list.setTranslatesAutoresizingMaskIntoConstraints(false);
        let scroll = NSScrollView::new(self.mtm());
        scroll.setDrawsBackground(false);
        scroll.setHasVerticalScroller(true);
        scroll.setDocumentView(Some(&iv.list));
        iv.window.setContentView(Some(&scroll));
        let clip = scroll.contentView();
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            iv.list
                .topAnchor()
                .constraintEqualToAnchor(&clip.topAnchor()),
            iv.list
                .leadingAnchor()
                .constraintEqualToAnchor(&clip.leadingAnchor()),
            iv.list
                .trailingAnchor()
                .constraintEqualToAnchor(&clip.trailingAnchor()),
        ]));
    }

    fn fill_sleep(&self) {
        let sleep = &self.ivars().sleep;
        for seconds in CHOICES.into_iter().chain([NEVER]) {
            sleep.addItemWithTitle(&NSString::from_str(&wait_name(seconds)));
            if let Some(item) = sleep.lastItem() {
                item.setTag(seconds as NSInteger);
            }
        }
        sleep.setAccessibilityLabel(Some(ns_string!("Dormir una pestaña sin uso")));
        // SAFETY: `SettingsWindow` implements the action.
        unsafe {
            sleep.setTarget(Some(self));
            sleep.setAction(Some(sel!(sleepAfter:)));
        }
    }

    pub fn window(&self) -> &NSWindow {
        &self.ivars().window
    }

    pub fn show(&self) {
        if !self.window().isVisible() {
            self.ivars().rows.take();
            self.rebuild();
        }
        self.window().makeKeyAndOrderFront(None);
    }

    /// Shows the rules as they are now. A closed window does it when it opens.
    pub fn refresh(&self) {
        if !self.window().isVisible() {
            return;
        }
        // A box that takes away the last rule of its site leaves the site there, or nobody could change their mind.
        let names = self.ivars().browser.settings().now().sites.names();
        let rows = self.ivars().rows.borrow().clone();
        if names
            .iter()
            .all(|name| rows.iter().any(|(site, _)| site == name))
        {
            self.show_choices();
        } else {
            self.rebuild();
        }
    }

    /// After the person took `site` away.
    pub fn drop_site(&self, site: &str) {
        self.ivars()
            .rows
            .borrow_mut()
            .retain(|(own, _)| own != site);
        if self.window().isVisible() {
            self.rebuild();
        }
    }

    fn has_column(&self) -> bool {
        let settings = self.ivars().browser.settings();
        settings.now().side == Side::Left
    }

    fn show_choices(&self) {
        for (index, place) in self.ivars().places.borrow().iter().enumerate() {
            place.setState(state((index == 1) == self.has_column()));
        }
        let idle = self.ivars().browser.settings().now().sleep_after;
        let seconds = idle.map_or(NEVER, |idle| idle.as_secs());
        self.ivars().sleep.selectItemWithTag(seconds as NSInteger);
        let rows = self.ivars().rows.borrow().clone();
        for (site, boxes) in &rows {
            for (one, rule) in boxes.iter().zip(Rule::SWITCHES) {
                let on = is_on(&self.ivars().browser.settings().now().sites, site, rule);
                one.setState(state(on));
            }
        }
    }

    fn rebuild(&self) {
        let iv = self.ivars();
        for old in iv.list.arrangedSubviews() {
            old.removeFromSuperview();
        }
        self.add_places();
        let mut names = iv.browser.settings().now().sites.names();
        names.extend(iv.rows.take().into_iter().map(|(site, _)| site));
        self.add_heading(
            "Sitios",
            if names.is_empty() {
                NO_SITES
            } else {
                "Lo que decidiste para cada sitio y sus subdominios."
            },
        );
        let rows = names.into_iter().map(|site| {
            let boxes = self.add_site(&site);
            (site, boxes)
        });
        let rows = rows.collect();
        iv.rows.replace(rows);
        self.show_choices();
        if !QUIRKS.is_empty() {
            self.end_section();
            self.add_heading(
                "Ajustes que trae Bruma",
                "Sitios que solo funcionan si Bruma se presenta como Chrome. Lo que decidas para ellos va primero.",
            );
            let today = today();
            QUIRKS.iter().for_each(|quirk| self.add_quirk(quirk, today));
        }
    }

    fn add_places(&self) {
        self.add_heading(
            "Pestañas",
            "También puedes cambiarlas desde el menú Visualización.",
        );
        let buttons = PLACES.iter().enumerate().map(|(index, title)| {
            // SAFETY: `SettingsWindow` implements the action.
            let button = unsafe {
                NSButton::radioButtonWithTitle_target_action(
                    &NSString::from_str(title),
                    Some(self),
                    Some(sel!(placeTabs:)),
                    self.mtm(),
                )
            };
            button.setTag(index as NSInteger);
            button
        });
        let buttons: Vec<_> = buttons.collect();
        let views: Vec<&NSView> = buttons.iter().map(|button| &***button as &NSView).collect();
        self.add(&column(&views, self));
        self.ivars().places.replace(buttons);
        self.end_section();
        self.add_heading("Memoria", SLEEP_DETAIL);
        let title =
            NSTextField::labelWithString(ns_string!("Dormir una pestaña sin uso"), self.mtm());
        let row = NSStackView::stackViewWithViews(
            &NSArray::from_slice(&[&*title as &NSView, &*self.ivars().sleep]),
            self.mtm(),
        );
        self.add(&row);
        self.end_section();
    }

    fn end_section(&self) {
        let list = &self.ivars().list;
        if let Some(last) = list.arrangedSubviews().lastObject() {
            list.setCustomSpacing_afterView(SECTION, &last);
        }
    }

    fn add_heading(&self, title: &str, detail: &str) {
        let mtm = self.mtm();
        let name = NSTextField::labelWithString(&NSString::from_str(title), mtm);
        name.setFont(Some(&NSFont::boldSystemFontOfSize(15.0)));
        let text = small_text(SIZE.width - 2.0 * MARGIN, mtm);
        text.setStringValue(&NSString::from_str(detail));
        self.add(&column(&[&name, &text], self));
    }

    fn add_site(&self, site: &str) -> Vec<Retained<NSButton>> {
        let mtm = self.mtm();
        let id = NSString::from_str(site);
        let name = NSTextField::labelWithString(&id, mtm);
        name.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        name.setFont(Some(
            &NSFont::boldSystemFontOfSize(NSFont::systemFontSize()),
        ));
        name.setContentCompressionResistancePriority_forOrientation(
            NSLayoutPriorityDefaultLow,
            NSLayoutConstraintOrientation::Horizontal,
        );
        let line = NSStackView::new(mtm);
        line.setSpacing(14.0);
        let boxes = Rule::SWITCHES.iter().enumerate().map(|(index, rule)| {
            // SAFETY: `SettingsWindow` implements the action.
            let one = unsafe {
                NSButton::checkboxWithTitle_target_action(
                    &NSString::from_str(title(*rule)),
                    Some(self),
                    Some(sel!(toggle:)),
                    mtm,
                )
            };
            one.setControlSize(NSControlSize::Small);
            one.setFont(Some(&NSFont::systemFontOfSize(
                NSFont::smallSystemFontSize(),
            )));
            one.setTag(index as NSInteger);
            one.setIdentifier(Some(&id));
            let label = format!("{} en {site}", title(*rule));
            one.setAccessibilityLabel(Some(&NSString::from_str(&label)));
            line.addArrangedSubview(&one);
            one
        });
        let boxes = boxes.collect();

        // SAFETY: as above.
        let remove = unsafe {
            NSButton::buttonWithTitle_target_action(
                ns_string!("Quitar"),
                Some(self),
                Some(sel!(forget:)),
                mtm,
            )
        };
        remove.setIdentifier(Some(&id));
        let label = format!("Quitar {site}");
        remove.setAccessibilityLabel(Some(&NSString::from_str(&label)));
        let row = NSStackView::new(mtm);
        row.addView_inGravity(&column(&[&name, &line], self), NSStackViewGravity::Leading);
        row.addView_inGravity(&remove, NSStackViewGravity::Trailing);
        self.add(&row);
        boxes
    }

    fn add_quirk(&self, quirk: &Quirk, today: Date) {
        let mtm = self.mtm();
        let name = NSTextField::labelWithString(&NSString::from_str(quirk.site), mtm);
        name.setFont(Some(
            &NSFont::boldSystemFontOfSize(NSFont::systemFontSize()),
        ));
        let text = small_text(SIZE.width - 2.0 * MARGIN, mtm);
        text.setStringValue(&NSString::from_str(&describe(quirk, today)));
        self.add(&column(&[&name, &text], self));
    }

    /// As wide as the window.
    fn add(&self, view: &NSView) {
        let list = &self.ivars().list;
        list.addArrangedSubview(view);
        view.widthAnchor()
            .constraintEqualToAnchor_constant(&list.widthAnchor(), -2.0 * MARGIN)
            .setActive(true);
    }

    fn run(&self, command: Command) {
        self.ivars().browser.run_from_window(command);
    }
}

fn column(views: &[&NSView], window: &SettingsWindow) -> Retained<NSStackView> {
    let column = NSStackView::new(window.mtm());
    column.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    column.setAlignment(NSLayoutAttribute::Leading);
    column.setSpacing(4.0);
    views
        .iter()
        .for_each(|view| column.addArrangedSubview(view));
    column
}

/// "después de 5 minutos"
fn wait_name(seconds: u64) -> String {
    match seconds {
        NEVER => "solo si falta memoria".into(),
        60 => "después de 1 minuto".into(),
        3600 => "después de 1 hora".into(),
        _ => format!("después de {} minutos", seconds / 60),
    }
}

fn describe(quirk: &Quirk, today: Date) -> String {
    let date = quirk.review.text();
    let review = if quirk.review < today {
        format!("Había que revisarlo antes del {date}: puede que ya no haga falta.")
    } else {
        format!("Se revisa antes del {date}.")
    };
    format!("{} {review}", quirk.reason)
}

fn today() -> Date {
    let units = NSCalendarUnit::Year | NSCalendarUnit::Month | NSCalendarUnit::Day;
    let calendar = unsafe { NSCalendar::calendarWithIdentifier(NSCalendarIdentifierGregorian) };
    let calendar = calendar.expect("every system has this calendar");
    let now = calendar.components_fromDate(units, &NSDate::now());
    Date(now.year() as u16, now.month() as u8, now.day() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quirk_says_when_its_date_has_passed() {
        let quirk = Quirk {
            site: "chat.test",
            reason: "Pide otro navegador.",
            review: Date(2027, 6, 25),
        };
        let on_time = "Pide otro navegador. Se revisa antes del 25 de junio de 2027.";
        assert_eq!(describe(&quirk, Date(2027, 6, 25)), on_time);
        assert!(describe(&quirk, Date(2027, 6, 26)).contains("Había que revisarlo"));
    }
}
