//! Puts tabs to sleep: the page and its process go away, and `Browser::page` brings them back.
//! Losing something is much worse than keeping a tab awake, so any doubt keeps it.
//! Before that WebKit suspends the tabs behind: their pages stay as they are, and nothing in them runs until they are back.

use std::borrow::Cow;
use std::cell::RefCell;
use std::mem;
use std::ptr;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use block2::RcBlock;
use dispatch2::{
    _dispatch_source_type_memorypressure, DispatchObject, DispatchQueue, DispatchSource,
    dispatch_source_memorypressure_flags_t as Pressure,
};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, Message, msg_send, sel};
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::sites::Rule;
use bruma_core::tabs::memory;

use crate::browser::{Browser, NO_TAB};
use crate::page::floating;
use crate::page::inspector;
use crate::page::look::Look;
use crate::page::tab::{Asleep, Awake, MOST_EDITED, Page, Slept, State, Tab};

/// Name of the handler that `unsent.js` calls.
const EDITED: &str = "edited";

/// How long a page runs after it is hidden, if it may be suspended.
const SUSPENDS_AFTER: Duration = Duration::from_secs(20);

/// WebKit waits minutes, longer than an unused tab stays awake. Not public, and WebKit reads it once, with its first page.
/// It is never written to the disk.
pub fn suspend_early(after: Option<Duration>) {
    let seconds = after.unwrap_or(SUSPENDS_AFTER).as_secs();
    let early = NSDictionary::from_slices(
        &[ns_string!("DebugWebProcessSuspensionDelay")],
        &[&*NSNumber::new_u64(seconds) as &AnyObject],
    );
    // SAFETY: the value is of the type that WebKit reads.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&early) };
}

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
    Linked,
    Unsent,
    Files,
    Asking,
}

impl Stays {
    /// The end of a sentence about the tab.
    pub fn text(self) -> Cow<'static, str> {
        match self {
            Self::InUse => t!("stays.in_use"),
            Self::Loading => t!("stays.loading"),
            Self::CannotReturn => t!("stays.cannot_return"),
            Self::Call => t!("stays.call"),
            Self::FullScreen => t!("stays.full_screen"),
            Self::Sound => t!("stays.sound"),
            Self::Floating => t!("stays.floating"),
            Self::Inspected => t!("stays.inspected"),
            Self::Linked => t!("stays.linked"),
            Self::Unsent => t!("stays.unsent"),
            Self::Files => t!("stays.files"),
            Self::Asking => t!("stays.asking"),
        }
    }
}

/// When to look again at the tabs that nobody uses.
pub struct Clock {
    /// How long they stay awake in an automated run, whatever the settings say.
    idle: Option<Duration>,
    next: RefCell<Option<Retained<NSTimer>>>,
}

impl Clock {
    pub fn new(idle: Option<Duration>) -> Self {
        Self {
            idle,
            next: RefCell::default(),
        }
    }
}

/// What a tab that goes to sleep leaves, for who comes back to it.
#[derive(Clone, Copy)]
pub enum Leaves {
    Look,
    Nothing,
}

