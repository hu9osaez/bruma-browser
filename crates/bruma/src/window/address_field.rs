//! The text field with the address, inside a capsule.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::{
    NSDictionary, NSNotification, NSPoint, NSRange, NSRect, NSSize, NSString, NSUInteger, ns_string,
};

use bruma_core::address::{with_end_of_host, without_password};

use crate::browser::command::Command;
use crate::browser::menu;
use crate::private::notice::symbol;
use crate::ui::layout::box_around;
use crate::ui::shape::ARROW;
use crate::ui::theme;

const HEIGHT: f64 = 32.0;
const TEXT_HEIGHT: f64 = 18.0;
const TEXT_INSET: f64 = 14.0;
/// What the star takes at the end of the capsule. Its place is there even when there is no star.
pub const END: f64 = 24.0;
/// What each button between the text and the star takes.
const BUTTON: NSSize = NSSize::new(28.0, 28.0);
const NOTICE_HEIGHT: f64 = 24.0;
/// The border is always there, because the text moves with its width.
const BORDER: f64 = theme::RING;
const MARK_SPACE: f64 = 8.0;
/// What the notice leaves to the address, down to the width where only the symbol and the arrow of the notice fit.
const LEAST_TEXT: f64 = 120.0;
const LEAST_NOTICE: f64 = 40.0;
/// How much of an address is drawn. A page can write megabytes in its own.
const LONGEST: usize = 2000;

type View = Retained<NSView>;

/// What is in the capsule with the text, besides the star.
#[derive(Default)]
pub struct Ivars {
    has_grown: Cell<bool>,
    /// The address of the page in front.
    address: RefCell<String>,
    /// The whole address, when only a part of it is in the field.
    whole: RefCell<Option<String>>,
    /// Before the text, only while a private tab is in front.
    mark: RefCell<Option<View>>,
    /// Before the text, while the tab in front sleeps.
    asleep: RefCell<Option<View>>,
    /// Before the text, while what the page shows can be from somebody else.
    warning: RefCell<Option<View>>,
    /// Before the text, while Bruma writes the page.
    own: RefCell<Option<View>>,
    /// After the text, the notice of the windows that did not open.
    notice: RefCell<Option<View>>,
    /// How wide it wants to be.
    notice_width: Cell<f64>,
    /// After it.
    buttons: RefCell<Vec<View>>,
}

define_class!(
    // SAFETY: NSTextField has no subclassing requirements, and `AddressField` does not implement `Drop`.
    #[unsafe(super(NSTextField))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct AddressField;

    impl AddressField {
        /// Selects the whole address, ready to be replaced, unless the mouse chose a part of it. Only the click that brings
        /// the focus gets here: the ones after it go to the editor, which is over the field.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
            let nothing_selected = |editor: Retained<NSText>| editor.selectedRange().length == 0;
            if self.currentEditor().is_some_and(nothing_selected) {
                unsafe { self.selectText(None) };
            }
        }

        /// Whoever edits or copies the address wants all of it.
        #[unsafe(method(becomeFirstResponder))]
        fn become_first(&self) -> bool {
            if let Some(whole) = self.ivars().whole.take() {
                self.setStringValue(&NSString::from_str(&whole));
            }
            self.show_focus(true);
            unsafe { msg_send![super(self), becomeFirstResponder] }
        }

        /// What fitted before may not fit now.
        #[unsafe(method(setFrameSize:))]
        fn resized(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.fit();
        }

        #[unsafe(method(textDidEndEditing:))]
        fn end_editing(&self, notification: &NSNotification) {
            let _: () = unsafe { msg_send![super(self), textDidEndEditing: notification] };
            if self.currentEditor().is_none() {
                self.show_focus(false);
            }
        }

        /// AppKit asks before every change, whatever makes it: a key, a menu or a drop.
        #[unsafe(method(textView:shouldChangeTextInRange:replacementString:))]
        fn should_change(&self, editor: &NSTextView, range: NSRange, text: Option<&NSString>) -> bool {
            self.ivars().has_grown.set(text.is_some_and(|text| !text.is_empty()));
            unsafe { msg_send![super(self), textView: editor, shouldChangeTextInRange: range, replacementString: text] }
        }

        #[unsafe(method_id(textView:menu:forEvent:atIndex:))]
        fn menu(&self, _editor: &NSTextView, menu: &NSMenu, _event: &NSEvent, _index: NSUInteger) -> Option<Retained<NSMenu>> {
            self.add_to(menu);
            Some(menu.retain())
        }
    }
);

