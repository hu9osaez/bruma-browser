use std::cell::{Cell, RefCell};
use std::path::Path;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use dispatch2::{DispatchQoS, DispatchQueue, DispatchQueueAttr, DispatchRetained};
use objc2::Message;
use objc2::rc::Retained;
use objc2_app_kit::NSApplicationWillTerminateNotification;
use objc2_foundation::*;

use bruma_core::address::Address;
use bruma_core::address::inner::Inner;
use bruma_core::lasting::{Lasting, Privacy};
use bruma_core::session::{Saved, SavedTab, Session};
use bruma_core::settings::{Home, Start};
use bruma_core::tabs::{Group, Location, Placement};

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::page::site_icon::Icon;
use crate::page::tab::{Asleep, State, Tab, inner_at, is_broken_pdf};

/// Seconds that a change waits for others, so that all of them go to the disk at once.
const DELAY: f64 = 5.0;
/// How many closed tabs can come back.
const CLOSED: usize = 25;

pub struct Kept {
    /// `None` when nothing goes to the disk.
    session: RefCell<Option<Arc<Mutex<Session>>>>,
    /// Where the session is written, one save after the other. With many tabs it takes longer than a frame.
    writer: DispatchRetained<DispatchQueue>,
    /// Whether a timer is going to save the tabs.
    saving: Cell<bool>,
    /// Addresses that wait for the first tabs. `None` once those are open.
    waiting: RefCell<Option<Vec<Retained<NSURL>>>>,
    /// The last one closed is the last.
    closed: RefCell<Vec<(Lasting<Asleep>, Location<Group>)>>,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            session: RefCell::default(),
            writer: DispatchQueue::new(
                "app.bruma.session",
                Some(&DispatchQueueAttr::with_qos_class(
                    DispatchQueueAttr::SERIAL,
                    DispatchQoS::Utility,
                    0,
                )),
            ),
            saving: Cell::default(),
            waiting: RefCell::new(Some(Vec::new())),
            closed: RefCell::default(),
        }
    }
}

impl Browser {
    /// A tab for each address, the first one in front. An empty tab in front takes one, unless it is private.
    /// During the start they wait for the tabs of the last time.
    /// The pages of Bruma are only for who is using it.
    pub fn open_from_outside(&self, mut urls: Vec<Retained<NSURL>>) {
        urls.retain(|url| inner_at(Some(url)).is_none());
        if let Some(waiting) = &mut *self.kept().waiting.borrow_mut() {
            return waiting.extend(urls);
        }
        self.leave_broken(&mut urls);
        let mut urls = urls.as_slice();
        let (tabs, front) = self.tabs();
        let reused = if let [first, rest @ ..] = urls
            && tabs[front].url().is_empty()
            && !tabs[front].is_private()
        {
            self.load_in(&self.wake_front(), &NSURLRequest::requestWithURL(first));
            urls = rest;
            true
        } else {
            false
        };
        if !reused && let [first, rest @ ..] = urls {
            self.open_url(Some(first), Placement::Last);
            urls = rest;
        }
        for url in urls.iter().rev() {
            self.open_url(Some(url), Placement::Behind);
        }
        self.sync();
    }

    /// Takes away the PDFs that would be an empty tab, and says it.
    fn leave_broken(&self, urls: &mut Vec<Retained<NSURL>>) {
        for url in urls.extract_if(.., |url| is_broken_pdf(url)) {
            let name = url.lastPathComponent().unwrap_or_default().to_string();
            self.say_not_opened(&name, &t!("downloads.broken_pdf"));
        }
    }

    /// Whether nobody asked for anything yet, neither a person nor another app.
    pub fn has_only_an_empty_tab(&self) -> bool {
        let waiting = self.kept().waiting.borrow();
        let waits = waiting.as_ref().is_some_and(|urls| !urls.is_empty());
        let (tabs, _) = self.tabs();
        !waits && tabs.len() == 1 && tabs[0].url().is_empty() && !tabs[0].is_private()
    }

