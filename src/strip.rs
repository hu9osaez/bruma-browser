//! The row of tabs next to the buttons of the window. It knows titles and positions, nothing about pages.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::{
    NSInteger, NSNumber, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, ns_string,
};

const HEIGHT: f64 = 40.0;
const MARGIN: f64 = 8.0;
const TAB_HEIGHT: f64 = 26.0;
const CLOSE_SIZE: f64 = 18.0;
const CLOSE_INSET: f64 = 4.0;
/// Narrower tabs keep their room for the title: only the active one shows its close button.
const ROOM_FOR_CLOSE: f64 = 90.0;
/// Fainter than the other tabs, and still stronger than a disabled control.
const ASLEEP_ALPHA: f64 = 0.75;

pub struct Title {
    pub text: Retained<NSString>,
    pub asleep: bool,
}

/// The views of the tab at one position. They are reused for whatever tab is there.
#[derive(Clone)]
struct Tab {
    title: Retained<NSButton>,
    close: Retained<NSButton>,
}

#[derive(Default)]
pub struct Ivars {
    tabs: RefCell<Vec<Tab>>,
    active: Cell<usize>,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements, and `Strip` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Strip;

    unsafe impl NSObjectProtocol for Strip {}

    impl Strip {
        #[unsafe(method(layout))]
        fn layout(&self) {
            let _: () = unsafe { msg_send![super(self), layout] };
            self.place_tabs();
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, _dirty: NSRect) {
            self.draw_track();
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn moves_window(&self) -> bool {
            false
        }

        /// The few points of a tab that neither of its buttons covers.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if let Some(tab) = self.tab_at(event) {
                press(&tab.title);
            }
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            if event.buttonNumber() == 2 && let Some(tab) = self.tab_at(event) {
                press(&tab.close);
            }
        }
    }
);

fn press(button: &NSButton) {
    // SAFETY: the action and the target are the ones the button was created with.
    unsafe { button.sendAction_to(button.action(), button.target().as_deref()) };
}

