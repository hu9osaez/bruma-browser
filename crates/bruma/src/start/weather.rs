//! The weather in the new tab: its button at the top, and the panel that it opens with the forecast or with the way to
//! choose a city.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, Message, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::address::Address;
use bruma_core::newtab::weather::{self as forecast, Found, Weather};
use bruma_core::settings::City;

use super::location::{Finder, Place, Refusal};
use super::page::NewTabView;
use crate::ask::Asked;
use crate::browser::command::Command;
use crate::ui::button::HandButton;
use crate::ui::layout::{WISH, activate, card, column, heading, label, note};

const WIDTH: f64 = 320.0;
const INSET: f64 = 16.0;

/// What is open under the button.
pub struct Panel {
    card: Retained<NSBox>,
    /// Only to choose a city, as all the ones below.
    choice: Option<Choice>,
}

struct Choice {
    field: Retained<NSTextField>,
    /// Under the field.
    results: Retained<NSStackView>,
    found: RefCell<Vec<Found>>,
    asked: RefCell<Option<Asked>>,
    finder: RefCell<Option<Retained<Finder>>>,
}

impl Drop for Choice {
    fn drop(&mut self) {
        if let Some(finder) = self.finder.take() {
            finder.stop();
        }
    }
}

impl NewTabView {
    fn city(&self) -> Option<City> {
        self.browser().settings().now().city.clone()
    }

    fn weather(&self) -> Option<Weather> {
        let last = self.browser().start().weather.get();
        last.map(|(_, weather)| weather)
    }

