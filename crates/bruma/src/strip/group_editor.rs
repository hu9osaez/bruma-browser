//! The name and the color of a group, in a popover under its chip. What a person does there is done at once.

use std::borrow::Cow;
use std::cell::{Cell, OnceCell};

use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;

use bruma_core::tabs::{Color, Group, GroupId};

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::strip::cell::chip_color;
use crate::window::bar::{closes_with, open_under};

const EDGE: f64 = 14.0;
const FIELD: f64 = 24.0;
const SWATCH: f64 = 24.0;
const GAP: f64 = 4.0;

pub struct Ivars {
    browser: Retained<Browser>,
    popover: Retained<NSPopover>,
    field: Retained<NSTextField>,
    /// In the order of `Color::ALL`, and their tags are their positions.
    swatches: OnceCell<Vec<Retained<Swatch>>>,
    group: Cell<Option<GroupId>>,
}

pub struct SwatchIvars {
    color: Color,
}

define_class!(
    /// A round button with a color. The one that is on has a ring.
    // SAFETY: NSButton has no subclassing requirements, and `Swatch` does not implement `Drop`.
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    #[ivars = SwatchIvars]
    struct Swatch;

    impl Swatch {
        #[unsafe(method(drawRect:))]
        fn draw(&self, _dirty: NSRect) {
            chip_color(self.ivars().color).set();
            let inside = |inset| {
                let side = SWATCH - 2.0 * inset;
                let rect = NSRect::new(NSPoint::new(inset, inset), NSSize::new(side, side));
                NSBezierPath::bezierPathWithOvalInRect(rect)
            };
            inside(5.0).fill();
            if self.state() == NSControlStateValueOn {
                let ring = inside(2.0);
                ring.setLineWidth(2.0);
                ring.stroke();
            }
        }
    }
);

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `GroupEditor` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct GroupEditor;

    unsafe impl NSObjectProtocol for GroupEditor {}

    unsafe impl NSControlTextEditingDelegate for GroupEditor {
        #[unsafe(method(controlTextDidChange:))]
        fn text_changed(&self, _notification: &NSNotification) {
            let name = self.ivars().field.stringValue().to_string();
            self.change(|id| Command::NameGroup(id, name));
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn key(&self, _control: &NSControl, _editor: &NSTextView, action: Sel) -> bool {
            let ends = action == sel!(insertNewline:) || action == sel!(cancelOperation:);
            if ends {
                self.ivars().popover.close();
            }
            ends
        }
    }

    unsafe impl NSTextFieldDelegate for GroupEditor {}

    impl GroupEditor {
        #[unsafe(method(paint:))]
        fn paint(&self, swatch: &NSButton) {
            let (color, _) = Color::ALL[swatch.tag() as usize];
            self.change(|id| Command::PaintGroup(id, color));
        }
    }
);

impl GroupEditor {
    pub fn new(browser: &Browser) -> Retained<Self> {
        let mtm = browser.mtm();
        let this = Self::alloc(mtm).set_ivars(Ivars {
            browser: browser.retain(),
            popover: NSPopover::new(mtm),
            field: NSTextField::new(mtm),
            swatches: OnceCell::new(),
            group: Cell::new(None),
        });
        // SAFETY: the signature of NSObject's initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.fill();
        this
    }

