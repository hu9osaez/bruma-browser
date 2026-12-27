//! What waits in the place of a page that sleeps, until a person asks for it. Looking at the tab loads nothing.
//!
//! With the last look of the page it says so in a panel over it, and without one in a note. The same view covers the page while it
//! wakes up, because a page that did not paint yet is white.

use std::cell::Cell;
use std::ptr::{self, NonNull};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel,
};
use objc2_app_kit::*;
use objc2_core_graphics::CGImage;
use objc2_foundation::*;

use crate::browser::Browser;
use crate::page::look::Look;
use crate::page::tab::{Asleep, Page, Slept, State, Tab, address_to_show};
use crate::page::web_tab::WebTab;
use crate::ui::button::{HandButton, show_hand};
use crate::ui::dates;
use crate::ui::layout::{INSET, MARGIN, WISH, activate, card, column, label};
use crate::ui::shape::{self, AccentCell, HALO};
use crate::ui::theme;

/// The same column as the page of an error.
const WIDTH: f64 = 440.0;
/// Where it starts, as a part of the height.
const TOP: f64 = 0.2;

const PANEL: NSSize = NSSize::new(400.0, 74.0);
/// Between the panel and the end of the view.
const UNDER: f64 = 24.0;

/// How much of the look the fog hides, in percent, and how much while the pointer is over it. A page is almost always light,
/// so the dark fog has to be thicker.
const FOG: [u8; 2] = [72, 40];
const DARK_FOG: [u8; 2] = [80, 50];
/// How long the fog takes to open, in seconds.
const OPENING: f64 = 0.15;

/// Return, Enter and the space bar, as they are in every keyboard.
const WAKING_KEYS: [u16; 3] = [36, 76, 49];

/// `_WKRenderingProgressEventFirstVisuallyNonEmptyLayout`.
const SOMETHING_TO_SEE: NSUInteger = 1 << 1;

pub struct Ivars {
    browser: Retained<Browser>,
    tab: Retained<WebTab>,
    slept: Option<Slept>,
    /// Of the page. VoiceOver says it before the rest.
    title: Retained<NSString>,
    /// Has all the pixels of the look, so it only lives as long as this view.
    picture: Option<Retained<NSView>>,
    /// Says since when it sleeps, and then that it wakes up.
    says: Retained<NSTextField>,
    /// Says that a click anywhere does the same as the button.
    hint: Retained<NSTextField>,
    button: Retained<HandButton>,
    shape: Retained<AccentCell>,
    is_over: Cell<bool>,
    has_ring: Cell<bool>,
    is_waking: Cell<bool>,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements, and `Veil` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Veil;

    impl Veil {
        /// One color needs no pixels.
        #[unsafe(method(wantsUpdateLayer))]
        fn wants_layer(&self) -> bool {
            true
        }

        #[unsafe(method(updateLayer))]
        fn update(&self) {
            if let Some(layer) = self.layer() {
                layer.setBackgroundColor(Some(&theme::paper().CGColor()));
            }
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn look_changed(&self) {
            // SAFETY: the signature of NSView's method.
            let _: () = unsafe { msg_send![super(self), viewDidChangeEffectiveAppearance] };
            self.set_fog(false);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            self.point(true);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.point(false);
        }

        /// No event comes for a pointer that was already there, as when somebody uses the keyboard to change of tab.
        #[unsafe(method(viewDidMoveToWindow))]
        fn moved(&self) {
            let is_active = NSApplication::sharedApplication(self.mtm()).isActive();
            if let Some(window) = self.window().filter(|_| is_active) {
                let point = self.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
                self.ivars().is_over.set(self.mouse_inRect(point, self.bounds()));
                self.set_fog(false);
            }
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

        /// VoiceOver presses where it is, without looking for the button.
        #[unsafe(method(accessibilityPerformPress))]
        fn pressed_by_voice(&self) -> bool {
            self.wake();
            true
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
            if !self.is_waking() {
                show_hand(self);
            }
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
        let slept = asleep.slept.clone();
        let look = slept.as_ref().and_then(|slept| slept.look.as_deref());
        let look = look.and_then(Look::image);
        let normal = NSFont::systemFontOfSize(theme::BASE);
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            tab: tab.web.clone(),
            slept,
            title: tab.label(),
            picture: look.as_ref().map(|_| NSView::new(mtm)),
            says: label("", &normal, mtm),
            hint: second("", &normal, mtm),
            button,
            shape,
            is_over: Cell::default(),
            has_ring: Cell::default(),
            is_waking: Cell::default(),
        });
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        this.setAccessibilityElement(true);
        // SAFETY: a constant of AppKit.
        this.setAccessibilityRole(Some(unsafe { NSAccessibilityGroupRole }));
        this.setWantsLayer(true);
        this.setClipsToBounds(true);
        this.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        this.ivars().button.aim(&this, sel!(pressWake:));
        this.follow_pointer();
        match look {
            Some(look) => this.show_look(&look),
            None => this.write_note(tab),
        }
        this.say_when();
        this
    }

