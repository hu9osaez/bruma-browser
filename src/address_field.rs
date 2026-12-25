//! The text field with the address, inside a capsule.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRange, NSRect, NSSize, NSString, ns_string};

const HEIGHT: f64 = 32.0;
const TEXT_HEIGHT: f64 = 18.0;
const TEXT_INSET: f64 = 14.0;
/// What a view at the end takes.
const AT_END: NSSize = NSSize::new(30.0, 28.0);

define_class!(
    // SAFETY: NSTextField has no subclassing requirements, and `AddressField` does not implement `Drop`.
    #[unsafe(super(NSTextField))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<bool>]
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
            self.ivars().set(text.is_some_and(|text| !text.is_empty()));
            unsafe { msg_send![super(self), textView: editor, shouldChangeTextInRange: range, replacementString: text] }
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
        let field = Self::alloc(mtm).set_ivars(Cell::new(false));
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

    /// Whether the last change put something in, and not only took something away.
    pub fn has_grown(&self) -> bool {
        self.ivars().get()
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
            NSSize::new(400.0 - 2.0 * TEXT_INSET, TEXT_HEIGHT),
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

    /// Puts `views` after the text, inside the capsule, in the place of the ones that were there.
    pub fn show_at_end(&self, views: &[&NSView]) {
        // SAFETY: a plain getter.
        let content = unsafe { self.superview() }.expect("the address is in its capsule");
        let mut old = content.subviews().to_vec();
        old.retain(|view| !view.isEqual(Some(self)));
        if old.iter().map(|view| &**view).eq(views.iter().copied()) {
            return;
        }
        old.iter().for_each(|view| view.removeFromSuperview());
        let width = content.bounds().size.width;
        let mut left = width
            - if views.is_empty() { TEXT_INSET } else { 4.0 }
            - AT_END.width * views.len() as f64;
        self.setFrameSize(NSSize::new(left - TEXT_INSET, TEXT_HEIGHT));
        for view in views {
            view.setFrame(NSRect::new(
                NSPoint::new(left, (HEIGHT - AT_END.height) / 2.0),
                AT_END,
            ));
            view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
            content.addSubview(view);
            left += AT_END.width;
        }
    }

    fn capsule_rect(&self) -> NSRect {
        // SAFETY: a plain getter.
        let content = unsafe { self.superview() }.expect("the address is in its capsule");
        self.convertRect_fromView(content.bounds(), Some(&content))
    }
}