    fn fill(&self) {
        let iv = self.ivars();
        let mtm = self.mtm();
        let count = Color::ALL.len() as f64;
        let width = count * SWATCH + (count - 1.0) * GAP;
        // The popover lets through what is behind it, and over a white page nobody could read white text.
        let content = NSBox::new(mtm);
        content.setBoxType(NSBoxType::Custom);
        content.setBorderWidth(0.0);
        content.setContentViewMargins(NSSize::ZERO);
        content.setFillColor(&NSColor::windowBackgroundColor());
        let height = 3.0 * EDGE + FIELD + SWATCH;
        content.setFrameSize(NSSize::new(width + 2.0 * EDGE, height));

        let label = say!("strip.group_name");
        iv.field.setPlaceholderString(Some(&label));
        iv.field.setAccessibilityLabel(Some(&label));
        iv.field.setFrame(NSRect::new(
            NSPoint::new(EDGE, 2.0 * EDGE + SWATCH),
            NSSize::new(width, FIELD),
        ));
        // SAFETY: both last as long as the app.
        unsafe { iv.field.setDelegate(Some(ProtocolObject::from_ref(self))) };
        content.addSubview(&iv.field);

        let swatches = Color::ALL.iter().enumerate().map(|(index, (color, _))| {
            let swatch = Swatch::alloc(mtm).set_ivars(SwatchIvars { color: *color });
            // SAFETY: the signature of NSView's initializer. `GroupEditor` implements the action.
            let swatch: Retained<Swatch> = unsafe {
                let swatch: Retained<Swatch> = msg_send![super(swatch), init];
                swatch.setTarget(Some(self));
                swatch.setAction(Some(sel!(paint:)));
                swatch
            };
            swatch.setButtonType(NSButtonType::Radio);
            swatch.setTag(index as NSInteger);
            let label = NSString::from_str(&name_of(*color));
            swatch.setToolTip(Some(&label));
            swatch.setAccessibilityLabel(Some(&label));
            swatch.setFrame(NSRect::new(
                NSPoint::new(EDGE + index as f64 * (SWATCH + GAP), EDGE),
                NSSize::new(SWATCH, SWATCH),
            ));
            content.addSubview(&swatch);
            swatch
        });
        let _ = iv.swatches.set(swatches.collect());

        let controller = NSViewController::new(mtm);
        controller.setView(&content);
        iv.popover.setContentViewController(Some(&controller));
        iv.popover.setBehavior(closes_with(&iv.browser));
    }

    pub fn open(&self, group: &Group, chip: &NSView) {
        let iv = self.ivars();
        iv.group.set(Some(group.id));
        iv.field
            .setStringValue(&NSString::from_str(&group.look.name));
        self.mark(group.look.color);
        if iv.browser.is_automated() {
            iv.browser.window().orderFrontRegardless();
        }
        open_under(&iv.popover, chip);
        // SAFETY: the action takes any sender.
        unsafe { iv.field.selectText(None) };
    }

    /// The groups are these now. Without its own the popover has nothing to change.
    pub fn follow(&self, groups: &[Group]) {
        let own = self.ivars().group.get();
        match groups.iter().find(|group| Some(group.id) == own) {
            Some(group) => self.mark(group.look.color),
            None => self.ivars().popover.close(),
        }
    }

    /// The name while the popover is open.
    pub fn name(&self) -> Option<String> {
        let iv = self.ivars();
        let is_open = iv.popover.isShown();
        is_open.then(|| iv.field.stringValue().to_string())
    }

    fn mark(&self, color: Color) {
        let swatches = self.ivars().swatches.get().into_iter().flatten();
        for (swatch, (own, _)) in swatches.zip(Color::ALL) {
            swatch.setState(if own == color {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            NSView::setNeedsDisplay(swatch, true);
        }
    }

    fn change(&self, command: impl FnOnce(GroupId) -> Command) {
        let iv = self.ivars();
        if let Some(id) = iv.group.get() {
            iv.browser.run_from_window(command(id));
        }
    }
}

fn name_of(color: Color) -> Cow<'static, str> {
    match color {
        Color::Grey => t!("strip.gray"),
        Color::Blue => t!("strip.blue"),
        Color::Red => t!("strip.red"),
        Color::Yellow => t!("strip.yellow"),
        Color::Green => t!("strip.green"),
        Color::Pink => t!("strip.pink"),
        Color::Purple => t!("strip.purple"),
        Color::Cyan => t!("strip.cyan"),
        Color::Orange => t!("strip.orange"),
    }
}
