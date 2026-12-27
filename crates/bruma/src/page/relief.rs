//! Gives memory back when the Mac runs short of it: one tab after the other, the heaviest first, until macOS stops asking.
//! What a tab had on screen goes too, and coming back loads it again, so it takes no more of them than it needs.

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::iter;
use std::mem;
use std::ptr;
use std::rc::Rc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::{
    _dispatch_source_type_memorypressure, DispatchObject, DispatchQueue, DispatchSource,
    dispatch_source_memorypressure_flags_t as Pressure,
};
use objc2::Message;
use objc2::rc::{Retained, Weak};
use objc2_foundation::NSTimer;
use objc2_web_kit::WKWebView;

use bruma_core::sites::Rule;

use crate::browser::Browser;
use crate::page::sleep::Leaves;
use crate::usage;

/// How long macOS gets to notice what a tab gave back. The memory itself is back in 0.2 s, with six real sites.
const NOTICES_AFTER: Duration = Duration::from_secs(1);

/// How short of memory the Mac is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shortage {
    None,
    Warning,
    Critical,
}

impl Shortage {
    /// What macOS says now. The signal says when a shortage begins, and this whether it goes on.
    fn now() -> Self {
        unsafe extern "C" {
            fn sysctlbyname(
                name: *const c_char,
                old: *mut c_void,
                old_size: *mut usize,
                new: *mut c_void,
                new_size: usize,
            ) -> c_int;
        }
        const NAME: &CStr = c"kern.memorystatus_vm_pressure_level";
        let (mut level, mut size) = (0 as c_int, mem::size_of::<c_int>());
        // SAFETY: the level is a number of that size, and nothing is written.
        unsafe {
            let level = (&raw mut level).cast();
            sysctlbyname(NAME.as_ptr(), level, &mut size, ptr::null_mut(), 0);
        }
        match level {
            1 => Self::None,
            2 => Self::Warning,
            // Also when it does not say, because the signal came.
            _ => Self::Critical,
        }
    }
}

/// When the next tab sleeps, while the shortage goes on.
#[derive(Default)]
pub struct Relief {
    /// What takes the place of macOS in an automated run, because only root can make it run short.
    pretended: Cell<Option<Shortage>>,
    next: RefCell<Option<Retained<NSTimer>>>,
}

/// A tab behind, and when it was last used. It does not keep the page, whose process has to end.
type Unused = (Weak<WKWebView>, Instant);

impl Browser {
    /// Listens to the system. What time does is in `watch_unused`.
    pub fn watch_memory(&self) {
        let this = self.retain();
        let handler = RcBlock::new(move || this.memory_is_low());
        let levels =
            Pressure::DISPATCH_MEMORYPRESSURE_WARN.0 | Pressure::DISPATCH_MEMORYPRESSURE_CRITICAL.0;
        // SAFETY: the type and its flags go together. The queue is the main one, where the browser lives.
        let source = unsafe {
            let source = DispatchSource::new(
                (&raw const _dispatch_source_type_memorypressure).cast_mut(),
                0,
                levels as usize,
                Some(DispatchQueue::main()),
            );
            source.set_event_handler_with_block(RcBlock::as_ptr(&handler));
            source
        };
        source.activate();
        // It ends when nobody has it, and it has to last as long as the app.
        mem::forget(source);
    }

    pub fn pretend_memory(&self, shortage: Shortage) {
        self.relief().pretended.set(Some(shortage));
        if shortage != Shortage::None {
            self.memory_is_low();
        }
    }

    fn memory_is_low(&self) {
        if let Some(timer) = self.relief().next.take() {
            timer.invalidate();
        }
        // Nobody sees them, so they go before any tab, and that may be enough.
        let had_left = !self.left().is_empty();
        self.forget_left(Duration::ZERO);
        let mut behind = self.behind();
        behind.sort_by_cached_key(|(page, _)| {
            let process = usage::process_of(page).and_then(usage::read);
            process.map_or(0, |process| process.memory_mb() as u64)
        });
        let lightest_first = behind.iter();
        let lightest_first = lightest_first.map(|(page, used)| (Weak::from_retained(page), *used));
        if had_left && self.shortage() == Shortage::Warning {
            self.relieve_later(lightest_first.collect());
        } else {
            self.relieve(lightest_first.collect());
        }
    }

    fn shortage(&self) -> Shortage {
        let pretended = self.relief().pretended.get();
        pretended.unwrap_or_else(Shortage::now)
    }

    fn relieve(&self, mut lightest_first: Vec<Unused>) {
        match self.shortage() {
            Shortage::None => return,
            // macOS is about to end apps, and Bruma may be one of them.
            Shortage::Critical => return self.sleep_unused(Duration::ZERO, Leaves::Nothing),
            Shortage::Warning => {}
        }
        let heaviest = iter::from_fn(|| lightest_first.pop()).find_map(|(page, used)| {
            let page = page.load()?;
            let sleeps =
                self.stays(&page, used).is_none() && !self.site_has(&page, Rule::StaysAwake);
            sleeps.then_some((page, used))
        });
        let Some((page, used)) = heaviest else {
            return;
        };
        // A look needs memory, and it is what nobody has now. A page may never answer, so nothing waits for it.
        self.sleep_if_safe(page, used, Leaves::Nothing, Rc::new(|_| ()));
        self.relieve_later(lightest_first);
    }

    fn relieve_later(&self, lightest_first: Vec<Unused>) {
        let (this, rest) = (self.retain(), RefCell::new(lightest_first));
        let next = RcBlock::new(move |_| {
            this.relief().next.take();
            this.relieve(rest.take());
        });
        let wait = NOTICES_AFTER.as_secs_f64();
        // SAFETY: the main thread schedules the timer and runs it.
        let timer =
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(wait, false, &next) };
        self.relief().next.replace(Some(timer));
    }
}