    fn follow_pointer(&self) {
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::ActiveInActiveApp
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the owner is the view that keeps the area, and it has both methods.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(self),
                None,
            )
        };
        self.addTrackingArea(&area);
    }

    /// As wide as the view, from its top. What does not fit goes below its end.
    fn show_look(&self, look: &CGImage) {
        let Some(picture) = &self.ivars().picture else {
            return;
        };
        picture.setWantsLayer(true);
        // Nobody draws in it, so AppKit leaves alone what the layer has.
        picture.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::Never);
        picture.setTranslatesAutoresizingMaskIntoConstraints(false);
        if let Some(layer) = picture.layer() {
            let look: &AnyObject = look.as_ref();
            // SAFETY: a layer takes an image.
            unsafe { layer.setContents(Some(look)) };
        }
        self.addSubview(picture);
        let (wide, high) = (CGImage::width(Some(look)), CGImage::height(Some(look)));
        activate(&[
            picture
                .topAnchor()
                .constraintEqualToAnchor(&self.topAnchor()),
            picture
                .leadingAnchor()
                .constraintEqualToAnchor(&self.leadingAnchor()),
            picture
                .trailingAnchor()
                .constraintEqualToAnchor(&self.trailingAnchor()),
            picture.heightAnchor().constraintEqualToAnchor_multiplier(
                &picture.widthAnchor(),
                high as f64 / wide as f64,
            ),
        ]);
        self.set_fog(false);
        self.add_panel();
    }

    fn add_panel(&self) {
        let (iv, mtm) = (self.ivars(), self.mtm());
        iv.says.setFont(Some(&theme::bold(theme::BASE)));
        iv.hint.setStringValue(&say!("veil.click"));
        let panel = card(&[], mtm);
        panel.setFillColor(&theme::paper());
        panel.setBorderColor(&theme::line());
        panel.setTranslatesAutoresizingMaskIntoConstraints(false);
        // Two lines of 20 points.
        let texts = column(4.0, mtm);
        texts.addArrangedSubview(&iv.says);
        texts.addArrangedSubview(&iv.hint);
        iv.button
            .setTranslatesAutoresizingMaskIntoConstraints(false);
        panel.addSubview(&texts);
        panel.addSubview(&iv.button);
        self.addSubview(&panel);
        let width = panel.widthAnchor().constraintEqualToConstant(PANEL.width);
        width.setPriority(WISH);
        activate(&[
            width,
            panel.heightAnchor().constraintEqualToConstant(PANEL.height),
            panel
                .widthAnchor()
                .constraintLessThanOrEqualToAnchor_constant(&self.widthAnchor(), -2.0 * INSET),
            panel
                .centerXAnchor()
                .constraintEqualToAnchor(&self.centerXAnchor()),
            panel
                .bottomAnchor()
                .constraintEqualToAnchor_constant(&self.bottomAnchor(), -UNDER),
            texts
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&panel.leadingAnchor(), INSET),
            texts
                .centerYAnchor()
                .constraintEqualToAnchor(&panel.centerYAnchor()),
            texts
                .trailingAnchor()
                .constraintLessThanOrEqualToAnchor_constant(&iv.button.leadingAnchor(), -INSET),
            iv.button
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&panel.trailingAnchor(), HALO - INSET),
            iv.button
                .centerYAnchor()
                .constraintEqualToAnchor(&panel.centerYAnchor()),
        ]);
        theme::float(&panel);
    }

    /// For a page that left no look: its name, and where it is.
    fn write_note(&self, tab: &Tab) {
        let (iv, mtm) = (self.ivars(), self.mtm());
        let note = column(12.0, mtm);
        let title = label(&iv.title.to_string(), &theme::bold(theme::TITLE), mtm);
        let small = NSFont::systemFontOfSize(theme::NOTE);
        let address = second(&address_to_show(&tab.url().to_string()), &small, mtm);
        iv.hint.setStringValue(&say!("veil.or_click"));
        let last = NSStackView::new(mtm);
        last.setSpacing(12.0 - HALO);
        last.addArrangedSubview(&iv.button);
        last.addArrangedSubview(&iv.hint);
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
        let when = iv.slept.as_ref().map(|slept| dates::ago(slept.since));
        let sleeps = match &when {
            Some(when) => t!("veil.slept", when = when),
            None => t!("veil.asleep"),
        };
        // Who does not see the fog has to hear that the page is not there.
        self.name(&sleeps);
        let seen = when.filter(|_| self.has_look());
        let seen = seen.map(|when| t!("veil.was_like_this", when = when));
        let says = NSString::from_str(&seen.unwrap_or(sleeps));
        iv.says.setStringValue(&says);
    }

    fn name(&self, state: &str) {
        let name = format!("{}. {state}", self.ivars().title);
        self.setAccessibilityLabel(Some(&NSString::from_str(&name)));
    }

    pub fn has_look(&self) -> bool {
        self.ivars().picture.is_some()
    }

    pub fn is_waking(&self) -> bool {
        self.ivars().is_waking.get()
    }

    /// In percent. `None` without a look, where there is nothing to hide.
    pub fn fog(&self) -> Option<u8> {
        let fog = if theme::is_dark(&self.effectiveAppearance()) {
            DARK_FOG
        } else {
            FOG
        };
        let fog = fog[usize::from(self.ivars().is_over.get())];
        self.has_look().then_some(fog)
    }

    /// The fog has the color of the paper behind the picture, so less of the picture is more fog.
    fn set_fog(&self, slowly: bool) {
        let (Some(picture), Some(fog)) = (&self.ivars().picture, self.fog()) else {
            return;
        };
        let is_still = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        let seen = f64::from(100 - fog) / 100.0;
        if !slowly || is_still {
            return picture.setAlphaValue(seen);
        }
        let picture = picture.clone();
        let open = RcBlock::new(move |context: NonNull<NSAnimationContext>| {
            // SAFETY: AppKit passes a valid context.
            unsafe { context.as_ref() }.setDuration(OPENING);
            picture.animator().setAlphaValue(seen);
        });
        NSAnimationContext::runAnimationGroup(&open);
    }

    /// The pointer came over it, or left.
    pub fn point(&self, is_over: bool) {
        self.ivars().is_over.set(is_over);
        self.touch_button();
        self.set_fog(true);
    }

    fn show_ring(&self, has_ring: bool) {
        self.ivars().has_ring.set(has_ring);
        self.touch_button();
    }

    /// A click anywhere presses the button, so the pointer is over it when it is over the view.
    fn touch_button(&self) {
        let iv = self.ivars();
        iv.shape.touch(iv.is_over.get(), iv.has_ring.get());
    }

    fn wake(&self) {
        if !self.is_waking() {
            let browser = self.ivars().browser.clone();
            browser.wake_front();
            browser.sync();
        }
    }

    /// From now on there is nothing to press, and only the page takes it away.
    fn wait(&self) {
        let iv = self.ivars();
        if iv.is_waking.replace(true) {
            return;
        }
        iv.says.setStringValue(&say!("veil.waking"));
        self.name(&t!("veil.waking"));
        iv.hint.setHidden(true);
        iv.button.setHidden(true);
        if let Some(window) = self.window() {
            window.invalidateCursorRectsForView(self);
        }
    }
}

