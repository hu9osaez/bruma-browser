//! Presses on the strip: a click, or a tab or a whole group that follows the pointer to another place.

use std::ptr;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, Message};
use objc2_app_kit::{NSEvent, NSEventMask};
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes, NSTimer};

use bruma_core::tabs::layout::{Drag, Item};

use crate::browser::command::Command;
use crate::strip::Strip;

/// A press that moves less than this is a click.
const STILL: f64 = 4.0;
/// So near to the end of a full strip, what a person drags makes it scroll.
const EDGE: f64 = 28.0;
/// The points of each step of that scroll, and the seconds between two.
const STEP: f64 = 7.0;
const STEP_TIME: f64 = 1.0 / 60.0;
const ESCAPE: u16 = 53;

pub struct Press {
    item: Item,
    /// Along the strip.
    from: f64,
    pointer: f64,
    /// From the start of the item to the pointer.
    grab: f64,
    /// `None` while it can still be a click.
    drag: Option<Drag>,
    /// It has to know when the person gives up, and the page has the focus.
    keys: Option<Retained<AnyObject>>,
    /// Only while the strip scrolls.
    timer: Option<Retained<NSTimer>>,
}

impl Press {
    pub fn drag(&self) -> Option<Drag> {
        self.drag.clone()
    }
}

impl Strip {
    /// What a person drags now.
    pub fn lifted(&self) -> Option<Item> {
        let press = self.ivars().press.borrow();
        let press = press.as_ref()?;
        press.drag.as_ref().map(|_| press.item)
    }

    /// What has the button of the mouse down on it, while it can still be a click.
    pub fn pressed(&self) -> Option<Item> {
        let press = self.ivars().press.borrow();
        let press = press.as_ref()?;
        press.drag.is_none().then_some(press.item)
    }

    /// A tab goes to the front with the press, and a chip waits to know what the press is. Returns false when there is none.
    pub fn press(&self, point: f64) -> bool {
        self.forget_press();
        let layout = self.layout_now();
        let Some(one) = layout.at(point, self.scroll()) else {
            return false;
        };
        self.ivars().press.replace(Some(Press {
            item: one.item,
            from: point,
            pointer: point,
            grab: point + self.scroll() - one.start,
            drag: None,
            keys: None,
            timer: None,
        }));
        if let Item::Tab(index) = one.item
            && index != self.shown().active
        {
            self.run(Command::SelectTab(index));
        } else {
            self.place(false);
        }
        true
    }

    pub fn follow(&self, point: f64) {
        let starts = {
            let mut press = self.ivars().press.borrow_mut();
            let Some(press) = press.as_mut() else {
                return;
            };
            press.pointer = point;
            if press.drag.is_none() && (point - press.from).abs() < STILL {
                return;
            }
            press.drag.is_none()
        };
        if starts {
            self.listen_to_escape();
        }
        self.drag_on();
        self.scroll_at_the_edge();
    }

    /// Returns false when nothing was pressed.
    pub fn release(&self) -> bool {
        let Some(press) = self.end_press() else {
            return false;
        };
        match (press.item, press.drag) {
            (Item::Tab(index), Some(drag)) => self.run(Command::MoveTab(index, drag.place)),
            (Item::Chip(id), Some(drag)) => self.run(Command::MoveGroup(id, drag.place.before)),
            (Item::Chip(id), None) => self.run(Command::ToggleGroup(id)),
            (Item::Tab(_), None) => return true,
        }
        // The place can be the one that it had.
        self.place(true);
        true
    }

    /// Everything goes back to its place.
    pub fn cancel_drag(&self) {
        self.end_press();
        self.place(true);
    }

    /// For when what was pressed is not where it was.
    pub fn forget_press(&self) {
        self.end_press();
    }

    fn end_press(&self) -> Option<Press> {
        let mut press = self.ivars().press.take()?;
        if let Some(timer) = press.timer.take() {
            timer.invalidate();
        }
        if let Some(keys) = press.keys.take() {
            // SAFETY: `listen_to_escape` got it from AppKit, and nobody else removes it.
            unsafe { NSEvent::removeMonitor(&keys) };
        }
        Some(press)
    }

    /// The pointer or the scroll changed.
    fn drag_on(&self) {
        let layout = self.layout_now();
        let has_new_place = {
            let mut press = self.ivars().press.borrow_mut();
            let Some(press) = press.as_mut() else {
                return;
            };
            let at = press.pointer + self.scroll() - press.grab;
            let drag = layout.drag(press.item, at);
            let place = |drag: &Option<Drag>| drag.as_ref().map(|drag| drag.place);
            let has_new_place = place(&drag) != place(&press.drag);
            press.drag = drag;
            has_new_place
        };
        self.place(has_new_place);
    }

    fn listen_to_escape(&self) {
        let strip = self.retain();
        let heard = RcBlock::new(move |event: ptr::NonNull<NSEvent>| {
            // SAFETY: AppKit passes a valid event.
            if unsafe { event.as_ref() }.keyCode() != ESCAPE {
                return event.as_ptr();
            }
            strip.cancel_drag();
            ptr::null_mut()
        });
        // SAFETY: the block returns the event or null.
        let keys = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &heard)
        };
        if let Some(press) = self.ivars().press.borrow_mut().as_mut() {
            press.keys = keys;
        }
    }

    /// Without a timer when there is nothing to scroll.
    fn scroll_at_the_edge(&self) {
        let seen = self.layout_now().seen;
        let step = {
            let press = self.ivars().press.borrow();
            let pointer = press.as_ref().map(|press| press.pointer);
            match pointer {
                Some(pointer) if pointer < EDGE => -STEP,
                Some(pointer) if pointer > seen - EDGE => STEP,
                _ => 0.0,
            }
        };
        let has_moved = step != 0.0 && self.scroll_by(step);
        if has_moved {
            self.drag_on();
        }
        let mut press = self.ivars().press.borrow_mut();
        let Some(press) = press.as_mut() else {
            return;
        };
        if !has_moved {
            if let Some(timer) = press.timer.take() {
                timer.invalidate();
            }
        } else if press.timer.is_none() {
            let strip = self.retain();
            let tick = RcBlock::new(move |_: ptr::NonNull<NSTimer>| strip.scroll_at_the_edge());
            // SAFETY: the block runs in this thread, and `end_press` stops the timer.
            unsafe {
                let timer = NSTimer::timerWithTimeInterval_repeats_block(STEP_TIME, true, &tick);
                NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
                press.timer = Some(timer);
            }
        }
    }
}
