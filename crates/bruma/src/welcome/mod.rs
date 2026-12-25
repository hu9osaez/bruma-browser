//! The welcome: three steps that somebody new sees once, and that the menu opens again.
//!
//! What the person chooses applies at once, so leaving in the middle keeps it and changes nothing more.

mod default_browser;
mod drawing;

use std::cell::{Cell, RefCell};
use std::path::Path;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use serde_json::{Value, json};

use bruma_core::address::inner::Inner;
use bruma_core::search::Engine;
use bruma_core::settings::Side;

use crate::bookmarks::import::Chooser;
use crate::browser::Browser;
use crate::browser::command::Command;
use crate::inner::{Beginning, InnerPage};
use crate::ui::button::{HandButton, HandPopUp, HandSwitch};
use crate::ui::layout::{
    Flipped, Ground, MARGIN, activate, card, center, column, heading, label, note, row,
};
use crate::welcome::drawing::{Gradient, dots, place_choice, show_place};

const STEPS: usize = 3;
/// Above and below what a step has.
const EDGE: f64 = 64.0;
/// Between the two places for the tabs, and between the cards of the last step.
const GAP: f64 = 16.0;
/// What Bruma does without anybody asking.
const ALREADY: [(&str, &str, &str); 3] = [
    (
        "shield.lefthalf.filled",
        "Bloquea anuncios",
        "Y a quienes te siguen de un sitio a otro.",
    ),
    (
        "moon.zzz",
        "Duerme pestañas",
        "Las que no usas dejan de gastar memoria.",
    ),
    (
        "eyeglasses",
        "Pestañas privadas",
        "No dejan historial. Ábrelas con ⇧⌘N.",
    ),
];

/// Whether nobody used this folder yet. It has to be asked before anything is made there.
pub fn is_for_somebody_new(profile: &Path) -> bool {
    // Each one can be there without the others, also with the name that it gets when it breaks.
    let names = ["settings", "session", "history", "bookmarks"];
    let ends = ["json", "db", "broken"];
    !names.iter().any(|name| {
        ends.iter()
            .any(|end| profile.join(name).with_extension(end).exists())
    })
}

impl Browser {
    /// Opens the welcome for somebody new who only opened Bruma. A link of another app comes before this.
    pub fn welcome(&self) {
        if !self.takes_welcome() || !self.has_only_an_empty_tab() {
            return;
        }
        // Before it opens, so that something that goes wrong with it happens only once.
        self.settings().change(|now| now.was_welcomed = true);
        self.open_inner(Inner::Welcome);
        self.sync();
    }

    /// The tab of the welcome begins again as an empty one.
    fn leave_welcome(&self) {
        let page = self.page();
        if self.inner_of(&page) == Some(Inner::Welcome) {
            self.begin(&page, Beginning::in_front(Inner::NewTab));
            self.sync();
            self.address_field().edit();
        }
    }
}

pub struct Ivars {
    browser: Retained<Browser>,
    ground: Retained<Ground>,
    sky: Retained<Gradient>,
    /// What the step has.
    column: Retained<NSStackView>,
    /// "Omitir", "Atrás" and the one that goes on. The dots are between the last two.
    skip: RefCell<Option<Retained<HandButton>>>,
    footer: Retained<NSView>,
    step: Cell<usize>,
    /// Only in the second step.
    choices: RefCell<Option<Choices>>,
    chooser: RefCell<Option<Retained<Chooser>>>,
}

/// What shows the settings, which can change somewhere else.
#[derive(Clone)]
struct Choices {
    /// In the order of `SIDES`.
    places: [(Retained<NSBox>, Retained<HandButton>); 2],
    engine: Retained<HandPopUp>,
    suggests: Retained<HandSwitch>,
    /// Who gets what the person types.
    detail: Retained<NSTextField>,
}

