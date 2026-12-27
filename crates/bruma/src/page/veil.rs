//! What waits in the place of a page that sleeps, until a person asks for it. Looking at the tab loads nothing.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use crate::browser::Browser;
use crate::page::tab::{Asleep, Slept, State, Tab, address_to_show};
use crate::page::web_tab::WebTab;
use crate::ui::button::{HandButton, show_hand};
use crate::ui::dates;
use crate::ui::layout::{MARGIN, WISH, activate, column, label};
use crate::ui::shape::{self, AccentCell, HALO};
use crate::ui::theme;

/// The same column as the page of an error.
const WIDTH: f64 = 440.0;
/// Where it starts, as a part of the height.
const TOP: f64 = 0.2;

/// Return, Enter and the space bar, as they are in every keyboard.
const WAKING_KEYS: [u16; 3] = [36, 76, 49];

pub struct Ivars {
    browser: Retained<Browser>,
    tab: Retained<WebTab>,
    slept: Option<Slept>,
    /// Says since when it sleeps.
    says: Retained<NSTextField>,
    button: Retained<HandButton>,
    shape: Retained<AccentCell>,
    /// Whether the keys came here with a key, and not with a click.
    by_keyboard: Cell<bool>,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements, and `Veil` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Veil;

    impl Veil {
        #[unsafe(method(drawRect:))]
        fn draw(&self, _dirty: NSRect) {
            theme::paper().setFill();
            NSRectFill(self.bounds());
        }

        /// A click on a text is a click on the page.
        #[unsafe(method_id(hitTest:))]
        fn hit(&self, point: NSPoint) -> Option<Retained<NSView>> {
            let hit: Option<Retained<NSView>> = unsafe { msg_send![super(self), hitTest: point] };
            let button: &NSView = &self.ivars().button;
            hit.map(|hit| if *hit == *button { hit } else { self.retain().into_super() })
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {}

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            if self.mouse_inRect(point, self.bounds()) {
                self.wake();
            }
        }

        #[unsafe(method(pressWake:))]
        fn press(&self, _button: &NSButton) {
            self.wake();
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let with = NSEventModifierFlags::Command | NSEventModifierFlags::Control | NSEventModifierFlags::Option;
            if WAKING_KEYS.contains(&event.keyCode()) && !event.modifierFlags().intersects(with) {
                self.wake();
            } else {
                // SAFETY: the signature of the same method of NSResponder.
                let _: () = unsafe { msg_send![super(self), keyDown: event] };
            }
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn takes_keys(&self) -> bool {
            true
        }

        #[unsafe(method(becomeFirstResponder))]
        fn gets_keyboard(&self) -> bool {
            let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
            self.show_ring(event.is_some_and(|event| event.r#type() == NSEventType::KeyDown));
            true
        }

        #[unsafe(method(resignFirstResponder))]
        fn loses_keyboard(&self) -> bool {
            self.show_ring(false);
            true
        }

        #[unsafe(method(resetCursorRects))]
        fn hand(&self) {
            show_hand(self);
        }
    }
);

impl Veil {
    fn new(browser: &Browser, tab: &Tab, asleep: &Asleep) -> Retained<Self> {
        let mtm = browser.mtm();
        let button = HandButton::empty(mtm);
        let shape = shape::accent(&button);
        button.setTitle(&say!("veil.wake"));
        // The keys are for the whole view.
        button.setRefusesFirstResponder(true);
        let says = label("", &NSFont::systemFontOfSize(theme::BASE), mtm);
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            tab: tab.web.clone(),
            slept: asleep.slept.clone(),
            says,
            button,
            shape,
            by_keyboard: Cell::default(),
        });
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        this.ivars().button.aim(&this, sel!(pressWake:));
        this.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        this.write_note(tab);
        this.say_when();
        this
    }

    /// For a page that left no look: its name, and where it is.
    fn write_note(&self, tab: &Tab) {
        let (iv, mtm) = (self.ivars(), self.mtm());
        let note = column(12.0, mtm);
        let title = label(&tab.label().to_string(), &theme::bold(theme::TITLE), mtm);
        let small = NSFont::systemFontOfSize(theme::NOTE);
        let address = second(&address_to_show(&tab.url().to_string()), &small, mtm);
        let hint = second(
            &t!("veil.or_click"),
            &NSFont::systemFontOfSize(theme::BASE),
            mtm,
        );
        let last = NSStackView::new(mtm);
        last.setSpacing(12.0 - HALO);
        last.addArrangedSubview(&iv.button);
        last.addArrangedSubview(&hint);
        for view in [&*title as &NSView, &iv.says, &address, &last] {
            note.addArrangedSubview(view);
        }
        note.setCustomSpacing_afterView(20.0 - HALO, &address);
        self.addSubview(&note);
        let above = NSLayoutGuide::new();
        self.addLayoutGuide(&above);
        let width = note.widthAnchor().constraintEqualToConstant(WIDTH);
        width.setPriority(WISH);
        activate(&[
            above.topAnchor().constraintEqualToAnchor(&self.topAnchor()),
            above
                .heightAnchor()
                .constraintEqualToAnchor_multiplier(&self.heightAnchor(), TOP),
            note.topAnchor()
                .constraintEqualToAnchor(&above.bottomAnchor()),
            width,
            note.widthAnchor()
                .constraintLessThanOrEqualToAnchor_constant(&self.widthAnchor(), -2.0 * MARGIN),
            note.centerXAnchor()
                .constraintEqualToAnchor(&self.centerXAnchor()),
            // The shape of the button starts where the texts do.
            last.leadingAnchor()
                .constraintEqualToAnchor_constant(&note.leadingAnchor(), -HALO),
        ]);
    }

    /// What it says gets old while somebody looks at it.
    fn say_when(&self) {
        let iv = self.ivars();
        let text = match &iv.slept {
            Some(slept) => t!("veil.slept", when = dates::ago(slept.since)),
            None => t!("veil.asleep"),
        };
        iv.says.setStringValue(&NSString::from_str(&text));
    }

    fn show_ring(&self, by_keyboard: bool) {
        self.ivars().by_keyboard.set(by_keyboard);
        self.ivars().shape.touch(false, by_keyboard);
    }

    fn wake(&self) {
        // Waking up takes this view away.
        let browser = self.ivars().browser.clone();
        browser.wake_front();
        browser.sync();
    }
}

fn second(text: &str, font: &NSFont, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = label(text, font, mtm);
    label.setTextColor(Some(&theme::second()));
    label
}

impl Browser {
    /// What waits in the place of the page in front, while its tab sleeps.
    pub fn front_veil(&self) -> Option<Retained<Veil>> {
        self.veil().borrow().clone()
    }

    /// Covers the place of the page while the tab in front sleeps, and only then. Safe to call at any time.
    pub fn show_veil(&self, front: &Tab) {
        let State::Asleep(asleep) = &front.state else {
            return self.drop_veil();
        };
        if let Some(veil) = self.front_veil().filter(|it| it.ivars().tab == front.web) {
            return veil.say_when();
        }
        self.drop_veil();
        self.clear_page_area();
        let veil = Veil::new(self, front, asleep);
        self.put_in_page_area(&veil);
        self.veil().replace(Some(veil));
        self.focus_page();
    }

    /// The next look at the tab in front makes another one if it still sleeps.
    pub fn drop_veil(&self) {
        // The borrow ends first, because a view that leaves the window can call the browser.
        let old = self.veil().take();
        if let Some(old) = old {
            old.removeFromSuperview();
        }
    }
}
