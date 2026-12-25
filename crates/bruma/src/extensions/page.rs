//! The page with the installed extensions. It only shows them: what its controls do are commands of the browser.

use std::cell::{OnceCell, RefCell};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::address::inner::Inner;
use bruma_extensions::package::Id;

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::extensions::{Status, Summary};
use crate::inner::InnerPage;
use crate::sites::panel::state;
use crate::ui::button::{HandButton, HandSwitch};
use crate::ui::layout::{self, INSET, Layout, activate, column, label, note};

const ICON_SIZE: f64 = 36.0;
/// Between the icon and the text.
const GAP: f64 = 12.0;
/// In seconds, and only while the page is in front.
const REFRESH_EVERY: f64 = 2.0;
const WHAT_THEY_ARE: &str = "Las extensiones agregan funciones a Bruma, como guardar contraseñas u oscurecer las páginas. Son las mismas de Chrome, aunque no todas funcionan aquí.";
const HOW_TO_GET_ONE: &str = "Bruma las instala desde un archivo .zip o .crx, o desde su carpeta. Muchos autores publican ese archivo en el sitio de su proyecto. En la Chrome Web Store puedes ver las que hay, pero su botón para agregarlas solo funciona en Chrome.";

pub struct Ivars {
    browser: Retained<Browser>,
    layout: OnceCell<Layout>,
    install: OnceCell<Retained<HandButton>>,
    cards: RefCell<Vec<Card>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
}

/// What of an extension changes while its card is the same.
#[derive(Clone)]
struct Card {
    id: Id,
    name: String,
    version: String,
    status: Retained<NSTextField>,
    switch: Retained<HandSwitch>,
    options: Retained<HandButton>,
    details: Retained<HandButton>,
    powers: Retained<NSTextField>,
}

impl Card {
    fn is_of(&self, one: &Summary) -> bool {
        self.id == one.id && self.name == one.name && self.version == one.version
    }
}

define_class!(
    // SAFETY: NSView has no subclassing requirements, and `ExtensionsPage` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct ExtensionsPage;

    impl ExtensionsPage {
        /// Only the page in front is in the window, and nobody measures for the others.
        #[unsafe(method(viewDidMoveToWindow))]
        fn moved(&self) {
            if let Some(timer) = self.ivars().timer.take() {
                timer.invalidate();
            }
            if self.window().is_some() {
                self.measure();
                self.measure_again();
            }
        }

        #[unsafe(method(install:))]
        fn install(&self, _sender: &AnyObject) {
            self.run(Command::ChooseExtension);
        }

        #[unsafe(method(toggle:))]
        fn toggle(&self, control: &NSControl) {
            self.run_for(control, Command::ToggleExtension);
        }

        #[unsafe(method(showOptions:))]
        fn show_options(&self, control: &NSControl) {
            self.run_for(control, Command::ShowExtensionOptions);
        }

        #[unsafe(method(remove:))]
        fn remove(&self, control: &NSControl) {
            self.run_for(control, Command::RemoveExtension);
        }

        #[unsafe(method(showDetails:))]
        fn show_details(&self, control: &NSControl) {
            let cards = self.ivars().cards.borrow().clone();
            let id = control.identifier().map(|id| id.to_string());
            if let Some(card) = cards.iter().find(|card| Some(card.id.as_str()) == id.as_deref()) {
                let hides = !card.powers.isHidden();
                card.powers.setHidden(hides);
                card.details.setTitle(details_title(hides));
            }
        }
    }
);

impl InnerPage for Retained<ExtensionsPage> {
    fn view(&self) -> &NSView {
        self
    }

    fn refresh(&self) {
        self.show();
    }
}

