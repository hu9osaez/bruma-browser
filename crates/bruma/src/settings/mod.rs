//! The window with the settings, in sections. It only shows them: what its controls do are commands of the browser.

mod start;

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;
use std::time::Duration;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::address::without_password;
use bruma_core::search::Engine;
use bruma_core::settings::Side;
use bruma_core::sites::Rule;
use bruma_core::sites::quirks::{Date, QUIRKS, Quirk};
use bruma_core::tabs::memory::CHOICES;

use self::start::Controls;
use crate::browser::Browser;
use crate::browser::command::Command;
use crate::extensions::manager::List;
use crate::page::tab::text;
use crate::sites::panel::{small_text, state};
use crate::sites::rules::{is_on, title};
use crate::ui::button::{HandButton, HandPopUp};

const SIZE: NSSize = NSSize::new(640.0, 560.0);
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
    /// With what Bruma opens and how it searches.
    start: OnceCell<Controls>,
    /// In the order of `PLACES`.
    places: RefCell<Vec<Retained<HandButton>>>,
    /// How long an unused tab waits to sleep. Its items have the seconds as their tags, and the last one has none.
    sleep: OnceCell<Retained<HandPopUp>>,
    rows: RefCell<Vec<Row>>,
    /// The sites that keep something on this Mac.
    data: Retained<HandPopUp>,
    /// What deletes it, from the one chosen there and from all.
    clear: OnceCell<[Retained<HandButton>; 2]>,
}

/// A site in the list.
#[derive(Clone)]
struct Row {
    site: String,
    /// One for each one of `Rule::SWITCHES`.
    boxes: Vec<Retained<HandButton>>,
    zoom: Retained<NSTextField>,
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

        #[unsafe(method(startWith:))]
        fn start_with(&self, choices: &NSPopUpButton) {
            if let Some(start) = Self::start_at(choices.indexOfSelectedItem()) {
                self.run(Command::StartWith(start));
            }
        }

        #[unsafe(method(setHome:))]
        fn set_home(&self, field: &NSTextField) {
            let typed = field.stringValue().to_string();
            let now = self.ivars().browser.settings().now().home.address.clone();
            if typed != now.unwrap_or_default() {
                self.run(Command::SetHome(typed));
            }
        }

        #[unsafe(method(useOpenPage:))]
        fn use_open_page(&self, _button: &NSButton) {
            // What was being written there would win when the field loses the keyboard.
            self.window().makeFirstResponder(None);
            let browser = &self.ivars().browser;
            let url = browser.url_of(&browser.page());
            self.run(Command::SetHome(without_password(&text(url.as_deref()).to_string())));
        }

        #[unsafe(method(toggleHomeButton:))]
        fn toggle_home_button(&self, _button: &NSButton) {
            self.run(Command::ToggleHomeButton);
        }

        #[unsafe(method(searchWith:))]
        fn search_with(&self, choices: &NSPopUpButton) {
            if let Some(engine) = Engine::ALL.get(choices.indexOfSelectedItem() as usize) {
                self.run(Command::SearchWith(*engine));
            }
        }

        #[unsafe(method(toggleSuggestions:))]
        fn toggle_suggestions(&self, _button: &NSButton) {
            self.run(Command::ToggleSuggestions);
        }

        #[unsafe(method(clearOne:))]
        fn clear_one(&self, _button: &NSButton) {
            if let Some(site) = self.ivars().data.titleOfSelectedItem() {
                self.run(Command::AskToClearData(Some(site.to_string())));
            }
        }

