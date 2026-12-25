//! The text field with the address, inside a capsule.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::{NSPoint, NSRange, NSRect, NSSize, NSString, NSUInteger, ns_string};

use crate::command::Command;
use crate::menu;

use crate::private_notice::symbol;

const HEIGHT: f64 = 32.0;
const TEXT_HEIGHT: f64 = 18.0;
const TEXT_INSET: f64 = 14.0;
/// What the text leaves free at the end of the capsule, for the star.
pub const END: f64 = 24.0;
/// The tag of the label of `warn`.
const WARNING: isize = 1;
const MARK_SPACE: f64 = 8.0;

#[derive(Default)]
pub struct Ivars {
    has_grown: Cell<bool>,
    /// Before the text, only while a private tab is in front.
    mark: RefCell<Option<Retained<NSView>>>,
}

define_class!(
    // SAFETY: NSTextField has no subclassing requirements, and `AddressField` does not implement `Drop`.
    #[unsafe(super(NSTextField))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct AddressField;

    impl AddressField {
        /// The first click selects the whole address, ready to be replaced.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let was_editing = self.currentEditor().is_some();
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
            let nothing_selected = |editor: Retained<NSText>| editor.selectedRange().length == 0;
            if !was_editing && self.currentEditor().is_some_and(nothing_selected) {
                unsafe { self.selectText(None) };
            }
        }

        /// AppKit asks before every change, whatever makes it: a key, a menu or a drop.
        #[unsafe(method(textView:shouldChangeTextInRange:replacementString:))]
        fn should_change(&self, editor: &NSTextView, range: NSRange, text: Option<&NSString>) -> bool {
            self.ivars().has_grown.set(text.is_some_and(|text| !text.is_empty()));
            unsafe { msg_send![super(self), textView: editor, shouldChangeTextInRange: range, replacementString: text] }
        }

        /// The one of any text, with what only makes sense for an address.
        #[unsafe(method_id(textView:menu:forEvent:atIndex:))]
        fn menu(&self, _editor: &NSTextView, menu: &NSMenu, _event: &NSEvent, _index: NSUInteger) -> Option<Retained<NSMenu>> {
            self.add_to(menu);
            Some(menu.retain())
        }

        #[unsafe(method(focusRingMaskBounds))]
        fn focus_ring_bounds(&self) -> NSRect {
            self.capsule_rect()
        }

        #[unsafe(method(drawFocusRingMask))]
        fn draw_focus_ring(&self) {
            let radius = HEIGHT / 2.0;
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(self.capsule_rect(), radius, radius).fill();
        }
    }
);

impl AddressField {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: the signature of NSView's designated initializer.
        let field = Self::alloc(mtm).set_ivars(Ivars::default());
        let field: Retained<Self> = unsafe { msg_send![super(field), initWithFrame: NSRect::ZERO] };
        field.setPlaceholderString(Some(ns_string!("Busca o escribe una dirección")));
        field.setAccessibilityLabel(Some(ns_string!("Dirección")));
        field.setBezeled(false);
        field.setDrawsBackground(false);
        field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        field.setUsesSingleLineMode(true);
        field.setAutomaticTextCompletionEnabled(false);
        field
    }

    /// After the item that pastes.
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

    /// Says before the address that the tab in front is private.
    pub fn set_private(&self, private: bool) {
        let mark = &self.ivars().mark;
        let has_mark = mark.borrow().is_some();
        let Some(capsule) = (unsafe { self.superview() }).filter(|_| has_mark != private) else {
            return;
        };
        let start = if private {
            let new = private_mark(self.mtm());
            let size = new.fittingSize();
            let top = ((HEIGHT - size.height) / 2.0).round();
            new.setFrame(NSRect::new(NSPoint::new(TEXT_INSET, top), size));
            capsule.addSubview(&new);
            mark.replace(Some(new));
            TEXT_INSET + size.width.ceil() + MARK_SPACE
        } else {
            let old = mark.take();
            old.inspect(|old| old.removeFromSuperview());
            TEXT_INSET
        };
        let mut frame = self.frame();
        frame.size.width += frame.origin.x - start;
        frame.origin.x = start;
        self.setFrame(frame);
        self.setAccessibilityLabel(Some(if private {
            ns_string!("Dirección, pestaña privada")
        } else {
            ns_string!("Dirección")
        }));
        self.noteFocusRingMaskChanged();
    }

    /// Says before the address that what the page shows can be from somebody else.
    pub fn warn(&self, is_unsafe: bool) {
        // SAFETY: the capsule holds the field.
        let Some(capsule) = (unsafe { self.superview() }) else {
            return;
        };
        let views = capsule.subviews();
        let old = views.iter().find(|view| view.tag() == WARNING);
        if old.is_some() == is_unsafe {
            return;
        }
        let mut start = TEXT_INSET;
        if let Some(old) = old {
            old.removeFromSuperview();
        } else {
            let label = NSTextField::labelWithString(ns_string!("No es segura"), self.mtm());
            label.setTag(WARNING);
            label.setTextColor(Some(&NSColor::systemRedColor()));
            label.setToolTip(Some(ns_string!(
                "Entraste aunque su certificado no es de confianza. Alguien podría leer lo que escribas."
            )));
            label.sizeToFit();
            let mut own = label.frame();
            // In the box of the address, so that both sit on one line.
            own.origin = NSPoint::new(TEXT_INSET, self.frame().origin.y);
            own.size.height = self.frame().size.height;
            label.setFrame(own);
            capsule.addSubview(&label);
            start += own.size.width + 6.0;
        }
        let mut own = self.frame();
        own.size.width = capsule.bounds().size.width - start - TEXT_INSET;
        own.origin.x = start;
        self.setFrame(own);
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
            None => unsafe { self.selectText(None) },
        }
    }

    /// Puts the field in the view that goes next to the buttons.
    pub fn capsule(&self) -> Retained<NSView> {
        let capsule = NSBox::new(self.mtm());
        capsule.setBoxType(NSBoxType::Custom);
        capsule.setBorderWidth(0.0);
        capsule.setCornerRadius(HEIGHT / 2.0);
        capsule.setFillColor(&NSColor::quaternarySystemFillColor());
        capsule.setContentViewMargins(NSSize::ZERO);
        capsule.setFrameSize(NSSize::new(400.0, HEIGHT));
        self.setFrame(NSRect::new(
            NSPoint::new(TEXT_INSET, (HEIGHT - TEXT_HEIGHT) / 2.0),
            NSSize::new(400.0 - TEXT_INSET - END - 6.0, TEXT_HEIGHT),
        ));
        self.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        capsule.addSubview(self);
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
        Retained::into_super(capsule)
    }

    fn capsule_rect(&self) -> NSRect {
        // SAFETY: the capsule holds the field.
        let capsule = unsafe { self.superview() }.expect("the address is in its capsule");
        self.convertRect_fromView(capsule.bounds(), Some(&capsule))
    }
}

fn private_mark(mtm: MainThreadMarker) -> Retained<NSView> {
    let text = NSTextField::labelWithString(ns_string!("Privada"), mtm);
    text.setFont(Some(&NSFont::boldSystemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    text.setTextColor(Some(&NSColor::systemIndigoColor()));
    // The label of the field already says it.
    text.setAccessibilityElement(false);
    let mark = NSStackView::new(mtm);
    mark.setSpacing(4.0);
    if let Some(image) = symbol(12.0) {
        let image = NSImageView::imageViewWithImage(&image, mtm);
        image.setAccessibilityElement(false);
        mark.addArrangedSubview(&image);
    }
    mark.addArrangedSubview(&text);
    Retained::into_super(mark)
}
