//! The window with the settings, in sections. It only shows them: what its controls do are commands of the browser.

mod start;

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;
use std::time::Duration;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::address::without_password;
use bruma_core::language;
use bruma_core::search::Engine;
use bruma_core::settings::Side;
use bruma_core::sites::Rule;
use bruma_core::tabs::memory::CHOICES;

use self::start::Controls;
use crate::browser::Browser;
use crate::browser::command::Command;
use crate::page::tab::text;
use crate::sites::panel::state;
use crate::sites::rules::{is_on, title};
use crate::ui::button::{HandButton, HandPopUp};
use crate::ui::layout::{self, List, activate, card, column, heading, label, note, small};
use crate::ui::theme;
use crate::ui::window;

const SIZE: NSSize = NSSize::new(640.0, 560.0);
const MARGIN: f64 = 24.0;
/// Where the tabs can be, the column last.
const PLACES: [&str; 2] = ["settings.tabs_top", "settings.tabs_side"];
/// The tag of the choice that has no time.
const NEVER: u64 = 0;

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

        #[unsafe(method(speak:))]
        fn speak(&self, choices: &NSPopUpButton) {
            self.run(Command::Speak(Self::language_at(choices.indexOfSelectedItem())));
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
        let window = window::resizable(SIZE, mtm);
        window.setTitle(&say!("settings.title"));
        window.setContentMinSize(NSSize::new(SIZE.width, 260.0));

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
        iv.list.setSpacing(MARGIN);
        iv.list.setEdgeInsets(NSEdgeInsets {
            top: MARGIN,
            left: MARGIN,
            bottom: MARGIN,
            right: MARGIN,
        });
        iv.list.setTranslatesAutoresizingMaskIntoConstraints(false);
        let scroll = NSScrollView::new(self.mtm());
        scroll.setBackgroundColor(&theme::paper());
        scroll.setHasVerticalScroller(true);
        scroll.setDocumentView(Some(&iv.list));
        iv.window.setContentView(Some(&scroll));
        let clip = scroll.contentView();
        activate(&[
            iv.list
                .topAnchor()
                .constraintEqualToAnchor(&clip.topAnchor()),
            iv.list
                .leadingAnchor()
                .constraintEqualToAnchor(&clip.leadingAnchor()),
            iv.list
                .trailingAnchor()
                .constraintEqualToAnchor(&clip.trailingAnchor()),
        ]);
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
            sleep.setAccessibilityLabel(Some(&say!("settings.sleep")));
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
            let size = t!(
                "settings.size",
                percent = language::percent(format!("{:.0}", size * 100.0))
            );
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
        self.add_sites();
        self.add_data();
        self.show_choices();
    }

    fn add_places(&self) {
        let mtm = self.mtm();
        let buttons = PLACES.iter().enumerate().map(|(index, title)| {
            let button = HandButton::radio(&t!(*title), self, sel!(placeTabs:), mtm);
            button.setImagePosition(NSCellImagePosition::ImageTrailing);
            button.setTag(index as NSInteger);
            button
        });
        let buttons: Vec<_> = buttons.collect();
        let rows = [0, 1].map(|index| {
            let row = layout::line(&[&buttons[index]], &[], mtm);
            // The name presses it too, so it is as wide as the row.
            row.setDistribution(NSStackViewDistribution::Fill);
            buttons[index].setContentHuggingPriority_forOrientation(
                1.0,
                NSLayoutConstraintOrientation::Horizontal,
            );
            row
        });
        self.ivars().places.replace(buttons);
        self.add_section(
            &t!("settings.tabs"),
            &t!("settings.tabs_detail"),
            &[&rows[0], &rows[1]],
        );
        self.add_section(
            &t!("settings.memory"),
            &t!("settings.sleep_detail"),
            &[&named(&t!("settings.sleep"), &[self.sleep()], mtm)],
        );
    }

    fn add_sites(&self) {
        let iv = self.ivars();
        let mut names = self.names();
        names.extend(iv.rows.take().into_iter().map(|row| row.site));
        let (rows, lines): (Vec<_>, Vec<_>) = names.into_iter().map(|site| self.site(site)).unzip();
        iv.rows.replace(rows);
        let title = t!("settings.sites");
        if lines.is_empty() {
            let nothing = note(&t!("settings.no_sites"), self.mtm());
            let line = layout::line(&[&nothing], &[], self.mtm());
            self.add_section(&title, &t!("settings.sites_detail"), &[&line]);
        } else {
            let lines: Vec<&NSView> = lines.iter().map(|line| -> &NSView { line }).collect();
            self.add_section(&title, &t!("settings.sites_detail"), &lines);
        }
    }

    fn add_data(&self) {
        let (iv, mtm) = (self.ivars(), self.mtm());
        let clear = iv.clear.get_or_init(|| {
            let button = |title: &str, action| HandButton::new(title, self, action, mtm);
            let label = &say!("settings.data_site");
            iv.data.setAccessibilityLabel(Some(label));
            iv.data
                .widthAnchor()
                .constraintEqualToConstant(230.0)
                .setActive(true);
            [
                button(&t!("settings.clear_one"), sel!(clearOne:)),
                button(&t!("settings.clear_all"), sel!(clearAll:)),
            ]
        });
        self.add_section(
            &t!("settings.data"),
            &t!("settings.data_detail"),
            &[
                &named(&t!("settings.data_site"), &[&iv.data], mtm),
                &layout::line(&[], &[&clear[0], &clear[1]], mtm),
            ],
        );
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
            data.addItemWithTitle(&say!("settings.no_data"));
        }
        data.setEnabled(has_any);
        for button in self.ivars().clear.get().into_iter().flatten() {
            button.setEnabled(has_any);
        }
    }

    /// `detail` explains the title, and `rows` go in a card below.
    fn add_section(&self, title: &str, detail: &str, rows: &[&NSView]) {
        let mtm = self.mtm();
        let detail = note(detail, mtm);
        small(&detail);
        let card = card(rows, mtm);
        let section = column(2.0, mtm);
        let parts: [&NSView; 3] = [&heading(title, mtm), &detail, &card];
        for part in parts {
            section.addArrangedSubview(part);
            activate(&[part
                .widthAnchor()
                .constraintEqualToAnchor(&section.widthAnchor())]);
        }
        section.setCustomSpacing_afterView(8.0, &detail);
        let list = &self.ivars().list;
        list.addArrangedSubview(&section);
        activate(&[section
            .widthAnchor()
            .constraintEqualToAnchor_constant(&list.widthAnchor(), -2.0 * MARGIN)]);
    }

    fn site(&self, site: String) -> (Row, Retained<NSStackView>) {
        let mtm = self.mtm();
        let id = NSString::from_str(&site);
        let name = label(&site, &NSFont::systemFontOfSize(theme::BASE), mtm);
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
            one.setIdentifier(Some(&id));
            let label = t!("settings.rule_on", rule = title(*rule), site = site);
            one.setAccessibilityLabel(Some(&NSString::from_str(&label)));
            choices.addArrangedSubview(&one);
            one
        });
        let boxes = boxes.collect();

        let remove = HandButton::new(&t!("common.remove"), self, sel!(forget:), mtm);
        remove.setIdentifier(Some(&id));
        let label = t!("settings.forget", site = site);
        remove.setAccessibilityLabel(Some(&NSString::from_str(&label)));
        let texts = column(4.0, mtm);
        texts.addArrangedSubview(&first);
        texts.addArrangedSubview(&choices);
        let line = layout::line(&[&texts], &[&remove], mtm);
        (Row { site, boxes, zoom }, line)
    }

    fn run(&self, command: Command) {
        self.ivars().browser.run_from_window(command);
    }
}

/// The name of something, and its controls at the end of the row. They say their own names to VoiceOver.
fn named(name: &str, controls: &[&NSView], mtm: MainThreadMarker) -> Retained<NSStackView> {
    let name = label(name, &NSFont::systemFontOfSize(theme::BASE), mtm);
    name.setAccessibilityElement(false);
    layout::line(&[&name], controls, mtm)
}

/// "después de 5 minutos"
fn wait_name(seconds: u64) -> String {
    match seconds {
        NEVER => t!("settings.only_if_needed").into(),
        3600 => t!("settings.after_hour").into(),
        _ => many!("settings.after", seconds / 60),
    }
}