/// Learns whether the tab sleeps. A page that does not answer never calls it.
type Done = Rc<dyn Fn(Result<(), Stays>)>;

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

    /// Every tab that can sleep does it now.
    pub fn memory_is_low(&self) {
        // A look needs memory, and it is what nobody has now.
        self.sleep_unused(Duration::ZERO, Leaves::Nothing);
        self.forget_left(Duration::ZERO);
    }

    /// `None` when only the lack of memory puts tabs to sleep.
    fn idle(&self) -> Option<Duration> {
        self.clock().idle.or(self.settings().now().sleep_after)
    }

    pub fn sleep_after(&self, idle: Option<Duration>) {
        self.settings().change(|now| now.sleep_after = idle);
        if let Some(timer) = self.clock().next.take() {
            timer.invalidate();
        }
        self.let_rest();
        self.watch_unused();
    }

    /// WebKit may suspend the pages that time may put to sleep. The one in front runs also while another app covers it.
    /// By itself WebKit keeps running what loads, sounds or records, and what changes its title. It only keeps an upload until
    /// it ends, and sites send a large file in many, so a page that got a file runs until it goes somewhere else.
    pub fn let_rest(&self) {
        let behind = self.idle().map_or_else(Vec::new, |_| self.behind());
        for awake in self.tabs().0.iter().filter_map(Tab::as_awake) {
            let page = &awake.page;
            let rests = behind.iter().any(|(other, _)| other == page)
                && !awake.has_files()
                && !floating::has_video(page)
                && !inspector::is_open(page);
            if rests && awake.runs.is_some() {
                self.let_go(page);
            } else if !rests && awake.runs.is_none() && awake.document.is_some() {
                self.keep_running(page);
            }
        }
    }

    /// The document also remembers it, in `frame`, because going back can bring the whole of it from memory.
    pub fn gave_files(&self, page: &WKWebView, frame: &WKFrameInfo) {
        unsafe {
            page.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                ns_string!("globalThis.brumaGotFiles?.(); 0"),
                Some(frame),
                &world(self.mtm()),
                None,
            );
        }
        self.got_files(page);
    }

    pub fn got_files(&self, page: &WKWebView) {
        self.awake(page, |awake| {
            if let Some(document) = &mut awake.document {
                document.has_files = true;
            }
        });
        self.let_rest();
    }

    fn keep_running(&self, page: &Page) {
        let runs = Rc::new(());
        self.awake(page, |awake| awake.runs = Some(runs.clone()));
        // The page has the block until it answers, so the block must not have the page.
        let (this, asked) = (self.retain(), Weak::from_retained(page));
        let ended = RcBlock::new(move |_: *mut AnyObject, _: *mut NSError| {
            if let Some(page) = asked.load() {
                this.awake(&page, |awake| {
                    awake.runs.take_if(|now| Rc::ptr_eq(now, &runs));
                });
            }
        });
        unsafe {
            page.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                ns_string!(include_str!("keep_running.js")),
                None,
                None,
                &world(self.mtm()),
                Some(&ended),
            );
        }
    }

    fn let_go(&self, page: &Page) {
        self.awake(page, |awake| awake.runs = None);
        unsafe {
            page.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                ns_string!("globalThis.brumaLetGo?.(); 0"),
                None,
                &world(self.mtm()),
                None,
            );
        }
    }

    /// Waits for the first of the tabs behind, or of the pages that somebody left, to be due. Without any it leaves nothing running.
    pub fn watch_unused(&self) {
        let next = &self.clock().next;
        let is_running = next.borrow().is_some();
        let Some(idle) = self.idle().filter(|_| !is_running) else {
            return;
        };
        let unused = self.behind().into_iter().chain(self.left());
        let Some(wait) = memory::wait(unused.map(|(_, used)| used), idle, Instant::now()) else {
            return;
        };
        let this = self.retain();
        let check = RcBlock::new(move |_| {
            this.clock().next.take();
            this.sleep_unused(idle, Leaves::Look);
            this.forget_left(idle);
            // A video that floats can end in its own window, and nothing says so.
            this.let_rest();
            this.watch_unused();
        });
        let wait = wait.as_secs_f64();
        // SAFETY: the main thread schedules the timer and runs it.
        let timer =
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(wait, false, &check) };
        timer.setTolerance(wait / 5.0);
        next.replace(Some(timer));
    }

    /// The awake tabs that are not in front, unless their site stays awake, and when each was last used.
    fn behind(&self) -> Vec<(Page, Instant)> {
        let (tabs, active) = self.tabs();
        let stays_awake = |page: &WKWebView| self.site_has(page, Rule::StaysAwake);
        let behind = tabs
            .into_iter()
            .enumerate()
            .filter_map(|(index, tab)| match tab.state {
                State::Awake(awake) if index != active && !stays_awake(&awake.page) => {
                    Some((awake.page, awake.used))
                }
                _ => None,
            });
        behind.collect()
    }

    /// The awake tabs with pages that WebKit may keep for the way back, and since when.
    fn left(&self) -> Vec<(Page, Instant)> {
        let tabs = self.tabs().0;
        let awake = tabs.iter().filter_map(Tab::as_awake);
        awake
            .filter_map(|awake| Some((awake.page.clone(), awake.left.since()?)))
            .collect()
    }

    /// Ends the processes of the pages that somebody left in a tab. Going back loads them again, as in a tab that slept.
    fn forget_left(&self, idle: Duration) {
        for (page, _) in memory::unused(self.left(), idle, Instant::now()) {
            // It may be on its way to one of them.
            if unsafe { page.isLoading() } {
                continue;
            }
            if page.respondsToSelector(sel!(_clearBackForwardCache)) {
                // SAFETY: it takes and returns nothing.
                unsafe { msg_send![&page, _clearBackForwardCache] }
            }
            self.awake(&page, |awake| awake.left.forget());
        }
    }

    fn sleep_unused(&self, idle: Duration, leaves: Leaves) {
        for (page, used) in memory::unused(self.behind(), idle, Instant::now()) {
            if busy(&page).is_some() {
                self.keep(&page);
            } else {
                self.sleep_if_safe(page, used, leaves, Rc::new(|_| ()));
            }
        }
    }

    /// For a person who asks for it, so it does not matter how long ago the tab was used, or that its site stays awake.
    pub fn sleep_tab(&self, index: usize, done: Done) -> Result<(), &'static str> {
        let tab = self.tabs().0.into_iter().nth(index);
        match tab.ok_or(NO_TAB)?.state {
            State::Awake(awake) => self.sleep_if_safe(awake.page, awake.used, Leaves::Look, done),
            State::Asleep(_) => done(Ok(())),
        }
        Ok(())
    }

    /// For a page that nobody used after `used`.
    pub fn sleep_if_safe(&self, page: Page, used: Instant, leaves: Leaves, done: Done) {
        if let Some(why) = self.stays(&page, used) {
            return done(Err(why));
        }
        let (this, asked) = (self.retain(), page.clone());
        let browser = this.clone();
        let answer = move |found: Option<Stays>| {
            if let Some(why) = found.or_else(|| this.stays(&page, used)) {
                return done(Err(why));
            }
            let (this, asked, done) = (this.clone(), page.clone(), done.clone());
            let sleep = move |look| {
                // Somebody may have used the page meanwhile.
                let stays = this.stays(&asked, used);
                if stays.is_none() {
                    this.put_to_sleep(&asked, look);
                }
                done(stays.map_or(Ok(()), Err));
            };
            match leaves {
                Leaves::Look => browser.take_look(&page, sleep),
                Leaves::Nothing => sleep(None),
            }
        };
        let (this, page) = (self.retain(), asked.clone());
        let when_alone = move |is_linked| {
            if is_linked {
                return answer(Some(Stays::Linked));
            }
            let answer = answer.clone();
            let unsent = move |unsent: bool| answer(unsent.then_some(Stays::Unsent));
            this.find_unsent(&page, Rc::new(unsent));
        };
        find_opener_in(self.linked(&asked), Rc::new(when_alone));
    }

    /// The awake tabs that a page opened, and the page when an awake one opened it. Whether they still have a way to talk is something that only they know.
    ///
    /// A sign-in window gives its answer to the page that opened it, and it is lost if one of them sleeps while a person looks for a code in another tab.
    fn linked(&self, page: &WKWebView) -> Vec<Page> {
        let tabs = self.tabs().0;
        let awake: Vec<&Awake> = tabs.iter().filter_map(Tab::as_awake).collect();
        let is_awake = |page: &Page| awake.iter().any(|one| one.page == *page);
        let opened = |one: &&&Awake| {
            let opener = one.opener.load().filter(is_awake);
            opener.is_some_and(|opener| *one.page == *page || *opener == *page)
        };
        awake
            .iter()
            .filter(opened)
            .map(|one| one.page.clone())
            .collect()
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
        if self.is_asking(page) {
            Some(Stays::Asking)
        } else if unsafe { page.isLoading() } {
            Some(Stays::Loading)
        } else if !awake.document.as_ref().is_some_and(|d| d.can_return) {
            Some(Stays::CannotReturn)
        } else if awake.has_files() {
            Some(Stays::Files)
        } else if awake.left.has_text() {
            Some(Stays::Unsent)
        } else {
            busy(page)
        }
    }

    /// `answer` learns whether `page` has text that somebody wrote and did not send. A page that does not answer never calls it.
    pub fn find_unsent(&self, page: &Page, answer: Rc<dyn Fn(bool)>) {
        let edited = self.awake(page, |awake| {
            awake.document.as_ref().map(|d| d.edited.clone())
        });
        let edited = edited.flatten().unwrap_or_default();
        if edited.len() >= MOST_EDITED {
            return answer(true);
        }
        find_unsent_in(page.clone(), edited, world(self.mtm()), answer);
    }

    /// Without any check. Does nothing to a page that is not in a tab any more.
    pub fn put_to_sleep(&self, page: &WKWebView, look: Option<Look>) {
        let Some(awake) = self.awake(page, |awake| awake.clone()) else {
            return;
        };
        let mut asleep = Asleep::new(&awake);
        asleep.slept = Some(Slept {
            since: SystemTime::now(),
            look: look.map(Rc::new),
        });
        self.replace(page, State::Asleep(asleep));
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

/// Asks the pages one after the other whether the one that opened them can still hear them. One that does not answer never calls `answer`.
fn find_opener_in(mut pages: Vec<Page>, answer: Rc<dyn Fn(bool)>) {
    let Some(page) = pages.pop() else {
        return answer(false);
    };
    let world = world(page.mtm());
    let answered = RcBlock::new(move |has_opener: *mut AnyObject, _: *mut NSError| {
        // SAFETY: WebKit passes a valid object or null.
        let has_opener = unsafe { has_opener.as_ref() }
            .and_then(|has_opener| has_opener.downcast_ref::<NSNumber>())
            .is_some_and(|has_opener| has_opener.as_bool());
        if has_opener {
            answer(true);
        } else {
            find_opener_in(pages.clone(), answer.clone());
        }
    });
    unsafe {
        page.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
            ns_string!("window.opener !== null"),
            None,
            &world,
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
pub fn plays_sound(page: &WKWebView) -> bool {
    // Without an answer it stays awake, which costs memory and not what somebody hears.
    !page.respondsToSelector(sel!(_isPlayingAudio)) || unsafe { msg_send![page, _isPlayingAudio] }
}

fn is_gone(error: &NSError) -> bool {
    error.code() == WKErrorCode::JavaScriptInvalidFrameTarget.0
        && &*error.domain() == unsafe { WKErrorDomain }
}