const SIDES: [(Side, &str); 2] = [(Side::Top, "Arriba"), (Side::Left, "Al costado")];

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Welcome` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Welcome;

    impl Welcome {
        #[unsafe(method(skip:))]
        fn skip(&self, _button: &AnyObject) {
            self.ivars().browser.leave_welcome();
        }

        #[unsafe(method(back:))]
        fn back(&self, _button: &AnyObject) {
            self.show(self.ivars().step.get().saturating_sub(1));
        }

        #[unsafe(method(next:))]
        fn next(&self, _button: &AnyObject) {
            let next = self.ivars().step.get() + 1;
            if next < STEPS {
                self.show(next);
            } else {
                self.ivars().browser.leave_welcome();
            }
        }

        #[unsafe(method(placeTabs:))]
        fn place_tabs(&self, button: &NSButton) {
            let browser = &self.ivars().browser;
            let (side, _) = SIDES[button.tag() as usize];
            let is_new = browser.settings().now().side != side;
            if is_new {
                browser.run_from_window(Command::ToggleColumn);
            }
            // The button turned itself on.
            self.show_choices();
        }

        #[unsafe(method(chooseEngine:))]
        fn choose_engine(&self, choice: &NSPopUpButton) {
            let index = usize::try_from(choice.indexOfSelectedItem()).unwrap_or(0);
            if let Some(engine) = Engine::ALL.get(index) {
                let browser = &self.ivars().browser;
                browser.settings().change(|now| now.search.engine = *engine);
                browser.settings_changed();
            }
        }

        #[unsafe(method(suggest:))]
        fn suggest(&self, switch: &NSSwitch) {
            let suggests = switch.state() == NSControlStateValueOn;
            let browser = &self.ivars().browser;
            browser.settings().change(|now| now.search.suggests = suggests);
            browser.settings_changed();
        }

        #[unsafe(method(makeDefault:))]
        fn make_default(&self, _button: &AnyObject) {
            self.ivars().browser.make_default();
        }
    }
);

/// The page of Bruma. Its controls need an object that lives as long as them.
pub struct Page(Retained<Welcome>);

impl Page {
    pub fn new(browser: &Browser) -> Self {
        let mtm = browser.mtm();
        let this = Welcome::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            ground: Ground::new(mtm),
            sky: Gradient::sky(mtm),
            column: column(12.0, mtm),
            skip: RefCell::default(),
            footer: NSView::new(mtm),
            step: Cell::default(),
            choices: RefCell::default(),
            chooser: RefCell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Welcome> = unsafe { msg_send![super(this), init] };
        this.arrange();
        this.show(0);
        Self(this)
    }
}

impl InnerPage for Page {
    fn view(&self) -> &NSView {
        &self.0.ivars().ground
    }

    fn refresh(&self) {
        self.0.show_choices();
        if self.0.ivars().step.get() == STEPS - 1 {
            self.0.draw(STEPS - 1);
        }
    }

    fn state(&self) -> Value {
        json!({ "step": self.0.ivars().step.get() + 1, "steps": STEPS })
    }
}

impl Welcome {
    /// What stays from one step to the next: the buttons around, and a middle that scrolls when the window is small.
    fn arrange(&self) {
        let (iv, mtm) = (self.ivars(), self.mtm());
        let ground = &iv.ground;
        iv.sky.setFrame(ground.bounds());
        ground.addSubview(&iv.sky);
        // SAFETY: the signature of NSView's designated initializer.
        let inside: Retained<Flipped> =
            unsafe { msg_send![Flipped::alloc(mtm), initWithFrame: NSRect::ZERO] };
        inside.setTranslatesAutoresizingMaskIntoConstraints(false);
        inside.addSubview(&iv.column);
        let scroll = NSScrollView::new(mtm);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDrawsBackground(false);
        scroll.setDocumentView(Some(&inside));
        let skip = HandButton::link("Omitir", self, sel!(skip:), mtm);
        skip.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        for view in [&*scroll as &NSView, &iv.footer, &skip] {
            view.setTranslatesAutoresizingMaskIntoConstraints(false);
            ground.addSubview(view);
        }
        let clip = scroll.contentView();
        let middle = iv
            .column
            .centerYAnchor()
            .constraintEqualToAnchor(&inside.centerYAnchor());
        // Something taller than the window starts at the top.
        middle.setPriority(NSLayoutPriorityDefaultLow);
        activate(&[
            skip.topAnchor()
                .constraintEqualToAnchor_constant(&ground.topAnchor(), 24.0),
            skip.trailingAnchor()
                .constraintEqualToAnchor_constant(&ground.trailingAnchor(), -MARGIN),
            scroll
                .topAnchor()
                .constraintEqualToAnchor_constant(&ground.topAnchor(), EDGE),
            scroll
                .bottomAnchor()
                .constraintEqualToAnchor(&iv.footer.topAnchor()),
            scroll
                .leadingAnchor()
                .constraintEqualToAnchor(&ground.leadingAnchor()),
            scroll
                .trailingAnchor()
                .constraintEqualToAnchor(&ground.trailingAnchor()),
            iv.footer
                .bottomAnchor()
                .constraintEqualToAnchor(&ground.bottomAnchor()),
            iv.footer
                .heightAnchor()
                .constraintEqualToConstant(EDGE + 16.0),
            inside
                .topAnchor()
                .constraintEqualToAnchor(&clip.topAnchor()),
            inside
                .leadingAnchor()
                .constraintEqualToAnchor(&clip.leadingAnchor()),
            inside
                .widthAnchor()
                .constraintEqualToAnchor(&clip.widthAnchor()),
            inside
                .heightAnchor()
                .constraintGreaterThanOrEqualToAnchor(&clip.heightAnchor()),
            iv.column
                .topAnchor()
                .constraintGreaterThanOrEqualToAnchor(&inside.topAnchor()),
            iv.column
                .bottomAnchor()
                .constraintLessThanOrEqualToAnchor(&inside.bottomAnchor()),
            middle,
        ]);
        center(&iv.column, &inside);
        center(&iv.footer, ground);
        iv.skip.replace(Some(skip));
    }

    fn show(&self, step: usize) {
        let iv = self.ivars();
        iv.step.set(step);
        iv.chooser.take();
        self.draw(step);
        if let Some(scroll) = iv.column.enclosingScrollView() {
            scroll.contentView().scrollToPoint(NSPoint::ZERO);
        }
    }

    /// The same step again keeps what was chosen in it.
    fn draw(&self, step: usize) {
        let iv = self.ivars();
        iv.choices.take();
        for old in iv.column.arrangedSubviews() {
            old.removeFromSuperview();
        }
        iv.sky.setHidden(step > 0);
        match step {
            0 => self.greet(),
            1 => self.offer_choices(),
            _ => self.offer_bookmarks(),
        }
        self.fill_footer(step);
        if let Some(window) = iv.ground.window() {
            window.recalculateKeyViewLoop();
        }
    }

    fn fill_footer(&self, step: usize) {
        let (footer, mtm) = (&self.ivars().footer, self.mtm());
        for old in footer.subviews() {
            old.removeFromSuperview();
        }
        let is_last = step == STEPS - 1;
        // There the other button does the same.
        if let Some(skip) = &*self.ivars().skip.borrow() {
            skip.setHidden(is_last);
        }
        let title = if is_last {
            "Empezar a navegar"
        } else {
            "Siguiente"
        };
        let next = HandButton::main(title, self, sel!(next:), mtm);
        next.setControlSize(NSControlSize::Large);
        let dots = dots(step, STEPS, mtm);
        let mut views: Vec<&NSView> = vec![&next, &dots];
        let back = HandButton::link("Atrás", self, sel!(back:), mtm);
        back.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        if step > 0 {
            views.push(&back);
        }
        for view in views {
            view.setTranslatesAutoresizingMaskIntoConstraints(false);
            footer.addSubview(view);
            let middle = footer.centerYAnchor();
            activate(&[view.centerYAnchor().constraintEqualToAnchor(&middle)]);
        }
        activate(&[
            next.trailingAnchor()
                .constraintEqualToAnchor(&footer.trailingAnchor()),
            dots.centerXAnchor()
                .constraintEqualToAnchor(&footer.centerXAnchor()),
        ]);
        if step > 0 {
            activate(&[back
                .leadingAnchor()
                .constraintEqualToAnchor(&footer.leadingAnchor())]);
        }
    }

    /// Each one is as wide as the column, and has that much room after it.
    fn fill(&self, views: &[(&NSView, f64)]) {
        let column = &self.ivars().column;
        for (view, space) in views {
            column.addArrangedSubview(view);
            column.setCustomSpacing_afterView(*space, view);
            let width = column.widthAnchor();
            activate(&[view.widthAnchor().constraintEqualToAnchor(&width)]);
        }
    }

    fn title(&self, text: &str, size: f64) -> Retained<NSTextField> {
        let title = note(text, self.mtm());
        title.setFont(Some(&NSFont::boldSystemFontOfSize(size)));
        title.setTextColor(Some(&NSColor::labelColor()));
        title
    }

    fn greet(&self) {
        let title = self.title("Hola. Esto es Bruma.", 40.0);
        let text = note(
            "Un navegador liviano, que casi no se nota en tu Mac.",
            self.mtm(),
        );
        text.setFont(Some(&NSFont::systemFontOfSize(18.0)));
        for one in [&title, &text] {
            one.setAlignment(NSTextAlignment::Center);
        }
        let sun = column(0.0, self.mtm());
        sun.setAlignment(NSLayoutAttribute::CenterX);
        sun.addArrangedSubview(&Gradient::sun(self.mtm()));
        self.fill(&[(&sun, 40.0), (&title, 12.0), (&text, 0.0)]);
    }

    fn offer_choices(&self) {
        let mtm = self.mtm();
        let title = self.title("A tu manera", 28.0);
        let text = note("Puedes cambiarlo cuando quieras en Configuración.", mtm);
        let places =
            SIDES.map(|(side, name)| place_choice(side, name, self, sel!(placeTabs:), mtm));
        for (index, (_, button)) in places.iter().enumerate() {
            button.setTag(index as NSInteger);
            let label = format!("Pestañas {}", SIDES[index].1.to_lowercase());
            button.setAccessibilityLabel(Some(&NSString::from_str(&label)));
        }
        let both = self.side_by_side(&[&places[0].0, &places[1].0]);

        let titles = Engine::ALL.map(Engine::title);
        let engine = HandPopUp::new(titles, self, sel!(chooseEngine:), mtm);
        engine.setAccessibilityLabel(Some(ns_string!("Buscador")));
        let suggests = HandSwitch::new(
            "Completar lo que escribes",
            false,
            self,
            sel!(suggest:),
            mtm,
        );
        let detail = label(
            "",
            &NSFont::systemFontOfSize(NSFont::systemFontSize() - 2.0),
            mtm,
        );
        detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let first = row(None, "Buscador", "", &[&engine], mtm);
        let name = label(
            "Completar lo que escribes",
            &NSFont::systemFontOfSize(NSFont::systemFontSize()),
            mtm,
        );
        let texts = column(1.0, mtm);
        texts.addArrangedSubview(&name);
        texts.addArrangedSubview(&detail);
        let second = crate::ui::layout::line(&[&texts], &[&suggests], mtm);
        let search = card(&[&first, &second], mtm);
        self.fill(&[
            (&title, 6.0),
            (&text, 24.0),
            (&heading("Pestañas", mtm), 8.0),
            (&both, 24.0),
            (&heading("Búsqueda", mtm), 8.0),
            (&search, 0.0),
        ]);
        self.ivars().choices.replace(Some(Choices {
            places,
            engine,
            suggests,
            detail,
        }));
        self.show_choices();
    }

    /// Makes the second step tell the truth.
    fn show_choices(&self) {
        let Some(choices) = self.ivars().choices.borrow().clone() else {
            return;
        };
        let (side, search) = {
            let now = self.ivars().browser.settings().now();
            (now.side, now.search)
        };
        for ((border, button), (own, _)) in choices.places.iter().zip(SIDES) {
            show_place(border, button, own == side);
        }
        let index = Engine::ALL.iter().position(|one| *one == search.engine);
        choices
            .engine
            .selectItemAtIndex(index.unwrap_or(0) as NSInteger);
        choices.suggests.setState(if search.suggests {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        let detail = if search.suggests {
            format!(
                "{} recibe lo que escribes en la dirección.",
                search.engine.title()
            )
        } else {
            "Nadie recibe lo que escribes hasta que presionas Intro.".into()
        };
        choices.detail.setStringValue(&NSString::from_str(&detail));
    }

    fn offer_bookmarks(&self) {
        let (iv, mtm) = (self.ivars(), self.mtm());
        let title = self.title("Trae tus marcadores", 28.0);
        let text = note(
            "Elige de dónde. Bruma solo los lee: en el otro navegador no cambia nada.",
            mtm,
        );
        let kept = iv.chooser.take();
        let chooser = kept.unwrap_or_else(|| Chooser::new(&iv.browser, false));
        let already = ALREADY.map(|(symbol, name, detail)| self.already(symbol, name, detail));
        let already = self.side_by_side(&[&already[0], &already[1], &already[2]]);
        let own = if iv.browser.is_default() {
            row(
                None,
                "Bruma es tu navegador predeterminado",
                "Los enlaces de otras apps se abren aquí.",
                &[],
                mtm,
            )
        } else {
            let button = HandButton::new("Hacer predeterminado", self, sel!(makeDefault:), mtm);
            row(
                None,
                "Navegador predeterminado",
                "Los enlaces de otras apps se abrirán en Bruma.",
                &[&button],
                mtm,
            )
        };
        self.fill(&[
            (&title, 6.0),
            (&text, 20.0),
            (chooser.view(), 28.0),
            (&heading("Bruma ya hace esto por ti", mtm), 8.0),
            (&already, GAP),
            (&card(&[&own], mtm), 0.0),
        ]);
        iv.chooser.replace(Some(chooser));
    }

    fn already(&self, symbol: &str, name: &str, detail: &str) -> Retained<NSBox> {
        let mtm = self.mtm();
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(symbol),
            None,
        );
        let image = NSImageView::imageViewWithImage(&image.unwrap_or_default(), mtm);
        image.setContentTintColor(Some(&NSColor::controlAccentColor()));
        // The name says it all.
        image.setAccessibilityElement(false);
        let detail = note(detail, mtm);
        detail.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::systemFontSize() - 1.0,
        )));
        let inside = column(6.0, mtm);
        inside.setEdgeInsets(NSEdgeInsets {
            top: 14.0,
            left: 14.0,
            bottom: 14.0,
            right: 14.0,
        });
        for view in [&*image as &NSView, &heading(name, mtm), &detail] {
            inside.addArrangedSubview(view);
        }
        let width = inside.widthAnchor();
        activate(&[detail
            .widthAnchor()
            .constraintEqualToAnchor_constant(&width, -28.0)]);
        card(&[&inside], mtm)
    }

    /// With the same width and the same height.
    fn side_by_side(&self, views: &[&NSView]) -> Retained<NSStackView> {
        let all = NSStackView::new(self.mtm());
        all.setSpacing(GAP);
        all.setDistribution(NSStackViewDistribution::FillEqually);
        all.setAlignment(NSLayoutAttribute::Top);
        for view in views {
            all.addArrangedSubview(view);
            let height = all.heightAnchor();
            activate(&[view.heightAnchor().constraintEqualToAnchor(&height)]);
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn somebody_with_anything_of_a_run_is_not_new() {
        let name = format!("bruma-welcome-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        assert!(is_for_somebody_new(&folder));
        fs::create_dir_all(&folder).unwrap();
        // It is there from the start of this same run.
        fs::write(folder.join("running"), "").unwrap();
        assert!(is_for_somebody_new(&folder));
        for file in [
            "settings.json",
            "session.json",
            "history.db",
            "bookmarks.json",
            "session.broken",
        ] {
            fs::write(folder.join(file), "").unwrap();
            assert!(!is_for_somebody_new(&folder), "{file}");
            fs::remove_file(folder.join(file)).unwrap();
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