define_class!(
    /// What is around the text. A click there also starts to edit the address.
    // SAFETY: NSBox has no subclassing requirements, and `Capsule` does not implement `Drop`.
    #[unsafe(super(NSBox))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Retained<AddressField>]
    struct Capsule;

    impl Capsule {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            if self.ivars().currentEditor().is_none() {
                self.ivars().edit();
            }
        }

        #[unsafe(method(setFrameSize:))]
        fn resized(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.ivars().arrange();
        }

        #[unsafe(method(resetCursorRects))]
        fn cursor(&self) {
            let text = self.ivars().frame();
            let around = NSRect::new(
                NSPoint::new(text.origin.x, 0.0),
                NSSize::new(text.size.width, self.bounds().size.height),
            );
            self.addCursorRect_cursor(around, &NSCursor::IBeamCursor());
        }
    }
);

impl AddressField {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: the signature of NSView's designated initializer.
        let field = Self::alloc(mtm).set_ivars(Ivars::default());
        let field: Retained<Self> = unsafe { msg_send![super(field), initWithFrame: NSRect::ZERO] };
        field.setPlaceholderString(Some(&say!("address.hint")));
        field.setAccessibilityLabel(Some(&say!("address.title")));
        field.setBezeled(false);
        field.setDrawsBackground(false);
        field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        field.setUsesSingleLineMode(true);
        field.setTextColor(Some(&theme::text()));
        field.setAlignment(NSTextAlignment::Natural);
        field.setFocusRingType(NSFocusRingType::None);
        field.setAutomaticTextCompletionEnabled(false);
        field
    }

    /// Nobody says that the editing ended.
    pub fn stop_editing(&self) {
        self.abortEditing();
        self.show_focus(false);
    }

    fn show_focus(&self, has_focus: bool) {
        if let Some(capsule) = box_around(self) {
            let color = if has_focus {
                theme::accent()
            } else {
                theme::rim(theme::PAPER)
            };
            capsule.setBorderColor(&color);
        }
    }

    /// Whether the capsule says that the keys go here.
    pub fn has_ring(&self) -> bool {
        box_around(self).is_some_and(|capsule| capsule.borderColor() == theme::accent())
    }

    fn add_to(&self, menu: &NSMenu) {
        let browser = self.delegate();
        let item = browser
            .and_then(|browser| menu::again(&Command::PasteAndGo, (*browser).as_ref(), self.mtm()));
        if let Some(item) = item {
            // SAFETY: it only looks for it.
            let paste = unsafe { menu.indexOfItemWithTarget_andAction(None, Some(sel!(paste:))) };
            let paste = if paste < 0 {
                menu.numberOfItems() - 1
            } else {
                paste
            };
            menu.insertItem_atIndex(&item, paste + 1);
        }
    }

    /// Whether the last change put something in, and not only took something away.
    pub fn has_grown(&self) -> bool {
        self.ivars().has_grown.get()
    }

    /// Whether somebody is in the field and wrote nothing: what it has is still the address of the page.
    pub fn is_untouched(&self) -> bool {
        let editor = self.currentEditor();
        editor.is_some_and(|editor| editor.string().to_string() == *self.ivars().address.borrow())
    }

    /// Without the user that an address can have before its server, which looks like another server.
    pub fn show(&self, address: &str) {
        let iv = self.ivars();
        let last = iv.address.replace(without_password(address));
        if let Some(editor) = self.currentEditor()
            && last != *iv.address.borrow()
            && editor.string().to_string() == last
        {
            self.setStringValue(&NSString::from_str(&iv.address.borrow()));
            iv.whole.take();
            return unsafe { editor.selectAll(None) };
        }
        if iv.address.borrow().is_empty() {
            self.setStringValue(&NSString::new());
            iv.whole.take();
        }
        self.fit();
    }

    /// Writes as much of the address as there is room for, unless somebody is writing another one.
    fn fit(&self) {
        let iv = self.ivars();
        let address = iv.address.borrow().clone();
        if address.is_empty() || self.currentEditor().is_some() {
            return;
        }
        let shown = with_end_of_host(&address, |text| self.fits(text));
        let shown = shown.unwrap_or_else(|| address.clone());
        let shown: String = shown.chars().take(LONGEST).collect();
        let text = NSString::from_str(&shown);
        if self.stringValue() != text {
            self.setStringValue(&text);
        }
        iv.whole.replace((shown != address).then_some(address));
    }

    fn fits(&self, text: &str) -> bool {
        let font = self.font().expect("a text field has a font");
        let font: &AnyObject = &font;
        // SAFETY: the name goes with a font.
        let look = unsafe { NSDictionary::from_slices(&[NSFontAttributeName], &[font]) };
        let size = unsafe { NSString::from_str(text).sizeWithAttributes(Some(&look)) };
        // The text has a margin of two points at each side.
        size.width + 4.0 <= self.frame().size.width
    }

    /// Writes its texts in the language of now. What is before the address comes back with the next look at the tab.
    pub fn speak(&self) {
        self.setPlaceholderString(Some(&say!("address.hint")));
        let iv = self.ivars();
        for place in [&iv.mark, &iv.asleep, &iv.warning, &iv.own] {
            self.swap(place, None);
        }
    }

    /// VoiceOver says what is before the address with its name, and then the address.
    fn name(&self) {
        let iv = self.ivars();
        let mut name = if iv.mark.borrow().is_some() {
            t!("address.private_title").to_string()
        } else {
            t!("address.title").to_string()
        };
        let notes = [
            (&iv.asleep, "address.asleep"),
            (&iv.warning, "address.not_safe"),
            (&iv.own, "address.own"),
        ];
        for (mark, note) in notes {
            if mark.borrow().is_some() {
                name += ", ";
                name += &t!(note);
            }
        }
        self.setAccessibilityLabel(Some(&NSString::from_str(&name)));
    }

    /// Says before the address that the tab in front is private.
    pub fn set_private(&self, private: bool) {
        let mark = &self.ivars().mark;
        if mark.borrow().is_some() != private {
            self.swap(mark, private.then(|| private_mark(self.mtm())));
        }
    }

    /// Says before the address that what the page shows can be from somebody else.
    pub fn warn(&self, is_unsafe: bool) {
        let warning = &self.ivars().warning;
        if warning.borrow().is_some() != is_unsafe {
            self.swap(warning, is_unsafe.then(|| unsafe_mark(self.mtm())));
        }
    }

    /// Says before the address that the page is not there, also when its last look is.
    pub fn set_asleep(&self, sleeps: bool) {
        let asleep = &self.ivars().asleep;
        if asleep.borrow().is_some() != sleeps {
            self.swap(asleep, sleeps.then(|| asleep_mark(self.mtm())));
        }
    }

    /// Says before the address that Bruma wrote the page. A site can copy all the rest of it.
    pub fn set_own(&self, is_own: bool) {
        let own = &self.ivars().own;
        if own.borrow().is_some() != is_own {
            self.swap(own, is_own.then(|| own_mark(self.mtm())));
        }
    }

    fn swap(&self, place: &RefCell<Option<View>>, new: Option<View>) {
        if let Some(old) = place.replace(new) {
            old.removeFromSuperview();
        }
        self.arrange();
        self.name();
    }

    /// Puts these after the text, in the place of the ones that were there.
    pub fn show_at_end(&self, notice: Option<View>, buttons: Vec<View>) {
        let iv = self.ivars();
        let wanted = notice
            .as_ref()
            .map_or(0.0, |notice| notice.intrinsicContentSize().width + ARROW);
        if iv.notice_width.replace(wanted) == wanted
            && *iv.notice.borrow() == notice
            && *iv.buttons.borrow() == buttons
        {
            return;
        }
        let is_gone = |old: &&View| notice.as_ref() != Some(*old) && !buttons.contains(old);
        let (old_notice, old_buttons) = (iv.notice.borrow(), iv.buttons.borrow());
        for old in old_notice.iter().chain(&*old_buttons).filter(is_gone) {
            old.removeFromSuperview();
        }
        drop((old_notice, old_buttons));
        iv.notice.replace(notice);
        iv.buttons.replace(buttons);
        self.arrange();
    }

    /// Gives a place in the capsule to everything, and what is left to the text.
    fn arrange(&self) {
        // SAFETY: the capsule holds the field.
        let Some(capsule) = (unsafe { self.superview() }) else {
            return;
        };
        let tall = HEIGHT - 2.0 * BORDER;
        let put = |view: &NSView, left: f64, size: NSSize| {
            let bottom = ((tall - size.height) / 2.0).round();
            view.setFrame(NSRect::new(NSPoint::new(left, bottom), size));
            if unsafe { view.superview() }.is_none() {
                capsule.addSubview(view);
            }
        };
        let iv = self.ivars();
        let marks = [
            iv.mark.borrow().clone(),
            iv.asleep.borrow().clone(),
            iv.warning.borrow().clone(),
            iv.own.borrow().clone(),
        ];
        let mut start = TEXT_INSET;
        for mark in marks.into_iter().flatten() {
            let size = mark.frame().size;
            put(&mark, start, size);
            start += size.width.ceil() + MARK_SPACE;
        }
        let mut end = capsule.bounds().size.width - END - 6.0;
        for button in iv.buttons.borrow().iter().rev() {
            end -= BUTTON.width;
            put(button, end, BUTTON);
        }
        if let Some(notice) = &*iv.notice.borrow() {
            // In a narrow window the address goes first.
            let most = (end - start - LEAST_TEXT).max(LEAST_NOTICE);
            let width = iv.notice_width.get().min(most);
            end -= width;
            put(notice, end, NSSize::new(width, NOTICE_HEIGHT));
        }
        put(
            self,
            start,
            NSSize::new((end - start).max(0.0), TEXT_HEIGHT),
        );
    }

    pub fn capsule_on_screen(&self) -> NSRect {
        let rect = self.convertRect_toView(self.capsule_rect(), None);
        let window = self.window().expect("the address is in the window");
        window.convertRectToScreen(rect)
    }

    /// Selects everything in it, what was being typed included.
    pub fn edit(&self) {
        match self.currentEditor() {
            Some(editor) => unsafe { editor.selectAll(None) },
            None => {
                // `selectText:` does not go through `becomeFirstResponder`.
                self.show_focus(true);
                unsafe { self.selectText(None) }
            }
        }
    }

    /// Puts the field in the view that goes next to the buttons.
    pub fn capsule(&self) -> Retained<NSView> {
        let capsule = Capsule::alloc(self.mtm()).set_ivars(self.retain());
        // SAFETY: the signature of NSView's designated initializer.
        let capsule: Retained<Capsule> =
            unsafe { msg_send![super(capsule), initWithFrame: NSRect::ZERO] };
        capsule.setBoxType(NSBoxType::Custom);
        capsule.setBorderWidth(BORDER);
        capsule.setCornerRadius(theme::RADIUS);
        capsule.setFillColor(&theme::paper());
        capsule.setBorderColor(&theme::rim(theme::PAPER));
        capsule.setContentViewMargins(NSSize::ZERO);
        capsule.setFrameSize(NSSize::new(400.0, HEIGHT));
        self.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        capsule.addSubview(self);
        self.arrange();
        capsule
            .heightAnchor()
            .constraintEqualToConstant(HEIGHT)
            .setActive(true);
        // It takes all the width that the buttons leave.
        let width = capsule.widthAnchor();
        width
            .constraintGreaterThanOrEqualToConstant(160.0)
            .setActive(true);
        width
            .constraintLessThanOrEqualToConstant(10_000.0)
            .setActive(true);
        Retained::into_super(Retained::into_super(capsule))
    }

    fn capsule_rect(&self) -> NSRect {
        // SAFETY: the capsule holds the field.
        let capsule = unsafe { self.superview() }.expect("the address is in its capsule");
        let NSRect { origin, size } = self.convertRect_fromView(capsule.bounds(), Some(&capsule));
        NSRect::new(
            NSPoint::new(origin.x - BORDER, origin.y - BORDER),
            NSSize::new(size.width + 2.0 * BORDER, size.height + 2.0 * BORDER),
        )
    }
}

