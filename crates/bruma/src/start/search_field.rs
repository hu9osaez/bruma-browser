//! The big box of an empty tab, which goes where the person says or looks for it.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::address::Address;

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::ui::layout::activate;
use crate::ui::theme;

pub const HEIGHT: f64 = 44.0;
const INSET: f64 = 16.0;

pub struct Ivars {
    browser: Retained<Browser>,
}

define_class!(
    // SAFETY: NSTextField has no subclassing requirements, and `SearchField` does not implement `Drop`.
    #[unsafe(super(NSTextField))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct SearchField;

    impl SearchField {
        #[unsafe(method(becomeFirstResponder))]
        fn become_first(&self) -> bool {
            self.show_focus(true);
            unsafe { msg_send![super(self), becomeFirstResponder] }
        }

        #[unsafe(method(textDidEndEditing:))]
        fn end_editing(&self, notification: &NSNotification) {
            let _: () = unsafe { msg_send![super(self), textDidEndEditing: notification] };
            if self.currentEditor().is_none() {
                self.show_focus(false);
            }
        }

        #[unsafe(method(go:))]
        fn go(&self, _sender: &AnyObject) {
            if let Some(address) = Address::from_typed(&self.stringValue().to_string()) {
                self.ivars().browser.run_from_window(Command::Go(address));
            }
        }

        #[unsafe(method(focusRingMaskBounds))]
        fn focus_ring_bounds(&self) -> NSRect {
            self.box_rect()
        }

        #[unsafe(method(drawFocusRingMask))]
        fn draw_focus_ring(&self) {
            let radius = HEIGHT / 2.0;
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(self.box_rect(), radius, radius).fill();
        }
    }
);

define_class!(
    /// All of it is the field, for the mouse.
    // SAFETY: NSBox has no subclassing requirements, and `SearchBox` does not implement `Drop`.
    #[unsafe(super(NSBox))]
    #[thread_kind = MainThreadOnly]
    pub struct SearchBox;

    impl SearchBox {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            let views = self.subviews().to_vec();
            let field = views.iter().find_map(|view| view.downcast_ref::<SearchField>());
            if let Some(field) = field {
                field.edit();
            }
        }

        #[unsafe(method(resetCursorRects))]
        fn text_cursor(&self) {
            self.addCursorRect_cursor(self.bounds(), &NSCursor::IBeamCursor());
        }
    }
);

impl SearchField {
    /// In its box, which is what goes in the page.
    pub fn new(browser: &Browser) -> (Retained<Self>, Retained<SearchBox>) {
        let mtm = browser.mtm();
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
        });
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        this.setBezeled(false);
        this.setDrawsBackground(false);
        this.setFont(Some(&NSFont::systemFontOfSize(theme::SECTION)));
        this.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        this.setUsesSingleLineMode(true);
        this.setTextColor(Some(&theme::text()));
        this.setFocusRingType(NSFocusRingType::None);
        this.setAutomaticTextCompletionEnabled(false);
        if let Some(cell) = this.cell() {
            // Only Return goes there, and not a click somewhere else.
            cell.setSendsActionOnEndEditing(false);
        }
        // SAFETY: `SearchField` implements the action.
        unsafe {
            this.setTarget(Some(&this));
            this.setAction(Some(sel!(go:)));
        }
        this.refresh();
        let own = this.boxed();
        (this, own)
    }

    fn show_focus(&self, has_focus: bool) {
        // SAFETY: the box holds the field while it is in a window.
        let own = unsafe { self.superview() }.and_then(|view| view.downcast::<NSBox>().ok());
        if let Some(own) = own {
            own.setBorderWidth(if has_focus { 2.0 } else { 1.0 });
            own.setBorderColor(&theme::color(if has_focus {
                theme::ACCENT
            } else {
                theme::EDGE
            }));
        }
    }

    fn boxed(&self) -> Retained<SearchBox> {
        let mtm = self.mtm();
        // SAFETY: the signature of NSView's designated initializer.
        let own: Retained<SearchBox> =
            unsafe { msg_send![SearchBox::alloc(mtm), initWithFrame: NSRect::ZERO] };
        own.setBoxType(NSBoxType::Custom);
        own.setCornerRadius(8.0);
        own.setBorderWidth(1.0);
        own.setBorderColor(&theme::color(theme::EDGE));
        own.setFillColor(&theme::color(theme::PAPER));
        own.setContentViewMargins(NSSize::ZERO);
        let glass = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            ns_string!("magnifyingglass"),
            None,
        );
        let glass = NSImageView::imageViewWithImage(&glass.unwrap_or_default(), mtm);
        glass.setContentTintColor(Some(&theme::second()));
        glass.setAccessibilityElement(false);
        for view in [&*glass as &NSView, self] {
            view.setTranslatesAutoresizingMaskIntoConstraints(false);
            own.addSubview(view);
            let middle = view.centerYAnchor();
            activate(&[middle.constraintEqualToAnchor(&own.centerYAnchor())]);
        }
        activate(&[
            own.heightAnchor().constraintEqualToConstant(HEIGHT),
            glass
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&own.leadingAnchor(), INSET),
            glass.widthAnchor().constraintEqualToConstant(18.0),
            self.leadingAnchor()
                .constraintEqualToAnchor_constant(&glass.trailingAnchor(), 8.0),
            self.trailingAnchor()
                .constraintEqualToAnchor_constant(&own.trailingAnchor(), -INSET),
        ]);
        own
    }

    pub fn refresh(&self) {
        let engine = self.ivars().browser.settings().now().search.engine;
        let hint = t!("start.search", engine = engine.title());
        let hint = NSString::from_str(&hint);
        self.setPlaceholderString(Some(&hint));
        self.setAccessibilityLabel(Some(&hint));
    }

    /// With everything that it has selected.
    pub fn clear(&self) {
        self.setStringValue(ns_string!(""));
    }

    pub fn edit(&self) {
        // SAFETY: it takes any sender.
        unsafe { self.selectText(None) };
    }

    fn box_rect(&self) -> NSRect {
        // SAFETY: the box holds the field while it is in a window.
        match unsafe { self.superview() } {
            Some(own) => self.convertRect_fromView(own.bounds(), Some(&own)),
            None => self.bounds(),
        }
    }
}