    /// Without a city it only offers to choose one.
    pub fn show_weather(&self) {
        let chip = &self.parts().chip;
        let weather = self.weather();
        let (symbol, title, spoken) = match (self.city(), &weather) {
            (None, _) => {
                let title = "Agregar el clima";
                ("cloud.sun", title.to_owned(), title.to_owned())
            }
            (Some(city), None) => {
                let spoken = format!("Clima en {}", city.name);
                ("cloud", city.name, spoken)
            }
            (Some(City { name, .. }), Some(weather)) => (
                weather.symbol(),
                format!("{name}  {}°", weather.now),
                format!("Clima en {name}: {}°, {}", weather.now, weather.words()),
            ),
        };
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(symbol),
            None,
        );
        chip.setImage(image.as_deref());
        // The symbol would touch the text.
        chip.setTitle(&NSString::from_str(&format!("\u{2009}{title}")));
        chip.setAccessibilityLabel(Some(&NSString::from_str(&spoken)));
        let is_forecast = self.with_panel(|panel| panel.choice.is_none());
        if is_forecast == Some(true) {
            self.open_forecast();
        }
    }

    fn with_panel<T>(&self, look: impl FnOnce(&Panel) -> T) -> Option<T> {
        self.ivars().panel.borrow().as_ref().map(look)
    }

    pub fn toggle_weather(&self) {
        if !self.close_panel() {
            if self.city().is_some() {
                self.open_forecast();
            } else {
                self.choose_city();
            }
        }
    }

    /// Returns false when there is none.
    pub fn close_panel(&self) -> bool {
        let Some(panel) = self.ivars().panel.take() else {
            return false;
        };
        panel.card.removeFromSuperview();
        true
    }

    fn open_panel(&self, content: &NSStackView, choice: Option<Choice>) {
        self.close_panel();
        let mtm = self.mtm();
        let card = card(&[], mtm);
        card.setCornerRadius(14.0);
        card.setTranslatesAutoresizingMaskIntoConstraints(false);
        card.addSubview(content);
        let chip = &self.parts().chip;
        // SAFETY: the button is in the page as long as the page lives.
        let Some(page) = (unsafe { chip.superview() }) else {
            return;
        };
        page.addSubview(&card);
        let width = card.widthAnchor().constraintEqualToConstant(WIDTH);
        width.setPriority(WISH);
        activate(&[
            width,
            card.leadingAnchor()
                .constraintGreaterThanOrEqualToAnchor_constant(&page.leadingAnchor(), INSET),
            card.trailingAnchor()
                .constraintEqualToAnchor(&chip.trailingAnchor()),
            card.topAnchor()
                .constraintEqualToAnchor_constant(&chip.bottomAnchor(), 8.0),
            content
                .topAnchor()
                .constraintEqualToAnchor_constant(&card.topAnchor(), INSET),
            content
                .bottomAnchor()
                .constraintEqualToAnchor_constant(&card.bottomAnchor(), -INSET),
            content
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&card.leadingAnchor(), INSET),
            content
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&card.trailingAnchor(), -INSET),
        ]);
        let shadow = NSShadow::new();
        shadow.setShadowColor(Some(&NSColor::blackColor().colorWithAlphaComponent(0.18)));
        shadow.setShadowBlurRadius(18.0);
        shadow.setShadowOffset(NSSize::new(0.0, -6.0));
        card.setWantsLayer(true);
        card.setShadow(Some(&shadow));
        self.ivars().panel.replace(Some(Panel { card, choice }));
    }

    fn open_forecast(&self) {
        let Some(city) = self.city() else {
            self.close_panel();
            return;
        };
        let mtm = self.mtm();
        let content = column(10.0, mtm);
        content.addArrangedSubview(&heading(&city.name, mtm));
        if let Some(weather) = self.weather() {
            let now = NSStackView::new(mtm);
            now.setSpacing(10.0);
            let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(weather.symbol()),
                None,
            );
            // SAFETY: the weight is a constant of AppKit.
            let look =
                NSImageSymbolConfiguration::configurationWithPointSize_weight(28.0, unsafe {
                    NSFontWeightRegular
                });
            let image = image.and_then(|image| image.imageWithSymbolConfiguration(&look));
            let image = NSImageView::imageViewWithImage(&image.unwrap_or_default(), mtm);
            image.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
            image.setAccessibilityElement(false);
            now.addArrangedSubview(&image);
            let degrees = format!("{}°", weather.now);
            now.addArrangedSubview(&label(&degrees, &NSFont::systemFontOfSize(32.0), mtm));
            let words = label(weather.words(), &NSFont::systemFontOfSize(15.0), mtm);
            words.setTextColor(Some(&NSColor::secondaryLabelColor()));
            now.addArrangedSubview(&words);
            content.addArrangedSubview(&now);
            let day = format!("Máxima {}°  ·  Mínima {}°", weather.most, weather.least);
            let size = NSFont::systemFontSize();
            content.addArrangedSubview(&label(&day, &NSFont::systemFontOfSize(size), mtm));
        } else {
            let text =
                "No se pudo saber el clima. Bruma lo intenta otra vez cuando abres una pestaña.";
            content.addArrangedSubview(&note(text, mtm));
        }
        let tools = NSStackView::new(mtm);
        tools.setSpacing(8.0);
        let change = HandButton::new("Cambiar la ciudad", self, sel!(chooseCity:), mtm);
        let remove = HandButton::new("Quitar el clima", self, sel!(removeWeather:), mtm);
        for button in [&change, &remove] {
            tools.addArrangedSubview(button);
        }
        content.setCustomSpacing_afterView(14.0, &content.arrangedSubviews().lastObject().unwrap());
        content.addArrangedSubview(&tools);
        let source = HandButton::link(
            "Datos de Open-Meteo, CC BY 4.0",
            self,
            sel!(openSource:),
            mtm,
        );
        source.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::smallSystemFontSize(),
        )));
        content.addArrangedSubview(&source);
        self.open_panel(&content, None);
    }

    pub fn choose_city(&self) {
        let mtm = self.mtm();
        let content = column(10.0, mtm);
        content.addArrangedSubview(&heading("¿Dónde quieres ver el clima?", mtm));
        let field = NSTextField::textFieldWithString(ns_string!(""), mtm);
        field.setPlaceholderString(Some(ns_string!("Escribe una ciudad")));
        field.setAccessibilityLabel(Some(ns_string!("Ciudad")));
        field.setBezelStyle(NSTextFieldBezelStyle::RoundedBezel);
        field.setControlSize(NSControlSize::Large);
        if let Some(cell) = field.cell() {
            cell.setSendsActionOnEndEditing(false);
        }
        // SAFETY: `NewTabView` implements the action, and lives as long as the field.
        unsafe {
            field.setTarget(Some(self));
            field.setAction(Some(sel!(findCity:)));
            field.setDelegate(Some(ProtocolObject::from_ref(self)));
        }
        let results = column(8.0, mtm);
        let here = HandButton::new("Usar mi ubicación", self, sel!(useLocation:), mtm);
        let pin = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            ns_string!("location"),
            None,
        );
        here.setImage(pin.as_deref());
        here.setImagePosition(NSCellImagePosition::ImageLeading);
        // Without it, who does not see hears the name of the symbol.
        here.setAccessibilityLabel(Some(&here.title()));
        let privacy = note(
            "Open-Meteo recibe la ciudad que buscas y una ubicación aproximada, con un margen de unos 11 km.",
            mtm,
        );
        privacy.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::smallSystemFontSize(),
        )));
        for view in [&*field as &NSView, &results, &here, &privacy] {
            content.addArrangedSubview(view);
        }
        for view in [&*field as &NSView, &results, &privacy] {
            let width = view.widthAnchor();
            activate(&[width.constraintEqualToAnchor(&content.widthAnchor())]);
        }
        // Nothing is there until somebody looks for a city.
        results.setHidden(true);
        let choice = Choice {
            field: field.clone(),
            results,
            found: RefCell::default(),
            asked: RefCell::default(),
            finder: RefCell::default(),
        };
        self.open_panel(&content, Some(choice));
        if let Some(window) = self.window() {
            window.makeFirstResponder(Some(&field));
        }
    }

    /// Puts `text` or the cities under the field.
    fn say(&self, text: &str, found: Vec<Found>) {
        let mtm = self.mtm();
        self.with_panel(|panel| {
            let Some(choice) = &panel.choice else {
                return;
            };
            for old in choice.results.arrangedSubviews() {
                old.removeFromSuperview();
            }
            if !text.is_empty() {
                choice.results.addArrangedSubview(&note(text, mtm));
            }
            for (index, found) in found.iter().enumerate() {
                let button = HandButton::new(&found.whole, self, sel!(takeCity:), mtm);
                button.setTag(index as isize);
                button.setBordered(false);
                button.setAlignment(NSTextAlignment::Left);
                button.setToolTip(Some(&NSString::from_str(&found.whole)));
                button.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                choice.results.addArrangedSubview(&button);
                let width = choice.results.widthAnchor();
                activate(&[button.widthAnchor().constraintEqualToAnchor(&width)]);
            }
            choice.results.setHidden(false);
            choice.found.replace(found);
        });
    }

    pub fn find_city(&self) {
        let name = self.with_panel(|panel| {
            let field = panel.choice.as_ref().map(|choice| &choice.field);
            field.map(|field| field.stringValue().to_string())
        });
        let name = name.flatten().unwrap_or_default();
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        self.say("Buscando…", Vec::new());
        let this = objc2::rc::Weak::new(self);
        let address = forecast::address_of_places(name);
        let asked = self.browser().asker().get(&address, move |answer| {
            let Some(this) = this.load() else {
                return;
            };
            match answer.and_then(|answer| forecast::read_places(&answer)) {
                Some(found) if found.is_empty() => {
                    this.say("Ninguna ciudad se llama así.", found);
                }
                Some(found) => this.say("", found),
                None => this.say("No se pudo buscar. Revisa tu conexión.", Vec::new()),
            }
        });
        self.with_panel(|panel| {
            if let Some(choice) = &panel.choice {
                choice.asked.replace(Some(asked));
            }
        });
    }

    pub fn take_city(&self, index: usize) {
        let city = self.with_panel(|panel| {
            let choice = panel.choice.as_ref()?;
            let found = choice.found.borrow().get(index).cloned();
            found.map(|found| found.city)
        });
        if let Some(city) = city.flatten() {
            self.close_panel();
            self.browser().change_city(Some(city));
        }
    }

    pub fn use_location(&self) {
        let start = self.browser().start();
        if self.browser().is_automated() {
            // A test never asks where this Mac is.
            return self.located(start.place.ok_or(Refusal::Forbidden));
        }
        self.say("Buscando tu ubicación…", Vec::new());
        let this = objc2::rc::Weak::new(self);
        let finder = Finder::new(self.mtm(), move |place| {
            if let Some(this) = this.load() {
                this.located(place);
            }
        });
        let Some(finder) = finder else {
            return self.located(Err(Refusal::Unknown));
        };
        self.with_panel(|panel| {
            if let Some(choice) = &panel.choice {
                choice.finder.replace(Some(finder));
            }
        });
    }

    fn located(&self, place: Result<Place, Refusal>) {
        let text = match place {
            Ok(place) => {
                // The finder that is calling goes with the panel, so it has to last until this ends.
                let finder = self.with_panel(|panel| panel.choice.as_ref()?.finder.take());
                self.close_panel();
                // Nobody is asked for the name of the place: that would tell somebody else where the person is.
                let city = City::near("Mi ubicación", place.latitude, place.longitude);
                self.browser().change_city(Some(city));
                drop(finder);
                return;
            }
            Err(Refusal::Forbidden) => {
                "macOS no deja que Bruma vea tu ubicación. Puedes cambiarlo en Ajustes del Sistema, Privacidad y seguridad, Localización, o escribir una ciudad."
            }
            Err(Refusal::Unknown) => "No se pudo saber dónde estás. Escribe una ciudad.",
        };
        self.say(text, Vec::new());
    }

    pub fn open_source(&self) {
        let address = Address::Web(forecast::SOURCE.into());
        let browser = self.browser().retain();
        browser.run_from_window(Command::NewTab(Some(address)));
    }
}