impl ExtensionsPage {
    pub fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            layout: OnceCell::new(),
            install: OnceCell::new(),
            cards: RefCell::default(),
            timer: RefCell::default(),
        });
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        this.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        let install = HandButton::new("Instalar extensión…", &this, sel!(install:), mtm);
        let layout = Layout::new(Inner::Extensions.title(), &[&install], mtm);
        this.addSubview(layout.view());
        let _ = this.ivars().install.set(install);
        let _ = this.ivars().layout.set(layout);
        this.show();
        this
    }

    /// Keeps the cards while they are of the same extensions, so that a switch that somebody uses is not another one.
    fn show(&self) {
        let iv = self.ivars();
        let summaries = iv.browser.extension_summaries();
        let is_same = {
            let cards = iv.cards.borrow();
            let mut pairs = cards.iter().zip(&summaries);
            !summaries.is_empty()
                && cards.len() == summaries.len()
                && pairs.all(|(card, one)| card.is_of(one))
        };
        if !is_same {
            self.make_cards(&summaries);
        }
        self.update(&summaries);
    }

    fn make_cards(&self, summaries: &[Summary]) {
        let iv = self.ivars();
        let (Some(layout), Some(install)) = (iv.layout.get(), iv.install.get()) else {
            return;
        };
        // Without any there is one in the middle.
        install.setHidden(summaries.is_empty());
        let made: Vec<_> = summaries.iter().map(|one| self.card(one)).collect();
        let (cards, boxes): (Vec<_>, Vec<_>) = made.into_iter().unzip();
        // The old ones outlive the borrow, because letting a view go calls AppKit.
        let _old = iv.cards.replace(cards);
        if boxes.is_empty() {
            return layout.set(&[&self.empty()]);
        }
        let boxes: Vec<&NSView> = boxes.iter().map(|one| &***one).collect();
        layout.set(&boxes);
    }

    fn update(&self, summaries: &[Summary]) {
        let iv = self.ivars();
        let cards = iv.cards.borrow().clone();
        for (card, one) in cards.iter().zip(summaries) {
            card.status.setStringValue(&describe(one));
            card.switch.setState(state(one.status != Status::Off));
            card.options.setHidden(!one.has_options);
            let powers = iv.browser.extension_powers(&one.id);
            card.powers.setStringValue(&NSString::from_str(&powers));
        }
    }

    /// Only what changes without anybody doing something.
    fn measure(&self) {
        let cards = self.ivars().cards.borrow().clone();
        for one in self.ivars().browser.extension_summaries() {
            if let Some(card) = cards.iter().find(|card| card.id == one.id) {
                card.status.setStringValue(&describe(&one));
            }
        }
    }

    fn measure_again(&self) {
        let this = self.retain();
        // Leaving the window ends the timer, and with it this reference to the page.
        let check = RcBlock::new(move |_| this.measure());
        // SAFETY: the main thread schedules the timer and runs it.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(REFRESH_EVERY, true, &check)
        };
        timer.setTolerance(REFRESH_EVERY / 5.0);
        self.ivars().timer.replace(Some(timer));
    }

    fn empty(&self) -> Retained<NSStackView> {
        let mtm = self.mtm();
        let size = NSFont::systemFontSize();
        let title = label(
            "Todavía no tienes extensiones",
            &NSFont::boldSystemFontOfSize(size + 2.0),
            mtm,
        );
        let install = HandButton::main("Instalar extensión…", self, sel!(install:), mtm);
        let all = column(10.0, mtm);
        let texts = [note(WHAT_THEY_ARE, mtm), note(HOW_TO_GET_ONE, mtm)];
        let views: [&NSView; 4] = [&title, &texts[0], &texts[1], &install];
        for view in views {
            all.addArrangedSubview(view);
        }
        all.setCustomSpacing_afterView(18.0, &texts[1]);
        all
    }

    fn card(&self, one: &Summary) -> (Card, Retained<NSBox>) {
        let mtm = self.mtm();
        let small = NSFont::systemFontOfSize(NSFont::systemFontSize() - 2.0);
        let icon = NSImageView::new(mtm);
        icon.setImage(one.icon.as_deref());
        icon.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        activate(&[
            icon.widthAnchor().constraintEqualToConstant(ICON_SIZE),
            icon.heightAnchor().constraintEqualToConstant(ICON_SIZE),
        ]);

        let name = label(
            &one.name,
            &NSFont::boldSystemFontOfSize(NSFont::systemFontSize()),
            mtm,
        );
        let version = label(&one.version, &small, mtm);
        version.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let named = NSStackView::new(mtm);
        named.setSpacing(6.0);
        named.setAlignment(NSLayoutAttribute::FirstBaseline);
        named.addArrangedSubview(&name);
        named.addArrangedSubview(&version);
        let texts = column(2.0, mtm);
        texts.addArrangedSubview(&named);
        if let Some(text) = self.ivars().browser.extension_description(&one.id) {
            let description = label(
                &text,
                &NSFont::systemFontOfSize(NSFont::systemFontSize()),
                mtm,
            );
            description.setTextColor(Some(&NSColor::secondaryLabelColor()));
            description.setToolTip(Some(&NSString::from_str(&text)));
            texts.addArrangedSubview(&description);
        }
        let is_on = one.status != Status::Off;
        let switch = HandSwitch::new(
            &format!("Activar {}", one.name),
            is_on,
            self,
            sel!(toggle:),
            mtm,
        );
        name_for(&switch, one, None);
        let top = NSStackView::new(mtm);
        top.setSpacing(GAP);
        top.addView_inGravity(&icon, NSStackViewGravity::Leading);
        top.addView_inGravity(&texts, NSStackViewGravity::Leading);
        top.addView_inGravity(&switch, NSStackViewGravity::Trailing);

        let details = self.action(
            &details_title(true).to_string(),
            sel!(showDetails:),
            one,
            "Detalles de",
        );
        let options = self.action("Opciones", sel!(showOptions:), one, "Opciones de");
        let remove = self.action("Quitar…", sel!(remove:), one, "Quitar");
        let status = label("", &small, mtm);
        status.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let bottom = NSStackView::new(mtm);
        bottom.setSpacing(8.0);
        for button in [&details, &options, &remove] {
            bottom.addView_inGravity(button, NSStackViewGravity::Leading);
        }
        bottom.addView_inGravity(&status, NSStackViewGravity::Trailing);

        let powers = note("", mtm);
        powers.setHidden(true);
        let inside = column(10.0, mtm);
        let left = INSET + ICON_SIZE + GAP;
        inside.setEdgeInsets(NSEdgeInsets {
            top: INSET,
            left: INSET,
            bottom: INSET,
            right: INSET,
        });
        let rows: [(&NSView, f64); 3] = [(&top, INSET), (&bottom, left), (&powers, left)];
        for (row, start) in rows {
            inside.addArrangedSubview(row);
            activate(&[
                row.leadingAnchor()
                    .constraintEqualToAnchor_constant(&inside.leadingAnchor(), start),
                row.trailingAnchor()
                    .constraintEqualToAnchor_constant(&inside.trailingAnchor(), -INSET),
            ]);
        }
        let card = Card {
            id: one.id.clone(),
            name: one.name.clone(),
            version: one.version.clone(),
            status,
            switch,
            options,
            details,
            powers,
        };
        (card, layout::card(&[&inside], mtm))
    }

    /// `label` and the name of the extension say what it does to who cannot see where it is.
    fn action(&self, title: &str, action: Sel, one: &Summary, label: &str) -> Retained<HandButton> {
        let button = HandButton::new(title, self, action, self.mtm());
        button.setControlSize(NSControlSize::Small);
        name_for(&button, one, Some(label));
        button
    }

    fn run_for(&self, control: &NSControl, command: impl Fn(Id) -> Command) {
        let id = control.identifier();
        if let Some(id) = id.and_then(|id| Id::parse(&id.to_string())) {
            self.run(command(id));
        }
    }

    fn run(&self, command: Command) {
        self.ivars().browser.run_from_window(command);
    }
}

/// The control carries the identity of the extension that it is for.
fn name_for(control: &NSControl, one: &Summary, label: Option<&str>) {
    control.setIdentifier(Some(&NSString::from_str(one.id.as_str())));
    if let Some(label) = label {
        let label = NSString::from_str(&format!("{label} {}", one.name));
        control.setAccessibilityLabel(Some(&label));
    }
}

fn details_title(are_hidden: bool) -> &'static NSString {
    if are_hidden {
        ns_string!("Detalles")
    } else {
        ns_string!("Ocultar detalles")
    }
}

fn describe(one: &Summary) -> Retained<NSString> {
    let text = match (one.status, one.memory_mb) {
        (Status::Off, _) => "Desactivada".into(),
        (Status::Loading, _) => "Cargando…".into(),
        (Status::Broken, _) => "No se pudo cargar".into(),
        (Status::On, None) => "En reposo".into(),
        (Status::On, Some(mb)) => format!("Usa {mb:.0} MB"),
    };
    NSString::from_str(&text)
}