    /// Opens the tabs of the last time, asleep, and after them one per address that waits. `profile` is where they are kept.
    /// Nothing is saved before, or a quit in the middle of the start would lose them.
    pub fn open_first_tabs(&self, profile: Option<&Path>) {
        let mut urls = self.kept().waiting.take().unwrap_or_default();
        self.leave_broken(&mut urls);
        let session = profile.map(Session::new);
        // The tabs of a file that cannot be read are still there, so this run does not write over them.
        let read = session.map(|session| session.read().map(|saved| (session, saved)));
        let (session, saved) = match read {
            Some(Ok((session, saved))) => (Some(session), saved),
            _ => (None, Saved::default()),
        };
        // The page in front may be what ended the last run. It waits asleep until somebody asks for it.
        let failed = session.as_ref().is_some_and(Session::start);
        if let Some(session) = session {
            self.keep_session(session);
        }
        let home = self.settings().now().home.clone();
        if home.start == Start::Home {
            self.start_at_home(saved, &urls, &home, failed);
            return self.open_from_outside(urls);
        }
        let mut before = 0;
        let own = |(index, tab): (usize, &Lasting<SavedTab>)| {
            let asleep = Asleep::from_saved(tab)?;
            before += usize::from(index < saved.active);
            let location = if tab.pinned {
                Location::Pinned
            } else {
                Location::Regular(tab.group)
            };
            let icon = asleep
                .url
                .as_deref()
                .zip(tab.icon.as_deref())
                .and_then(|(address, pixels)| Icon::from_saved(address, pixels));
            let mut restored = self.new_tab(State::Asleep(asleep), Privacy::Normal);
            restored.icon = icon;
            Some((restored, location))
        };
        let mut tabs: Vec<_> = saved.tabs.iter().enumerate().filter_map(own).collect();
        let first_address = tabs.len();
        tabs.extend(urls.iter().map(|url| {
            let asleep = Asleep::at(Some(url.clone()));
            (
                self.new_tab(State::Asleep(asleep), Privacy::Normal),
                Location::Regular(None),
            )
        }));
        if !tabs.is_empty() {
            let active = if urls.is_empty() {
                before.min(tabs.len() - 1)
            } else {
                first_address
            };
            let front = tabs[active].0.web.clone();
            let addresses: Vec<_> = tabs[first_address..]
                .iter()
                .map(|(tab, _)| tab.web.clone())
                .collect();
            let first = self.front_tab();
            self.change_tabs(|all| all.put_before(tabs, saved.groups));
            // Somebody may have used the empty tab, or be typing where to go, while the extensions started.
            let is_typing = self
                .address_editor()
                .is_some_and(|editor| editor.string().length() > 0);
            let is_empty = |tab: Tab| tab.url().is_empty() && !tab.is_private() && !is_typing;
            // An empty tab was in front, next to a hidden group. Coming back does not show it.
            if let Some(active) = self.index_of(&front)
                && !self.is_hidden(active)
                && (!failed || !urls.is_empty())
                && self.tab(&first).is_some_and(is_empty)
            {
                self.change_tabs(|all| all.select(active));
                self.wake_front();
                self.close_but_not_the_window(&first);
            }
            for address in addresses {
                if let Some(index) = self.index_of(&address) {
                    self.wake(index);
                }
            }
        }
        self.sync();
    }

    /// The tabs of the last time can come back as the ones that were just closed, out of their groups.
    fn start_at_home(&self, saved: Saved, urls: &[Retained<NSURL>], home: &Home, failed: bool) {
        for tab in saved.tabs {
            if let Some(asleep) = Asleep::from_saved(&tab) {
                let location = if tab.pinned {
                    Location::Pinned
                } else {
                    Location::Regular(None)
                };
                let tab = self.new_tab(State::Asleep(asleep), Privacy::Normal);
                self.keep_closed(&tab, location);
            }
        }
        let is_free = self.front().address().is_none() && self.address_editor().is_none();
        let goal = home.goal();
        if urls.is_empty() && !failed && is_free && goal != Address::Inner(Inner::NewTab) {
            // An address that nobody can load leaves the new tab.
            let _ = self.run(Command::Go(goal));
        }
    }

