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
use crate::ui::theme;

const WIDTH: f64 = 320.0;
const INSET: f64 = 16.0;

/// What is open under the button.
pub struct Panel {
    card: Retained<NSBox>,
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
                let title = t!("weather.add");
                ("cloud.sun", title.to_string(), title.to_string())
            }
            (Some(city), None) => {
                let spoken = t!("weather.in_city", city = city.name).into();
                ("cloud", city.name, spoken)
            }
            (Some(City { name, .. }), Some(weather)) => (
                weather.sf_symbol(),
                format!("{name}  {}°", weather.now),
                t!(
                    "weather.now_in_city",
                    city = name,
                    degrees = weather.now,
                    words = weather.words()
                )
                .into(),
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
        card.setCornerRadius(theme::CARD_RADIUS);
        card.setFillColor(&theme::paper());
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
        shadow.setShadowColor(Some(&theme::color(theme::SHADOW)));
        shadow.setShadowBlurRadius(24.0);
        shadow.setShadowOffset(NSSize::new(0.0, -8.0));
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
                &NSString::from_str(weather.sf_symbol()),
                None,
            );
            // SAFETY: the weight is a constant of AppKit.
            let look =
                NSImageSymbolConfiguration::configurationWithPointSize_weight(28.0, unsafe {
                    NSFontWeightRegular
                });
            let image = image.and_then(|image| image.imageWithSymbolConfiguration(&look));
            let image = NSImageView::imageViewWithImage(&image.unwrap_or_default(), mtm);
            image.setContentTintColor(Some(&theme::second()));
            image.setAccessibilityElement(false);
            now.addArrangedSubview(&image);
            let degrees = format!("{}°", weather.now);
            now.addArrangedSubview(&label(
                &degrees,
                &NSFont::systemFontOfSize(theme::LARGE),
                mtm,
            ));
            let words = label(
                &weather.words(),
                &NSFont::systemFontOfSize(theme::BASE),
                mtm,
            );
            words.setTextColor(Some(&theme::second()));
            now.addArrangedSubview(&words);
            content.addArrangedSubview(&now);
            let day = t!("weather.day", most = weather.most, least = weather.least);
            let size = NSFont::systemFontSize();
            content.addArrangedSubview(&label(&day, &NSFont::systemFontOfSize(size), mtm));
        } else {
            content.addArrangedSubview(&note(&t!("weather.unknown"), mtm));
        }
        let tools = NSStackView::new(mtm);
        tools.setSpacing(8.0);
        let change = HandButton::new(&t!("weather.change_city"), self, sel!(chooseCity:), mtm);
        let remove = HandButton::new(&t!("weather.remove"), self, sel!(removeWeather:), mtm);
        for button in [&change, &remove] {
            tools.addArrangedSubview(button);
        }
        content.setCustomSpacing_afterView(14.0, &content.arrangedSubviews().lastObject().unwrap());
        content.addArrangedSubview(&tools);
        let source = HandButton::link(&t!("weather.source"), self, sel!(openSource:), mtm);
        source.setFont(Some(&NSFont::systemFontOfSize(theme::NOTE)));
        content.addArrangedSubview(&source);
        self.open_panel(&content, None);
    }

    pub fn choose_city(&self) {
        let mtm = self.mtm();
        let content = column(10.0, mtm);
        content.addArrangedSubview(&heading(&t!("weather.where"), mtm));
        let field = NSTextField::textFieldWithString(ns_string!(""), mtm);
        field.setPlaceholderString(Some(&say!("weather.type_city")));
        field.setAccessibilityLabel(Some(&say!("weather.city")));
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
        let here = HandButton::new(&t!("weather.use_location"), self, sel!(useLocation:), mtm);
        let pin = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            ns_string!("location"),
            None,
        );
        here.setImage(pin.as_deref());
        here.setImagePosition(NSCellImagePosition::ImageLeading);
        // Without it, who does not see hears the name of the symbol.
        here.setAccessibilityLabel(Some(&here.title()));
        let privacy = note(&t!("weather.privacy"), mtm);
        privacy.setFont(Some(&NSFont::systemFontOfSize(theme::NOTE)));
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
                let button = HandButton::new(&found.full_name, self, sel!(takeCity:), mtm);
                button.setTag(index as isize);
                button.setBordered(false);
                button.setAlignment(NSTextAlignment::Left);
                button.setToolTip(Some(&NSString::from_str(&found.full_name)));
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
        self.say(&t!("weather.searching"), Vec::new());
        let this = objc2::rc::Weak::new(self);
        let address = forecast::address_of_places(name);
        let asked = self.browser().asker().get(&address, move |answer| {
            let Some(this) = this.load() else {
                return;
            };
            match answer.and_then(|answer| forecast::read_places(&answer)) {
                Some(found) if found.is_empty() => {
                    this.say(&t!("weather.none_found"), found);
                }
                Some(found) => this.say("", found),
                None => this.say(&t!("weather.cannot_search"), Vec::new()),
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
        self.say(&t!("weather.locating"), Vec::new());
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
                let city = City::near(&t!("weather.my_location"), place.latitude, place.longitude);
                self.browser().change_city(Some(city));
                drop(finder);
                return;
            }
            Err(Refusal::Forbidden) => t!("weather.not_allowed"),
            Err(Refusal::Unknown) => t!("weather.not_located"),
        };
        self.say(&text, Vec::new());
    }

    pub fn open_source(&self) {
        let address = Address::Web(forecast::SOURCE.into());
        let browser = self.browser().retain();
        browser.run_from_window(Command::NewTab(Some(address)));
    }
}