impl Strip {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(0.0, HEIGHT));
        // SAFETY: the signature of NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        // SAFETY: a role that AppKit defines.
        this.setAccessibilityRole(Some(unsafe { NSAccessibilityTabGroupRole }));
        this.setAccessibilityLabel(Some(ns_string!("Pestañas")));
        this.setAccessibilityElement(true);
        this
    }

    /// Shows one tab per title. Their buttons send `selectTab:` and `closeTab:` to `target`, with the position as tag.
    pub fn show(&self, titles: &[Title], active: usize, target: &AnyObject) {
        let mut tabs = self.ivars().tabs.take();
        for tab in tabs.drain(titles.len().min(tabs.len())..) {
            tab.title.removeFromSuperview();
            tab.close.removeFromSuperview();
        }
        for index in tabs.len()..titles.len() {
            tabs.push(self.add_tab(index as NSInteger, target));
        }
        for (index, (tab, title)) in tabs.iter().zip(titles).enumerate() {
            let explained = if title.asleep {
                let title = &title.text;
                NSString::from_str(&format!("{title} (dormida para ahorrar memoria)"))
            } else {
                title.text.clone()
            };
            if tab.title.title() != title.text || tab.title.toolTip().as_ref() != Some(&explained) {
                tab.title.setTitle(&title.text);
                tab.title.setToolTip(Some(&explained));
                tab.title.setAccessibilityLabel(Some(&explained));
            }
            let is_active = index == active;
            let color = if is_active {
                NSColor::labelColor()
            } else {
                NSColor::secondaryLabelColor()
            };
            tab.title.setContentTintColor(Some(&color));
            tab.title
                .setAlphaValue(if title.asleep { ASLEEP_ALPHA } else { 1.0 });
            // SAFETY: assistive apps expect a number as the value of a tab.
            unsafe {
                tab.title
                    .setAccessibilityValue(Some(&NSNumber::new_bool(is_active)))
            };
        }
        self.ivars().tabs.replace(tabs);
        self.ivars().active.set(active);
        self.setNeedsLayout(true);
        self.setNeedsDisplay(true);
    }

    fn add_tab(&self, tag: NSInteger, target: &AnyObject) -> Tab {
        let mtm = self.mtm();
        // SAFETY: the target implements both actions.
        let title = unsafe {
            NSButton::buttonWithTitle_target_action(
                ns_string!(""),
                Some(target),
                Some(sel!(selectTab:)),
                mtm,
            )
        };
        title.setBordered(false);
        title.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        title.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::smallSystemFontSize(),
        )));
        title.sendActionOn(NSEventMask::LeftMouseDown);
        title.setTag(tag);
        // SAFETY: a role and a subrole that AppKit defines.
        title.setAccessibilityRole(Some(unsafe { NSAccessibilityRadioButtonRole }));
        title.setAccessibilitySubrole(Some(unsafe { NSAccessibilityTabButtonSubrole }));

        let label = ns_string!("Cerrar pestaña");
        let cross = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            ns_string!("xmark"),
            Some(label),
        )
        .expect("a system symbol");
        // SAFETY: the target implements both actions.
        let close = unsafe {
            NSButton::buttonWithImage_target_action(
                &cross,
                Some(target),
                Some(sel!(closeTab:)),
                mtm,
            )
        };
        close.setBordered(false);
        close.setSymbolConfiguration(Some(
            &NSImageSymbolConfiguration::configurationWithPointSize_weight(9.0, unsafe {
                NSFontWeightSemibold
            }),
        ));
        close.setToolTip(Some(label));
        close.setTag(tag);

        self.addSubview(&title);
        self.addSubview(&close);
        Tab { title, close }
    }

    fn track(&self) -> NSRect {
        let bounds = self.bounds().size;
        NSRect::new(
            NSPoint::new(MARGIN, (HEIGHT - TAB_HEIGHT) / 2.0),
            NSSize::new(bounds.width - 2.0 * MARGIN, TAB_HEIGHT),
        )
    }

    fn tab_rect(&self, index: usize) -> NSRect {
        let mut rect = self.track();
        rect.size.width /= self.ivars().tabs.borrow().len() as f64;
        rect.origin.x += rect.size.width * index as f64;
        rect
    }

    fn tab_at(&self, event: &NSEvent) -> Option<Tab> {
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        let position = (point.x - MARGIN) / self.tab_rect(0).size.width;
        let tabs = self.ivars().tabs.borrow();
        if position < 0.0 {
            None
        } else {
            tabs.get(position as usize).cloned()
        }
    }

    fn place_tabs(&self) {
        let tabs = self.ivars().tabs.borrow().clone();
        for (index, tab) in tabs.iter().enumerate() {
            let mut rect = self.tab_rect(index);
            let closable = rect.size.width >= ROOM_FOR_CLOSE || index == self.ivars().active.get();
            tab.close.setHidden(!closable);
            tab.close.setFrame(NSRect::new(
                NSPoint::new(
                    rect.origin.x + CLOSE_INSET,
                    rect.origin.y + (TAB_HEIGHT - CLOSE_SIZE) / 2.0,
                ),
                NSSize::new(CLOSE_SIZE, CLOSE_SIZE),
            ));
            let left = if closable {
                CLOSE_INSET + CLOSE_SIZE
            } else {
                CLOSE_INSET
            };
            rect.origin.x += left;
            rect.size.width -= left + CLOSE_INSET;
            tab.title.setFrame(rect);
        }
    }

    fn draw_track(&self) {
        let fill = |rect, color: &NSColor| {
            color.setFill();
            let radius = TAB_HEIGHT / 2.0;
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius).fill();
        };
        fill(self.track(), &NSColor::secondarySystemFillColor());
        let active = self.ivars().active.get();
        fill(self.tab_rect(active), &NSColor::controlColor());
        NSColor::separatorColor().setFill();
        for index in 1..self.ivars().tabs.borrow().len() {
            if index != active && index != active + 1 {
                let x = self.tab_rect(index).origin.x;
                NSBezierPath::fillRect(NSRect::new(
                    NSPoint::new(x, self.track().origin.y + 6.0),
                    NSSize::new(1.0, TAB_HEIGHT - 12.0),
                ));
            }
        }
    }
}
