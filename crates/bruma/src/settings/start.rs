//! The sections about what Bruma opens with and how it searches.

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::sel;
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::language::Language;
use bruma_core::search::Engine;
use bruma_core::settings::{Settings, Start};

use super::{SettingsWindow, column};
use crate::sites::panel::state;
use crate::ui::button::{HandButton, HandPopUp};

/// In the order of their list.
const STARTS: [(Start, &str); 2] = [
    (Start::LastTabs, "settings.last_tabs"),
    (Start::Home, "settings.home_page"),
];
const HOME_WIDTH: f64 = 260.0;

pub struct Controls {
    start: Retained<HandPopUp>,
    home: Retained<NSTextField>,
    has_button: Retained<HandButton>,
    engine: Retained<HandPopUp>,
    suggests: Retained<HandButton>,
    language: Retained<HandPopUp>,
}

impl Controls {
    pub fn new(window: &SettingsWindow) -> Self {
        let mtm = window.mtm();
        let starts = STARTS.map(|(_, title)| t!(title));
        let home = NSTextField::textFieldWithString(ns_string!(""), mtm);
        home.setPlaceholderString(Some(&say!("common.new_tab")));
        home.setAccessibilityLabel(Some(&say!("common.home")));
        // SAFETY: `SettingsWindow` implements the action.
        unsafe {
            home.setTarget(Some(window));
            home.setAction(Some(sel!(setHome:)));
        }
        if let Some(cell) = home.cell() {
            cell.setSendsActionOnEndEditing(true);
            cell.setScrollable(true);
        }
        home.widthAnchor()
            .constraintEqualToConstant(HOME_WIDTH)
            .setActive(true);
        // Each one in its own language, for whoever does not understand the one that Bruma speaks.
        let languages = [t!("settings.system_language")]
            .into_iter()
            .chain(Language::ALL.map(|language| language.title().into()));
        let this = Self {
            language: HandPopUp::new(languages, window, sel!(speak:), mtm),
            start: HandPopUp::new(starts, window, sel!(startWith:), mtm),
            home,
            has_button: HandButton::checkbox(
                &t!("settings.home_button"),
                window,
                sel!(toggleHomeButton:),
                mtm,
            ),
            engine: HandPopUp::new(
                Engine::ALL.map(Engine::title),
                window,
                sel!(searchWith:),
                mtm,
            ),
            suggests: HandButton::checkbox(
                &t!("settings.suggests"),
                window,
                sel!(toggleSuggestions:),
                mtm,
            ),
        };
        this.start
            .setAccessibilityLabel(Some(&say!("settings.on_start")));
        this.language
            .setAccessibilityLabel(Some(&say!("settings.language")));
        this.engine
            .setAccessibilityLabel(Some(&say!("settings.search_with")));
        this
    }

    pub fn show(&self, now: &Settings) {
        let index = STARTS
            .iter()
            .position(|(start, _)| *start == now.home.start);
        self.start
            .selectItemAtIndex(index.unwrap_or(0) as NSInteger);
        // Somebody may be writing there.
        if self.home.currentEditor().is_none() {
            let home = now.home.address.as_deref().unwrap_or_default();
            self.home.setStringValue(&NSString::from_str(home));
        }
        self.has_button.setState(state(now.home.has_button));
        let engine = Engine::ALL.iter().position(|one| *one == now.search.engine);
        self.engine
            .selectItemAtIndex(engine.unwrap_or(0) as NSInteger);
        self.suggests.setState(state(now.search.suggests));
        let language = Language::ALL
            .iter()
            .position(|one| Some(*one) == now.language);
        let language = language.map_or(0, |index| index + 1);
        self.language.selectItemAtIndex(language as NSInteger);
    }
}

impl SettingsWindow {
    pub(super) fn add_start(&self, controls: &Controls) {
        let use_open = HandButton::new(
            &t!("settings.use_open"),
            self,
            sel!(useOpenPage:),
            self.mtm(),
        );
        self.add_heading(&t!("settings.language"), &t!("settings.language_detail"));
        self.add(&column(&[&controls.language], self));
        self.end_section();
        self.add_heading(&t!("settings.start"), &t!("settings.start_detail"));
        self.add_named(&t!("settings.on_start"), &[&controls.start]);
        self.add_named(&t!("common.home"), &[&controls.home, &use_open]);
        self.add(&controls.has_button);
        self.end_section();
        self.add_heading(&t!("settings.search"), &t!("settings.search_detail"));
        self.add_named(&t!("settings.search_with"), &[&controls.engine]);
        self.add(&controls.suggests);
        self.end_section();
    }

    /// `None` is the one of the system.
    pub(super) fn language_at(index: NSInteger) -> Option<Language> {
        let index = usize::try_from(index).ok()?.checked_sub(1)?;
        Language::ALL.get(index).copied()
    }

    pub(super) fn start_at(index: NSInteger) -> Option<Start> {
        STARTS.get(index as usize).map(|(start, _)| *start)
    }
}