        #[unsafe(method(clearAll:))]
        fn clear_all(&self, _button: &NSButton) {
            self.run(Command::AskToClearData(None));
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
            start: OnceCell::new(),
            places: RefCell::default(),
            sleep: OnceCell::new(),
            rows: RefCell::default(),
            data: HandPopUp::empty(mtm),
            clear: OnceCell::new(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.fill_window();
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

    fn sleep(&self) -> &HandPopUp {
        self.ivars().sleep.get_or_init(|| {
            let choices = CHOICES.into_iter().chain([NEVER]);
            let names: Vec<_> = choices.clone().map(wait_name).collect();
            let names = names.iter().map(String::as_str);
            let sleep = HandPopUp::new(names, self, sel!(sleepAfter:), self.mtm());
            for (item, seconds) in sleep.itemArray().iter().zip(choices) {
                item.setTag(seconds as NSInteger);
            }
            sleep.setAccessibilityLabel(Some(ns_string!("Dormir una pestaña sin uso")));
            sleep
        })
    }

    pub fn window(&self) -> &NSWindow {
        &self.ivars().window
    }

    pub fn show(&self) {
        let was_closed = !self.window().isVisible();
        if was_closed {
            self.ivars().rows.take();
            self.rebuild();
        }
        self.window().makeKeyAndOrderFront(None);
        if was_closed {
            self.find_data();
        }
    }

    /// Shows the rules as they are now. A closed window does it when it opens.
    pub fn refresh(&self) {
        if !self.window().isVisible() {
            return;
        }
        // A box that takes away the last rule of its site leaves the site there, or nobody could change their mind.
        let names = self.names();
        let rows = self.ivars().rows.borrow().clone();
        if names
            .iter()
            .all(|name| rows.iter().any(|row| row.site == *name))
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
            .retain(|row| row.site != site);
        if self.window().isVisible() {
            self.rebuild();
        }
    }

    /// The sites with something of their own.
    fn names(&self) -> BTreeSet<String> {
        let settings = self.ivars().browser.settings().now();
        let mut names = settings.sites.names();
        names.extend(settings.zooms.pairs().keys().cloned());
        names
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
        self.sleep().selectItemWithTag(seconds as NSInteger);
        if let Some(start) = self.ivars().start.get() {
            start.show(&self.ivars().browser.settings().now());
        }
        let rows = self.ivars().rows.borrow().clone();
        for Row { site, boxes, zoom } in &rows {
            for (one, rule) in boxes.iter().zip(Rule::SWITCHES) {
                let on = is_on(&self.ivars().browser.settings().now().sites, site, rule);
                one.setState(state(on));
            }
            let size = self.ivars().browser.settings().now().zooms.of(site);
            zoom.setHidden(size == 1.0);
            let size = format!("Tamaño: {:.0} %", size * 100.0);
            zoom.setStringValue(&NSString::from_str(&size));
        }
    }

    fn rebuild(&self) {
        let iv = self.ivars();
        for old in iv.list.arrangedSubviews() {
            old.removeFromSuperview();
        }
        self.add_start(iv.start.get_or_init(|| Controls::new(self)));
        self.add_places();
        let mut names = self.names();
        names.extend(iv.rows.take().into_iter().map(|row| row.site));
        self.add_heading(
            "Sitios",
            if names.is_empty() {
                NO_SITES
            } else {
                "Lo que decidiste para cada sitio y sus subdominios."
            },
        );
        let rows = names.into_iter().map(|site| self.add_site(site));
        let rows = rows.collect();
        iv.rows.replace(rows);
        self.show_choices();
        self.end_section();
        self.add_data();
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
            let button = HandButton::radio(title, self, sel!(placeTabs:), self.mtm());
            button.setTag(index as NSInteger);
            button
        });
        let buttons: Vec<_> = buttons.collect();
        self.add(&column(&[&buttons[0], &buttons[1]], self));
        self.ivars().places.replace(buttons);
        self.end_section();
        self.add_heading("Memoria", SLEEP_DETAIL);
        self.add_named("Dormir una pestaña sin uso", &[self.sleep()]);
        self.end_section();
    }

    /// Controls with their name before them.
    fn add_named(&self, name: &str, controls: &[&NSView]) {
        let name = NSTextField::labelWithString(&NSString::from_str(name), self.mtm());
        let row = NSStackView::new(self.mtm());
        row.setAlignment(NSLayoutAttribute::FirstBaseline);
        row.addView_inGravity(&name, NSStackViewGravity::Leading);
        for control in controls {
            row.addView_inGravity(control, NSStackViewGravity::Leading);
        }
        self.add(&row);
    }

