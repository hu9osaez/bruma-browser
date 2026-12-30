//! The page with the installed extensions. It only shows them: what its controls do are commands of the browser.

use std::borrow::Cow;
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
use crate::ui::theme;

const ICON_SIZE: f64 = 36.0;
/// Between the icon and the text.
const GAP: f64 = 12.0;
/// In seconds, and only while the page is in front.
const REFRESH_EVERY: f64 = 2.0;

pub struct Ivars {
    browser: Retained<Browser>,
    layout: OnceCell<Layout>,
    install: OnceCell<Retained<HandButton>>,
    cards: RefCell<Vec<Card>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
}

#[derive(Clone)]
struct Card {
    id: Id,
    name: String,
    version: String,
    icon: Retained<NSImageView>,
    description: Retained<NSTextField>,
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
                card.details.setTitle(&NSString::from_str(&details_title(hides)));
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
        let install = HandButton::new(&t!("extensions.install_file"), &this, sel!(install:), mtm);
        let layout = Layout::new(&Inner::Extensions.title(), &[&install], mtm);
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
        let (cards, boxes): (Vec<_>, Vec<_>) = summaries.iter().map(|one| self.card(one)).unzip();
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
            card.icon.setImage(one.icon.as_deref());
            let description = iv.browser.extension_description(&one.id);
            let text = description.clone().unwrap_or_default();
            card.description.setStringValue(&NSString::from_str(&text));
            let tip = description.as_deref().map(NSString::from_str);
            card.description.setToolTip(tip.as_deref());
            card.description.setHidden(description.is_none());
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
        let title = label(&t!("extensions.empty"), &theme::bold(theme::SECTION), mtm);
        let install = HandButton::main(&t!("extensions.install_file"), self, sel!(install:), mtm);
        let all = column(10.0, mtm);
        let texts = [
            note(&t!("extensions.what"), mtm),
            note(&t!("extensions.how"), mtm),
        ];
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

        let name = label(&one.name, &theme::bold(NSFont::systemFontSize()), mtm);
        let version = label(&one.version, &small, mtm);
        version.setTextColor(Some(&theme::second()));
        let named = NSStackView::new(mtm);
        named.setSpacing(6.0);
        named.setAlignment(NSLayoutAttribute::FirstBaseline);
        named.addArrangedSubview(&name);
        named.addArrangedSubview(&version);
        let texts = column(2.0, mtm);
        texts.addArrangedSubview(&named);
        let description_text = self.ivars().browser.extension_description(&one.id);
        let text = description_text.clone().unwrap_or_default();
        let description = label(
            &text,
            &NSFont::systemFontOfSize(NSFont::systemFontSize()),
            mtm,
        );
        description.setTextColor(Some(&theme::second()));
        let tip = description_text.as_deref().map(NSString::from_str);
        description.setToolTip(tip.as_deref());
        description.setHidden(description_text.is_none());
        texts.addArrangedSubview(&description);
        let is_on = one.status != Status::Off;
        let switch = HandSwitch::new(
            &t!("extensions.turn_on", name = one.name),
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
            &details_title(true),
            sel!(showDetails:),
            one,
            "extensions.details_of",
        );
        let options = self.action(
            &t!("extensions.options"),
            sel!(showOptions:),
            one,
            "extensions.options_of",
        );
        let remove = self.action(
            &t!("extensions.remove"),
            sel!(remove:),
            one,
            "extensions.remove_it",
        );
        let status = label("", &small, mtm);
        status.setTextColor(Some(&theme::second()));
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
            icon: icon.clone(),
            description: description.clone(),
            status,
            switch,
            options,
            details,
            powers,
        };
        (card, layout::card(&[&inside], mtm))
    }

    /// The text of `label`, which has the name of the extension, says what it does to who cannot see where it is.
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

fn name_for(control: &NSControl, one: &Summary, label: Option<&str>) {
    control.setIdentifier(Some(&NSString::from_str(one.id.as_str())));
    if let Some(label) = label {
        control.setAccessibilityLabel(Some(&say!(label, name = one.name)));
    }
}

fn details_title(are_hidden: bool) -> Cow<'static, str> {
    if are_hidden {
        t!("extensions.details")
    } else {
        t!("extensions.hide_details")
    }
}

fn describe(one: &Summary) -> Retained<NSString> {
    let text = match (one.status, one.memory_mb) {
        (Status::Off, _) => t!("extensions.off"),
        (Status::Loading, _) => t!("extensions.loading"),
        (Status::Broken, _) => t!("extensions.broken"),
        (Status::On, None) => t!("extensions.idle"),
        (Status::On, Some(mb)) => t!("extensions.uses", mb = format!("{mb:.0}")),
    };
    NSString::from_str(&text)
}
