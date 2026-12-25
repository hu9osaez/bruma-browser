//! Puts tabs to sleep: the page and its process go away, and `Browser::page` brings them back.
//! Losing something is much worse than keeping a tab awake, so any doubt keeps it.

use std::mem;
use std::ptr;
use std::time::Instant;

use block2::RcBlock;
use dispatch2::{
    _dispatch_source_type_memorypressure, DispatchObject, DispatchQueue, DispatchSource,
    dispatch_source_memorypressure_flags_t as Pressure,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, Message, msg_send, sel};
use objc2_foundation::*;
use objc2_web_kit::*;

use crate::browser::Browser;
use crate::memory::{Behind, Policy};
use crate::sites::Rule;
use crate::tab::{Asleep, Awake, Page, State};

/// Name of the handler that `unsent.js` calls.
const EDITED: &str = "edited";

impl Browser {
    pub fn save_memory(&self, policy: Policy) {
        let this = self.retain();
        let check = RcBlock::new(move |_| this.sleep_unused(policy));
        let interval = policy.idle.as_secs_f64() / 5.0;
        // SAFETY: the main thread schedules the timer and runs it.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(interval, true, &check)
        };
        timer.setTolerance(interval / 2.0);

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

    pub fn memory_is_low(&self) {
        self.sleep_unused(Policy::PRESSURE);
    }

    fn sleep_unused(&self, policy: Policy) {
        let (tabs, active) = self.tabs();
        let (groups, own) = self.groups();
        let stays_awake = |page: &WKWebView| self.site_has(page, Rule::StaysAwake);
        let is_collapsed = |id| groups.iter().any(|g| Some(g.id) == id && g.look.collapsed);
        let behind = tabs
            .into_iter()
            .zip(own)
            .enumerate()
            .filter_map(|(index, (tab, group))| match tab.state {
                State::Awake(awake) if index != active && !stays_awake(&awake.page) => {
                    Some(Behind {
                        tab: awake.page,
                        used: awake.used,
                        hidden: is_collapsed(group),
                    })
                }
                _ => None,
            });
        for (page, used) in policy.unused(behind.collect(), Instant::now()) {
            if is_busy(&page) {
                self.keep(&page);
            } else {
                self.sleep_if_nothing_is_lost(&page, used);
            }
        }
    }

    /// For a page that nobody used after `used`.
    pub fn sleep_if_nothing_is_lost(&self, page: &Page, used: Instant) {
        if self.may_sleep(page, used) {
            let edited = self.awake(page, |awake| {
                awake.document.as_ref().map(|d| d.edited.clone())
            });
            let edited = edited.flatten().unwrap_or_default();
            self.sleep_unless_unsent(page.clone(), used, edited);
        }
    }

    /// Whether nobody used the page after `used` and it can come back the same.
    fn may_sleep(&self, page: &WKWebView, used: Instant) -> bool {
        let (tabs, active) = self.tabs();
        let unused = tabs
            .iter()
            .enumerate()
            .any(|(index, tab)| match &tab.state {
                State::Awake(awake) => {
                    ptr::eq(&*awake.page, page)
                        && index != active
                        && awake.used == used
                        && awake.document.as_ref().is_some_and(|d| d.can_return)
                }
                State::Asleep(_) => false,
            });
        unused && !unsafe { page.isLoading() } && !is_busy(page)
    }

    /// Asks the `edited` frames one after the other.
    fn sleep_unless_unsent(
        &self,
        page: Page,
        used: Instant,
        mut edited: Vec<Retained<WKFrameInfo>>,
    ) {
        let Some(frame) = edited.pop() else {
            if self.may_sleep(&page, used) {
                self.put_to_sleep(&page);
            }
            return;
        };
        let this = self.retain();
        let asked = page.clone();
        let done = RcBlock::new(move |unsent: *mut AnyObject, error: *mut NSError| {
            // SAFETY: WebKit passes valid objects or null.
            let (unsent, error) = unsafe { (unsent.as_ref(), error.as_ref()) };
            let nothing = match error {
                Some(error) => is_gone(error),
                None => unsent
                    .and_then(|unsent| unsent.downcast_ref::<NSNumber>())
                    .is_some_and(|unsent| !unsent.as_bool()),
            };
            if nothing {
                this.sleep_unless_unsent(page.clone(), used, edited.clone());
            }
        });
        unsafe {
            asked.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                ns_string!("brumaUnsent()"),
                Some(&frame),
                &world(self.mtm()),
                Some(&done),
            );
        }
    }

    /// Without any check. Does nothing to a page that is not in a tab any more.
    pub fn put_to_sleep(&self, page: &WKWebView) {
        let Some(awake) = self.awake(page, |awake| awake.clone()) else {
            return;
        };
        self.replace(page, State::Asleep(Asleep::new(&awake)));
        self.retire(page);
        self.sync();
    }

    /// A page that is doing something counts as used now.
    fn keep(&self, page: &WKWebView) {
        self.awake(page, |awake: &mut Awake| awake.used = Instant::now());
    }

    pub fn listen_to_edits(&self, page: &WKWebView) {
        unsafe {
            let controller = page.configuration().userContentController();
            controller.addScriptMessageHandler_contentWorld_name(
                ProtocolObject::from_ref(self),
                &world(self.mtm()),
                &NSString::from_str(EDITED),
            );
        }
    }
}

/// Finds the edits of every document that starts under `controller`.
pub fn watch_edits(controller: &WKUserContentController) {
    let mtm = controller.mtm();
    unsafe {
        controller.addUserScript(
            &WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                WKUserScript::alloc(mtm),
                ns_string!(include_str!("unsent.js")),
                WKUserScriptInjectionTime::AtDocumentStart,
                false,
                &world(mtm),
            ),
        );
    }
}

/// Where the scripts of Bruma run. Pages do not see it.
pub fn world(mtm: MainThreadMarker) -> Retained<WKContentWorld> {
    unsafe { WKContentWorld::worldWithName(ns_string!("bruma"), mtm) }
}

fn is_busy(page: &WKWebView) -> bool {
    unsafe {
        page.cameraCaptureState() != WKMediaCaptureState::None
            || page.microphoneCaptureState() != WKMediaCaptureState::None
            || page.fullscreenState() != WKFullscreenState::NotInFullscreen
            || plays_sound(page)
    }
}

/// Not public. The public answer is yes for a video that nobody started, and no for music that is not in the document.
fn plays_sound(page: &WKWebView) -> bool {
    // Without an answer it stays awake, which costs memory and not what somebody hears.
    !page.respondsToSelector(sel!(_isPlayingAudio)) || unsafe { msg_send![page, _isPlayingAudio] }
}

fn is_gone(error: &NSError) -> bool {
    error.code() == WKErrorCode::JavaScriptInvalidFrameTarget.0
        && &*error.domain() == unsafe { WKErrorDomain }
}