    fn add_data(&self) {
        let iv = self.ivars();
        self.add_heading(
            "Datos de los sitios",
            "Las cookies, lo que cada sitio guarda en este Mac y las copias de sus archivos.",
        );
        let clear = iv.clear.get_or_init(|| {
            let button = |title: &str, action| HandButton::new(title, self, action, self.mtm());
            let label = ns_string!("Sitio con datos en este Mac");
            iv.data.setAccessibilityLabel(Some(label));
            iv.data
                .widthAnchor()
                .constraintEqualToConstant(230.0)
                .setActive(true);
            [
                button("Borrar sus datos…", sel!(clearOne:)),
                button("Borrar los de todos…", sel!(clearAll:)),
            ]
        });
        let row = NSStackView::new(self.mtm());
        row.addView_inGravity(&iv.data, NSStackViewGravity::Leading);
        row.addView_inGravity(&clear[0], NSStackViewGravity::Leading);
        row.addView_inGravity(&clear[1], NSStackViewGravity::Trailing);
        self.add(&row);
    }

    /// Asks WebKit, which answers later. A closed window does it when it opens.
    pub fn find_data(&self) {
        if self.window().isVisible() {
            let this = self.retain();
            let browser = &self.ivars().browser;
            browser.find_data_sites(move |sites| this.show_data(&sites));
        }
    }

    /// The sites that a person can choose there.
    pub fn data_sites(&self) -> Vec<String> {
        let titles = self.ivars().data.itemTitles();
        titles.iter().map(|title| title.to_string()).collect()
    }

    fn show_data(&self, sites: &[String]) {
        let data = &self.ivars().data;
        let chosen = data.titleOfSelectedItem();
        data.removeAllItems();
        for site in sites {
            data.addItemWithTitle(&NSString::from_str(site));
        }
        if let Some(chosen) = chosen
            && data.indexOfItemWithTitle(&chosen) >= 0
        {
            data.selectItemWithTitle(&chosen);
        }
        let has_any = !sites.is_empty();
        if !has_any {
            data.addItemWithTitle(ns_string!("Ningún sitio tiene datos"));
        }
        data.setEnabled(has_any);
        for button in self.ivars().clear.get().into_iter().flatten() {
            button.setEnabled(has_any);
        }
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

    fn add_site(&self, site: String) -> Row {
        let mtm = self.mtm();
        let id = NSString::from_str(&site);
        let name = NSTextField::labelWithString(&id, mtm);
        name.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        name.setFont(Some(
            &NSFont::boldSystemFontOfSize(NSFont::systemFontSize()),
        ));
        name.setContentCompressionResistancePriority_forOrientation(
            NSLayoutPriorityDefaultLow,
            NSLayoutConstraintOrientation::Horizontal,
        );
        let zoom = small_text(120.0, mtm);
        let first = NSStackView::new(mtm);
        first.setAlignment(NSLayoutAttribute::FirstBaseline);
        first.addArrangedSubview(&name);
        first.addArrangedSubview(&zoom);
        let line = NSStackView::new(mtm);
        line.setSpacing(14.0);
        let boxes = Rule::SWITCHES.iter().enumerate().map(|(index, rule)| {
            let one = HandButton::checkbox(title(*rule), self, sel!(toggle:), mtm);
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

        let remove = HandButton::new("Quitar", self, sel!(forget:), mtm);
        remove.setIdentifier(Some(&id));
        let label = format!("Quitar {site}");
        remove.setAccessibilityLabel(Some(&NSString::from_str(&label)));
        let row = NSStackView::new(mtm);
        row.addView_inGravity(&column(&[&first, &line], self), NSStackViewGravity::Leading);
        row.addView_inGravity(&remove, NSStackViewGravity::Trailing);
        self.add(&row);
        Row { site, boxes, zoom }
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