    fn keep_session(&self, session: Session) {
        let session = Arc::new(Mutex::new(session));
        self.kept().session.replace(Some(session));
        let this = self.retain();
        let quit = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let Some(write) = this.take_tabs() {
                this.kept().writer.exec_sync(write);
            }
        });
        // SAFETY: the notification comes on the main thread, where the browser lives.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSApplicationWillTerminateNotification),
                None,
                None,
                &quit,
            );
        }
    }

    /// For whatever may have changed the tabs. Without changes there is no timer.
    pub fn save_soon(&self) {
        let kept = self.kept();
        if kept.session.borrow().is_none() || kept.saving.replace(true) {
            return;
        }
        let this = self.retain();
        let save = RcBlock::new(move |_| {
            let kept = this.kept();
            kept.saving.set(false);
            // Only a write that has not ended has the session besides this.
            let is_writing = |session: &Arc<_>| Arc::strong_count(session) > 1;
            // On a disk that does not answer the saves would pile up in memory.
            if kept.session.borrow().as_ref().is_some_and(is_writing) {
                this.save_soon();
            } else if let Some(write) = this.take_tabs() {
                kept.writer.exec_async(write);
            }
        });
        // SAFETY: the main thread schedules the timer and runs it.
        let timer =
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(DELAY, false, &save) };
        timer.setTolerance(DELAY / 5.0);
    }

    /// Takes the tabs as they are now. What it gives writes them, and has to run in `writer`.
    /// `None` when nothing goes to the disk.
    fn take_tabs(&self) -> Option<impl FnOnce() + Send + use<>> {
        self.start().save_blocked();
        let session = self.kept().session.borrow().clone()?;
        let (tabs, front) = self.tabs();
        let (groups, own) = self.groups();
        let pinned = self.pinned_count();
        let place = |id| groups.iter().position(|group| Some(group.id) == id);
        let saved = |(index, (tab, group)): (usize, (&Tab, _))| {
            let group = place(group);
            let pinned = index < pinned;
            Some(tab.to_saved()?.map(|tab| SavedTab {
                group,
                pinned,
                ..tab
            }))
        };
        let tabs: Vec<_> = tabs.iter().zip(own).enumerate().map(saved).collect();
        let before = tabs[..front].iter().flatten().count();
        let tabs: Vec<_> = tabs.into_iter().flatten().collect();
        let active = before.min(tabs.len().saturating_sub(1));
        let saved = Saved {
            tabs,
            groups: groups.into_iter().map(|group| group.look).collect(),
            active,
        };
        Some(move || write(&session, &saved))
    }

    /// For somebody who closes the tabs one by one until none is left. Nothing is saved after this.
    pub fn end_session(&self) {
        if let Some(session) = self.kept().session.take() {
            let write = || write(&session, &Saved::default());
            self.kept().writer.exec_sync(write);
        }
    }

    /// A private tab does not come back.
    pub fn keep_closed(&self, tab: &Tab, location: Location<Group>) {
        if let Some(tab) = tab.privacy.lasting(tab.asleep())
            && tab.has_address()
        {
            let mut closed = self.kept().closed.borrow_mut();
            closed.push((tab, location));
            if closed.len() > CLOSED {
                closed.remove(0);
            }
        }
    }

    /// A closed tab has the pages that it showed, so it goes with them.
    pub fn forget_closed(&self, is_gone: impl Fn(&Asleep) -> bool) {
        let mut closed = self.kept().closed.borrow_mut();
        closed.retain(|(tab, _)| !is_gone(tab));
    }

    pub fn can_reopen(&self) -> bool {
        !self.kept().closed.borrow().is_empty()
    }

    pub fn reopen_tab(&self) -> Result<(), &'static str> {
        let closed = self.kept().closed.borrow_mut().pop();
        let (tab, location) = closed.ok_or("no closed tab")?;
        let tab = self.new_tab(State::Asleep(tab.into_inner()), Privacy::Normal);
        self.change_tabs(|tabs| tabs.reopen(tab, location));
        self.wake_front();
        Ok(())
    }
}

/// The file stays as it was when this fails, and the next change tries again.
fn write(session: &Mutex<Session>, saved: &Saved) {
    let session = session.lock().expect("nobody panics with it");
    let _ = session.write(saved);
}
