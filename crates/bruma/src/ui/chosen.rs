//! The rows of the lists, whose texts change their color while they are chosen.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
};
use objc2_app_kit::*;
use objc2_foundation::*;

use super::theme;

type Painted = (Retained<NSView>, Option<Retained<NSColor>>);

/// The views of a chosen row that changed their color, with the one that they had.
#[derive(Default)]
pub struct Inverted(RefCell<Vec<Painted>>);

impl Inverted {
    /// AppKit only turns the text of a chosen row white, which nobody could read over the light accent of a dark window.
    pub fn set(&self, row: &NSView, is_chosen: bool) {
        if is_chosen {
            self.walk(row);
        } else {
            for (view, old) in self.0.take() {
                paint(&view, old.as_deref());
            }
        }
    }

    fn walk(&self, view: &NSView) {
        for view in view.subviews() {
            let is_known = self.0.borrow().iter().any(|(known, _)| *known == view);
            if let (Some(old), false) = (paint_of(&view), is_known) {
                paint(&view, Some(&theme::on_accent()));
                self.0.borrow_mut().push((view.retain(), old));
            }
            self.walk(&view);
        }
    }
}

fn paint_of(view: &NSView) -> Option<Option<Retained<NSColor>>> {
    if let Some(text) = view.downcast_ref::<NSTextField>() {
        return Some(text.textColor());
    }
    if let Some(image) = view.downcast_ref::<NSImageView>() {
        return Some(image.contentTintColor());
    }
    let button = view.downcast_ref::<NSButton>()?;
    (button.imagePosition() == NSCellImagePosition::ImageOnly).then(|| button.contentTintColor())
}

fn paint(view: &NSView, color: Option<&NSColor>) {
    if let Some(text) = view.downcast_ref::<NSTextField>() {
        text.setTextColor(color);
    } else if let Some(image) = view.downcast_ref::<NSImageView>() {
        image.setContentTintColor(color);
    } else if let Some(button) = view.downcast_ref::<NSButton>() {
        button.setContentTintColor(color);
    }
}

define_class!(
    /// A text of a row that a person can change. While they write it is over the paper of the field, and not over the row.
    // SAFETY: NSTextField has no subclassing requirements, and `Editable` does not implement `Drop`.
    #[unsafe(super(NSTextField))]
    #[thread_kind = MainThreadOnly]
    pub struct Editable;

    impl Editable {
        #[unsafe(method(becomeFirstResponder))]
        fn starts(&self) -> bool {
            self.setTextColor(Some(&theme::text()));
            unsafe { msg_send![super(self), becomeFirstResponder] }
        }

        #[unsafe(method(textDidEndEditing:))]
        fn ends(&self, notification: &NSNotification) {
            let _: () = unsafe { msg_send![super(self), textDidEndEditing: notification] };
            self.leave_paper();
        }

        /// Escape, which does not say that the editing ended.
        #[unsafe(method(abortEditing))]
        fn aborts(&self) -> bool {
            let was_editing = unsafe { msg_send![super(self), abortEditing] };
            if was_editing {
                self.leave_paper();
            }
            was_editing
        }
    }
);

impl Editable {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let new = Self::alloc(mtm).set_ivars(());
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(new), initWithFrame: NSRect::ZERO] };
        this.setBezeled(false);
        this.setDrawsBackground(false);
        this.setEditable(false);
        this.setTextColor(Some(&theme::text()));
        this
    }

    fn leave_paper(&self) {
        if self.is_in_chosen_row() {
            self.setTextColor(Some(&theme::on_accent()));
        }
    }

    fn is_in_chosen_row(&self) -> bool {
        // SAFETY: the views of a window outlive this walk.
        let mut view = unsafe { self.superview() };
        while let Some(this) = view {
            if let Some(row) = this.downcast_ref::<NSTableRowView>() {
                return row.isSelected();
            }
            // SAFETY: as above.
            view = unsafe { this.superview() };
        }
        false
    }
}

#[derive(Default)]
pub struct RowIvars {
    inverted: Inverted,
    hovered: Cell<bool>,
}

define_class!(
    /// AppKit would draw the selection square, and in gray because the field is what has the keyboard.
    // SAFETY: NSTableRowView has no subclassing requirements, and `Row` does not implement `Drop`.
    #[unsafe(super(NSTableRowView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RowIvars]
    pub struct Row;

    impl Row {
        #[unsafe(method(setSelected:))]
        fn select(&self, selected: bool) {
            let _: () = unsafe { msg_send![super(self), setSelected: selected] };
            self.ivars().inverted.set(self, selected);
        }

        #[unsafe(method(didAddSubview:))]
        fn added(&self, view: &NSView) {
            let _: () = unsafe { msg_send![super(self), didAddSubview: view] };
            self.ivars().inverted.set(self, self.isSelected());
        }

        /// A cell that goes to another row takes its own colors.
        #[unsafe(method(willRemoveSubview:))]
        fn leaves(&self, view: &NSView) {
            // AppKit also calls this from `dealloc`, when the ivars are gone. A row with a superview is alive.
            if unsafe { self.superview() }.is_some() {
                self.ivars().inverted.set(self, false);
            }
            let _: () = unsafe { msg_send![super(self), willRemoveSubview: view] };
        }

        #[unsafe(method(viewWillMoveToSuperview:))]
        fn moves(&self, to: Option<&NSView>) {
            if to.is_none() {
                self.ivars().inverted.set(self, false);
            }
            let _: () = unsafe { msg_send![super(self), viewWillMoveToSuperview: to] };
        }

        #[unsafe(method(mouseEntered:))]
        fn entered(&self, _event: &NSEvent) {
            self.hover(true);
        }

        #[unsafe(method(mouseExited:))]
        fn exited(&self, _event: &NSEvent) {
            self.hover(false);
        }

        #[unsafe(method(drawBackgroundInRect:))]
        fn draw_background(&self, _dirty: NSRect) {
            if self.ivars().hovered.get() && !self.isSelected() {
                self.fill(theme::VEIL);
            }
        }

        #[unsafe(method(interiorBackgroundStyle))]
        fn style_of_text(&self) -> NSBackgroundStyle {
            NSBackgroundStyle::Normal
        }

        #[unsafe(method(isEmphasized))]
        fn is_emphasized(&self) -> bool {
            true
        }

        #[unsafe(method(drawSelectionInRect:))]
        fn draw_selection(&self, _dirty: NSRect) {
            self.fill(theme::ACCENT);
        }
    }
);

impl Row {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let new = Self::alloc(mtm).set_ivars(RowIvars::default());
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(new), initWithFrame: NSRect::ZERO] };
        // The window of the suggestions never has the keyboard.
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the row has the area, which does not own it, and there is no other information.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(&this),
                None,
            )
        };
        this.addTrackingArea(&area);
        this
    }

    fn hover(&self, is_over: bool) {
        self.ivars().hovered.set(is_over);
        NSView::setNeedsDisplay(self, true);
    }

    fn fill(&self, ink: theme::Ink) {
        theme::color(ink).set();
        let round = theme::RADIUS;
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(self.bounds(), round, round).fill();
    }
}