fn private_mark(mtm: MainThreadMarker) -> View {
    mark(symbol(14.0), &say!("address.private"), theme::PRIVATE, mtm)
}

fn asleep_mark(mtm: MainThreadMarker) -> View {
    mark(None, &say!("address.asleep"), theme::ACCENT, mtm)
}

fn own_mark(mtm: MainThreadMarker) -> View {
    mark(None, &say!("address.own"), theme::ACCENT, mtm)
}

fn unsafe_mark(mtm: MainThreadMarker) -> View {
    let sign = ns_string!("exclamationmark.triangle");
    let sign = NSImage::imageWithSystemSymbolName_accessibilityDescription(sign, None);
    let mark = mark(sign, &say!("address.not_safe"), theme::DANGER, mtm);
    mark.setToolTip(Some(&say!("address.not_safe_help")));
    mark
}

/// The name of the field already says it.
fn mark(
    sign: Option<Retained<NSImage>>,
    text: &NSString,
    ink: theme::Ink,
    mtm: MainThreadMarker,
) -> View {
    let text = theme::label(text, mtm);
    text.setFont(Some(&theme::medium(theme::BASE)));
    text.setTextColor(Some(&theme::color(ink)));
    text.setAccessibilityElement(false);
    let mark = NSStackView::new(mtm);
    mark.setSpacing(4.0);
    if let Some(sign) = sign {
        let sign = NSImageView::imageViewWithImage(&sign, mtm);
        sign.setContentTintColor(Some(&theme::color(ink)));
        sign.setAccessibilityElement(false);
        mark.addArrangedSubview(&sign);
    }
    mark.addArrangedSubview(&text);
    // As tall as the field, so that both texts sit on one line.
    mark.setFrameSize(NSSize::new(mark.fittingSize().width, TEXT_HEIGHT));
    Retained::into_super(mark)
}