fn second(text: &str, font: &NSFont, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = label(text, font, mtm);
    label.setTextColor(Some(&theme::second()));
    label
}

/// Without a way to know it, the end of the load says that the page is there.
fn tell_when_painted(page: &Page) {
    if page.respondsToSelector(sel!(_setObservedRenderingProgressEvents:)) {
        // SAFETY: the method takes the events and returns nothing.
        let _: () =
            unsafe { msg_send![&**page, _setObservedRenderingProgressEvents: SOMETHING_TO_SEE] };
    }
}

impl Browser {
    /// What waits in the place of the page in front while its tab sleeps, or what covers it while it wakes up.
    pub fn front_veil(&self) -> Option<Retained<Veil>> {
        self.veil().borrow().clone()
    }

    /// Puts it there while the tab in front sleeps, leaves it until the page has something to see, and takes it away for
    /// everything else. Safe to call at any time.
    pub fn show_veil(&self, front: &Tab) {
        let veil = self.front_veil();
        let veil = veil.filter(|veil| veil.ivars().tab == front.web);
        match (&front.state, veil) {
            (State::Asleep(_), Some(veil)) if !veil.is_waking() => veil.say_when(),
            (State::Asleep(asleep), _) => self.put_veil(front, asleep),
            (State::Awake(awake), Some(veil)) if front.is_loading() => {
                if !veil.is_waking() {
                    tell_when_painted(&awake.page);
                }
                veil.wait();
            }
            (State::Awake(_), Some(_)) => self.uncover(),
            (State::Awake(_), None) => drop(self.drop_veil()),
        }
    }

    fn put_veil(&self, front: &Tab, asleep: &Asleep) {
        self.drop_veil();
        self.clear_page_area();
        let veil = Veil::new(self, front, asleep);
        self.put_in_page_area(&veil);
        self.veil().replace(Some(veil));
        self.focus_page();
    }

    /// The page that woke up is ready, and gets the keys if they were here.
    pub fn uncover(&self) {
        if self.drop_veil() {
            self.focus_page();
        }
    }

    /// The next `show_veil` makes another one if the tab in front still sleeps. Returns whether it had the keys.
    pub fn drop_veil(&self) -> bool {
        // The borrow ends first, because a view that leaves the window can call the browser.
        let Some(old) = self.veil().take() else {
            return false;
        };
        let first = self.window().firstResponder();
        let had_keys =
            first.is_some_and(|first| ptr::eq(&raw const *first, Retained::as_ptr(&old).cast()));
        old.removeFromSuperview();
        had_keys
    }
}
