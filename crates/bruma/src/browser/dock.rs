//! How far the downloads are, on the icon of Bruma in the Dock. While nothing downloads the icon is the one of macOS, and
//! there is no timer and no view.

use std::cell::{Cell, RefCell};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSBezierPath, NSColor, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSTimer};

use crate::browser::Browser;

/// Seconds between two looks at the downloads, which do not say when they grow.
const REFRESH_EVERY: f64 = 1.0;

/// What the icon says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub running: usize,
    /// In percent. `None` when a server does not say how much there is.
    pub percent: Option<u8>,
}

#[derive(Default)]
pub struct Dock {
    shown: Cell<Option<Shown>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
}

impl Dock {
    pub fn shown(&self) -> Option<Shown> {
        self.shown.get()
    }
}

/// `running` has what arrived of each download and what there is in total. `None` without any.
fn sum(running: &[(u64, Option<u64>)]) -> Option<Shown> {
    let received: u128 = running
        .iter()
        .map(|(received, _)| u128::from(*received))
        .sum();
    let totals = running.iter().map(|(_, total)| total.map(u128::from));
    let total: Option<u128> = totals.sum();
    let percent = |total| (received * 100).checked_div(total);
    (!running.is_empty()).then(|| Shown {
        running: running.len(),
        percent: total
            .and_then(percent)
            .map(|percent| percent.min(100) as u8),
    })
}

define_class!(
    /// The icon with a bar over it.
    // SAFETY: NSView has no subclassing requirements, and `Icon` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = u8]
    struct Icon;

    impl Icon {
        #[unsafe(method(drawRect:))]
        fn draw(&self, _dirty: NSRect) {
            let NSSize { width, height } = self.bounds().size;
            let app = NSApplication::sharedApplication(self.mtm());
            if let Some(icon) = app.applicationIconImage() {
                icon.drawInRect(self.bounds());
            }
            let bar = |x: f64, y: f64, width: f64, height: f64, color: &NSColor| {
                let rect = NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
                color.setFill();
                let radius = height / 2.0;
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius).fill();
            };
            let (x, y, wide, tall) = (width * 0.12, height * 0.12, width * 0.76, height * 0.1);
            let edge = height * 0.02;
            bar(x, y, wide, tall, &NSColor::colorWithWhite_alpha(0.0, 0.65));
            bar(x + edge, y + edge, wide - 2.0 * edge, tall - 2.0 * edge, &NSColor::colorWithWhite_alpha(1.0, 0.35));
            // Never thinner than its round ends.
            let done = (wide - 2.0 * edge) * f64::from(*self.ivars()) / 100.0;
            let done = done.max(tall - 2.0 * edge);
            bar(x + edge, y + edge, done, tall - 2.0 * edge, &NSColor::whiteColor());
        }
    }
);

impl Icon {
    fn new(percent: u8, size: NSSize, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(percent);
        // SAFETY: the signature of NSView's designated initializer.
        unsafe { msg_send![super(this), initWithFrame: NSRect::new(NSPoint::ZERO, size)] }
    }
}

impl Browser {
    /// For a change in the downloads, and for each second while one runs: the lists have no timer of their own.
    pub fn refresh_dock(&self) {
        let shown = self.running_now();
        let dock = self.dock();
        if dock.shown.replace(shown) != shown {
            self.show_in_dock(shown);
        }
        if shown.is_none() {
            if let Some(timer) = dock.timer.take() {
                timer.invalidate();
            }
        } else if dock.timer.borrow().is_none() {
            let this = self.retain();
            let tick = RcBlock::new(move |_| this.downloads_changed());
            // SAFETY: the main thread schedules the timer and runs it.
            let timer = unsafe {
                NSTimer::scheduledTimerWithTimeInterval_repeats_block(REFRESH_EVERY, true, &tick)
            };
            timer.setTolerance(REFRESH_EVERY / 5.0);
            dock.timer.replace(Some(timer));
        }
    }

    /// How far the downloads are.
    pub fn running_now(&self) -> Option<Shown> {
        let running = self.downloads().of_this_run().into_iter();
        let running = running.filter(|one| one.is_running());
        let running: Vec<_> = running.map(|one| (one.received(), one.total())).collect();
        sum(&running)
    }

    fn show_in_dock(&self, shown: Option<Shown>) {
        let tile = NSApplication::sharedApplication(self.mtm()).dockTile();
        let percent = shown.and_then(|shown| shown.percent);
        let icon = percent.map(|percent| Icon::new(percent, tile.size(), self.mtm()));
        tile.setContentView(icon.as_deref().map(|icon| &**icon));
        // One with a bar needs no number.
        let count = shown.filter(|shown| shown.running > 1 || shown.percent.is_none());
        let count = count.map(|shown| NSString::from_str(&shown.running.to_string()));
        tile.setBadgeLabel(count.as_deref());
        tile.display();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_far_all_of_them_are_together() {
        for (running, expected) in [
            (&[][..], None),
            (&[(1, Some(4))], Some((1, Some(25)))),
            (&[(0, Some(100)), (150, Some(200))], Some((2, Some(50)))),
            (&[(1, Some(4)), (9, None)], Some((2, None))),
            // A server can promise anything.
            (
                &[(1, Some(u64::MAX)), (1, Some(u64::MAX))],
                Some((2, Some(0))),
            ),
            (&[(0, Some(0))], Some((1, None))),
        ] {
            let expected = expected.map(|(running, percent)| Shown { running, percent });
            assert_eq!(sum(running), expected, "{running:?}");
        }
    }
}
