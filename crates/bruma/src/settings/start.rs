//! The sections about what Bruma opens with and how it searches.

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::sel;
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::search::Engine;
use bruma_core::settings::{Settings, Start};

use super::SettingsWindow;
use crate::sites::panel::state;
use crate::ui::button::{HandButton, HandPopUp};

/// In the order of their list.
const STARTS: [(Start, &str); 2] = [
    (Start::LastTabs, "Las pestañas de la última vez"),
    (Start::Home, "La página de inicio"),
];
const HOME_WIDTH: f64 = 260.0;

pub struct Controls {
    start: Retained<HandPopUp>,
    home: Retained<NSTextField>,
    has_button: Retained<HandButton>,
    engine: Retained<HandPopUp>,
    suggests: Retained<HandButton>,
}

impl Controls {
    pub fn new(window: &SettingsWindow) -> Self {
        let mtm = window.mtm();
        let starts = STARTS.map(|(_, title)| title);
        let home = NSTextField::textFieldWithString(ns_string!(""), mtm);
        home.setPlaceholderString(Some(ns_string!("Nueva pestaña")));
        home.setAccessibilityLabel(Some(ns_string!("Página de inicio")));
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
        let this = Self {
            start: HandPopUp::new(starts, window, sel!(startWith:), mtm),
            home,
            has_button: HandButton::checkbox(
                "Mostrar su botón junto a la dirección",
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
                "Mostrar lo que otros buscan mientras escribes",
                window,
                sel!(toggleSuggestions:),
                mtm,
            ),
        };
        this.start
            .setAccessibilityLabel(Some(ns_string!("Al abrir Bruma")));
        this.engine
            .setAccessibilityLabel(Some(ns_string!("Buscar con")));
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
    }
}

impl SettingsWindow {
    pub(super) fn add_start(&self, controls: &Controls) {
        let use_open = HandButton::new(
            "Usar la página abierta",
            self,
            sel!(useOpenPage:),
            self.mtm(),
        );
        self.add_heading(
            "Inicio",
            "La página de inicio también se abre con ⇧⌘H. Sin una dirección es la nueva pestaña.",
        );
        self.add_named("Al abrir Bruma", &[&controls.start]);
        self.add_named("Página de inicio", &[&controls.home, &use_open]);
        self.add(&controls.has_button);
        self.end_section();
        self.add_heading(
            "Buscador",
            "Lo que escribes en la dirección va al buscador mientras lo escribes, sin cookies. Nunca va lo que parece una dirección, ni nada de una pestaña privada.",
        );
        self.add_named("Buscar con", &[&controls.engine]);
        self.add(&controls.suggests);
        self.end_section();
    }

    pub(super) fn start_at(index: NSInteger) -> Option<Start> {
        STARTS.get(index as usize).map(|(start, _)| *start)
    }
}
