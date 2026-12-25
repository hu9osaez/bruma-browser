//! Puts tabs to sleep: the page and its process go away, and `Browser::page` brings them back.
//! Losing something is much worse than keeping a tab awake, so any doubt keeps it.

use std::mem;
use std::ptr;
use std::rc::Rc;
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

use crate::browser::{Browser, NO_TAB};
use crate::floating;
use crate::inspector;
use crate::memory::{Behind, Policy};
use crate::sites::Rule;
use crate::tab::{Asleep, Awake, Page, State};

/// Name of the handler that `unsent.js` calls.
const EDITED: &str = "edited";

/// Why a tab does not go to sleep now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stays {
    InUse,
    Loading,
    CannotReturn,
    Call,
    FullScreen,
    Sound,
    Floating,
    Inspected,
    Unsent,
}

impl Stays {
    /// The end of a sentence about the tab.
    pub fn text(self) -> &'static str {
        match self {
            Self::InUse => "la estás usando",
            Self::Loading => "todavía está cargando",
            Self::CannotReturn => "su página no se puede volver a cargar igual",
            Self::Call => "usa la cámara o el micrófono",
            Self::FullScreen => "está en pantalla completa",
            Self::Sound => "está sonando",
            Self::Floating => "tiene un video flotando",
            Self::Inspected => "tiene abierto el inspector",
            Self::Unsent => "tiene texto que se perdería",
        }
    }
}

/// Learns whether the tab sleeps. A page that does not answer never calls it.
type Done = Rc<dyn Fn(Result<(), Stays>)>;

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
        let stays_awake = |page: &WKWebView| self.site_has(page, Rule::StaysAwake);
        let behind = tabs
            .into_iter()
            .enumerate()
            .filter_map(|(index, tab)| match tab.state {
                State::Awake(awake) if index != active && !stays_awake(&awake.page) => {
                    Some(Behind {
                        tab: awake.page,
                        used: awake.used,
                        hidden: self.is_hidden(index),
                    })
                }
                _ => None,
            });
        for (page, used) in policy.unused(behind.collect(), Instant::now()) {
            if busy(&page).is_some() {
                self.keep(&page);
            } else {
                self.sleep_if_safe(page, used, Rc::new(|_| ()));
            }
        }
    }

    /// For a person who asks for it, so it does not matter how long ago the tab was used, or that its site stays awake.
    pub fn sleep_tab(&self, index: usize, done: Done) -> Result<(), &'static str> {
        let tab = self.tabs().0.into_iter().nth(index);
        match tab.ok_or(NO_TAB)?.state {
            State::Awake(awake) => self.sleep_if_safe(awake.page, awake.used, done),
            State::Asleep(_) => done(Ok(())),
        }
        Ok(())
    }

    /// For a page that nobody used after `used`.
    pub fn sleep_if_safe(&self, page: Page, used: Instant, done: Done) {
        if let Some(why) = self.stays(&page, used) {
            return done(Err(why));
        }
        let (this, asked) = (self.retain(), page.clone());
        let answer = move |unsent| {
            let stays = if unsent {
                Some(Stays::Unsent)
            } else {
                this.stays(&page, used)
            };
            if stays.is_none() {
                this.put_to_sleep(&page);
            }
            done(stays.map_or(Ok(()), Err));
        };
        self.find_unsent(&asked, Rc::new(answer));
    }

    /// `None` when nobody used the page after `used` and it can come back the same.
    fn stays(&self, page: &WKWebView, used: Instant) -> Option<Stays> {
        let (tabs, active) = self.tabs();
        let mut awake = tabs
            .iter()
            .enumerate()
            .filter_map(|(index, tab)| match &tab.state {
                State::Awake(awake) => Some((index, awake)),
                State::Asleep(_) => None,
            });
        let unused = awake.find(|(index, awake)| {
            ptr::eq(&*awake.page, page) && *index != active && awake.used == used
        });
        let Some((_, awake)) = unused else {
            return Some(Stays::InUse);
        };
        if unsafe { page.isLoading() } {
            Some(Stays::Loading)
        } else if !awake.document.as_ref().is_some_and(|d| d.can_return) {
            Some(Stays::CannotReturn)
        } else {
            busy(page)
        }
    }

    /// `answer` learns whether `page` has text that somebody wrote and did not send. A page that does not answer never calls it.
    pub fn find_unsent(&self, page: &Page, answer: Rc<dyn Fn(bool)>) {
        let edited = self.awake(page, |awake| {
            awake.document.as_ref().map(|d| d.edited.clone())
        });
        find_unsent_in(
            page.clone(),
            edited.flatten().unwrap_or_default(),
            world(self.mtm()),
            answer,
        );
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

/// Asks the `edited` frames one after the other.
fn find_unsent_in(
    page: Page,
    mut edited: Vec<Retained<WKFrameInfo>>,
    world: Retained<WKContentWorld>,
    answer: Rc<dyn Fn(bool)>,
) {
    let Some(frame) = edited.pop() else {
        return answer(false);
    };
    let (asked, asked_world) = (page.clone(), world.clone());
    let answered = RcBlock::new(move |unsent: *mut AnyObject, error: *mut NSError| {
        // SAFETY: WebKit passes valid objects or null.
        let (unsent, error) = unsafe { (unsent.as_ref(), error.as_ref()) };
        let nothing = match error {
            Some(error) => is_gone(error),
            None => unsent
                .and_then(|unsent| unsent.downcast_ref::<NSNumber>())
                .is_some_and(|unsent| !unsent.as_bool()),
        };
        if nothing {
            find_unsent_in(page.clone(), edited.clone(), world.clone(), answer.clone());
        } else {
            answer(true);
        }
    });
    unsafe {
        asked.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
            ns_string!("brumaUnsent()"),
            Some(&frame),
            &asked_world,
            Some(&answered),
        );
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

/// What somebody would notice that ends.
fn busy(page: &WKWebView) -> Option<Stays> {
    let none = WKMediaCaptureState::None;
    let (camera, microphone, full_screen) = unsafe {
        (
            page.cameraCaptureState(),
            page.microphoneCaptureState(),
            page.fullscreenState(),
        )
    };
    if camera != none || microphone != none {
        Some(Stays::Call)
    } else if full_screen != WKFullscreenState::NotInFullscreen {
        Some(Stays::FullScreen)
    } else if floating::has_video(page) {
        Some(Stays::Floating)
    } else if inspector::is_open(page) {
        Some(Stays::Inspected)
    } else {
        plays_sound(page).then_some(Stays::Sound)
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
