//! What this run downloads, and what the ones before finished. `Downloads` is the only owner of the list, and answers to
//! WebKit.
//!
//! A file grows next to its final place, with another name, and gets its own when all of it is there. While it is
//! stopped it waits in the temporary folder, so that the folder of the person only has files that are complete or
//! about to be.

pub mod downloading;
pub mod list;
pub mod page;
pub mod row;

use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::{CString, c_char, c_int, c_void};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, mem, process};

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::address::inner::Inner;
use bruma_core::address::without_password;
use bruma_core::downloads::{self as kept, Finished};
use bruma_core::file_name::{self, UNFINISHED};
use bruma_core::history::{address_to_keep, now};
use bruma_core::lasting::{Lasting, Privacy};

use crate::browser::Browser;
use crate::page::failure;

const NOT_THERE: &str = "no such download";
const NOT_ASKED_FOR: Why = Why::Known("downloads.not_asked_for");
const CANNOT_SAVE: Why = Why::Known("downloads.cannot_save");
/// How long the button of the bar stays after the last one ends.
pub const STAYS: Duration = Duration::from_secs(5 * 60);
/// How long the list shows itself when a file comes.
pub const SHOWS: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Download {
    pub id: usize,
    pub name: String,
    /// The last thing that was asked to the server. `None` for what was already in the page.
    request: Option<Retained<NSURLRequest>>,
    /// The page that it comes from.
    page: Option<Retained<NSURL>>,
    pub privacy: Privacy,
    /// Where it ends. `None` until the server answers.
    pub path: Option<PathBuf>,
    /// The bytes, in any state.
    progress: Retained<NSProgress>,
    /// When it started, in milliseconds since 1970.
    pub at: i64,
    /// Whether another run finished it.
    is_earlier: bool,
    /// Who sent the file at the end, which a redirect can make another server than the one in `request`.
    sender: Option<Retained<NSURL>>,
    pub state: State,
}

#[derive(Clone)]
pub enum State {
    /// Waits for the person to allow it, with the question of WebKit if it already came. Nobody sees it until then.
    Asking(Retained<WKDownload>, Option<Destination>),
    Running(Retained<WKDownload>, Start),
    /// WebKit is about to say how it goes on, after a cancel or a continue.
    Changing,
    Done,
    Stopped(Reason, Option<Retained<NSData>>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reason {
    Cancelled,
    Failed(Why),
}

/// Why one failed. It stays in the list, so it is said in the language of whoever reads it.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    Known(&'static str),
    Status(isize),
    Other(String),
}

impl Why {
    pub fn text(&self) -> String {
        match self {
            Self::Known(name) => t!(*name).into(),
            Self::Status(status) => t!("downloads.status", status = status).into(),
            Self::Other(text) => text.clone(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Start {
    at: Instant,
    /// The bytes that were already there.
    from: u64,
}

/// WebKit asks where to write, and has to get exactly one answer.
#[derive(Clone)]
pub struct Destination {
    response: Retained<NSURLResponse>,
    name: String,
    answer: RcBlock<dyn Fn(*mut NSURL)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Yes,
    No,
    /// The question could not be made, or went away.
    Nobody,
}

/// Whether Bruma can end, which it only asks with something running.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Leaving {
    #[default]
    No,
    Asking,
    Yes,
}

/// The list of the other runs, which nobody needs before the page opens or a download ends.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Earlier {
    Unread,
    Read,
    /// There is nowhere to keep one, or the file cannot be read and nobody may replace it.
    Nowhere,
}

pub struct Ivars {
    /// Without one nothing is downloaded.
    folder: Option<PathBuf>,
    /// Where the list is kept for the next run.
    profile: Option<PathBuf>,
    earlier: Cell<Earlier>,
    /// `STAYS`, but in a test.
    stays: Duration,
    /// `SHOWS`. `None` in a test that does not ask for it.
    shows: Option<Duration>,
    /// Runs after the last one ends. While it does the button is in the bar.
    clock: RefCell<Option<Retained<NSTimer>>>,
    /// Whether one failed and nobody has seen the list since.
    has_failed: Cell<bool>,
    browser: OnceCell<Retained<Browser>>,
    /// The last one is the newest.
    list: RefCell<Vec<Download>>,
    next: Cell<usize>,
    leaving: Cell<Leaving>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Downloads` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    pub struct Downloads;

    unsafe impl NSObjectProtocol for Downloads {}

    unsafe impl WKDownloadDelegate for Downloads {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn decide_destination(
            &self,
            download: &WKDownload,
            response: &NSURLResponse,
            name: &NSString,
            answer: &DynBlock<dyn Fn(*mut NSURL)>,
        ) {
            let name = file_name::safe(&name.to_string());
            self.server_answered(
                download,
                Destination {
                    response: response.retain(),
                    name,
                    answer: answer.copy(),
                },
            );
        }

        #[unsafe(method(downloadDidFinish:))]
        fn download_finished(&self, download: &WKDownload) {
            if let Some(one) = self.active(download) {
                self.finish(&one);
            }
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn download_failed(&self, download: &WKDownload, error: &NSError, resume: Option<&NSData>) {
            if let Some(one) = self.active(download) {
                self.stop(one.id, reason(error), resume);
            }
        }
    }
);

impl Downloads {
    /// `profile` is the folder for what the next run needs.
    pub fn new(
        folder: Option<PathBuf>,
        profile: Option<PathBuf>,
        stays: Duration,
        shows: Option<Duration>,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            folder,
            profile,
            earlier: Cell::new(Earlier::Unread),
            stays,
            shows,
            clock: RefCell::default(),
            has_failed: Cell::default(),
            browser: OnceCell::new(),
            list: RefCell::default(),
            next: Cell::new(1),
            leaving: Cell::default(),
        });
        // SAFETY: the signature of NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }

    /// Nothing is downloaded before this.
    pub fn connect(&self, browser: &Browser) {
        let _ = self.ivars().browser.set(browser.retain());
    }

    pub fn leaving(&self) -> &Cell<Leaving> {
        &self.ivars().leaving
    }

    pub fn are_possible(&self) -> bool {
        self.ivars().folder.is_some()
    }

    pub fn of_this_run(&self) -> Vec<Download> {
        let list = self.ivars().list.borrow();
        let seen = |one: &&Download| !one.is_earlier && !matches!(one.state, State::Asking(..));
        list.iter().rev().filter(seen).cloned().collect()
    }

    pub fn with_earlier(&self) -> Vec<Download> {
        self.read_earlier();
        let mut all = self.of_this_run();
        let list = self.ivars().list.borrow();
        all.extend(list.iter().rev().filter(|one| one.is_earlier).cloned());
        all
    }

    fn read_earlier(&self) {
        let iv = self.ivars();
        if iv.earlier.get() != Earlier::Unread {
            return;
        }
        let read = iv.profile.as_deref().map(kept::read);
        let Some(Ok(files)) = read else {
            return iv.earlier.set(Earlier::Nowhere);
        };
        iv.earlier.set(Earlier::Read);
        let files = files.into_iter().rev();
        let mut list: Vec<_> = files
            .map(|file| Download::earlier(self.next_id(), file))
            .collect();
        list.append(&mut iv.list.borrow_mut());
        *iv.list.borrow_mut() = list;
    }

    /// Leaves the list of the finished ones for the next run.
    fn keep(&self) {
        let iv = self.ivars();
        self.read_earlier();
        if let Some(profile) = iv
            .profile
            .as_deref()
            .filter(|_| iv.earlier.get() == Earlier::Read)
        {
            let list = iv.list.borrow();
            let files: Vec<_> = list.iter().rev().filter_map(Download::to_keep).collect();
            // When it fails the list lasts for this run.
            let _ = kept::write(profile, &files);
        }
    }

    /// Whether the bar has the button: with something on its way, for a while after it, and until somebody sees a failure.
    pub fn are_recent(&self) -> bool {
        let is_busy = || self.of_this_run().iter().any(|one| !one.is_over());
        self.ivars().clock.borrow().is_some() || self.has_failed() || is_busy()
    }

    pub fn has_failed(&self) -> bool {
        self.ivars().has_failed.get()
    }

    /// Somebody has the list in front. Returns whether the button said that one failed.
    pub fn were_seen(&self) -> bool {
        self.ivars().has_failed.take()
    }

    /// Starts to count when none is left on its way, and only then.
    fn count_down(&self) {
        let iv = self.ivars();
        if let Some(last) = iv.clock.take() {
            last.invalidate();
        }
        let all = self.of_this_run();
        if all.is_empty() || all.iter().any(|one| !one.is_over()) {
            return;
        }
        let this = self.retain();
        let end = RcBlock::new(move |_| {
            this.ivars().clock.take();
            this.changed();
        });
        let time = iv.stays.as_secs_f64();
        // SAFETY: the main thread schedules the timer and runs it.
        let clock =
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(time, false, &end) };
        clock.setTolerance(time / 20.0);
        iv.clock.replace(Some(clock));
    }

    pub fn running(&self) -> usize {
        self.of_this_run()
            .iter()
            .filter(|one| one.is_running())
            .count()
    }

    /// How many stopped on their own and could go on, which they cannot in another run.
    pub fn unfinished(&self) -> usize {
        let can_go_on =
            |one: &&Download| matches!(one.state, State::Stopped(Reason::Failed(_), Some(_)));
        self.of_this_run().iter().filter(can_go_on).count()
    }

    pub fn find(&self, id: usize) -> Result<Download, &'static str> {
        let list = self.ivars().list.borrow();
        let one = list.iter().find(|one| one.id == id);
        one.cloned().ok_or(NOT_THERE)
    }

    fn active(&self, download: &WKDownload) -> Option<Download> {
        let list = self.ivars().list.borrow();
        let one = list.iter().find(|one| match &one.state {
            State::Asking(own, _) | State::Running(own, _) => **own == *download,
            _ => false,
        });
        one.cloned()
    }

    fn change(&self, id: usize, change: impl FnOnce(&mut Download)) {
        // Outlives the borrow, because letting a download go calls WebKit.
        let _old = {
            let mut list = self.ivars().list.borrow_mut();
            let Some(one) = list.iter_mut().find(|one| one.id == id) else {
                return;
            };
            let old = one.state.clone();
            change(one);
            old
        };
        // The next one that ends counts again.
        self.count_down();
        self.changed();
    }

    /// Returns what was taken out.
    fn remove(&self, which: impl Fn(&Download) -> bool) -> Vec<Download> {
        let mut list = self.ivars().list.borrow_mut();
        let (out, rest) = mem::take(&mut *list).into_iter().partition(which);
        *list = rest;
        out
    }

    fn changed(&self) {
        if let Some(browser) = self.ivars().browser.get() {
            browser.downloads_changed();
        }
    }

    /// A small file is there before anybody sees the button move. The page of the downloads says it on its own.
    fn announce(&self) {
        let iv = self.ivars();
        let Some((browser, time)) = iv.browser.get().zip(iv.shows) else {
            return;
        };
        let front = browser.front_page();
        if front.and_then(|page| browser.inner_of(&page)) != Some(Inner::Downloads) {
            browser.download_list().show_briefly(time);
        }
    }

    fn add(&self, new: Download) {
        self.ivars().list.borrow_mut().push(new);
        self.changed();
    }

    fn next_id(&self) -> usize {
        self.ivars().next.replace(self.ivars().next.get() + 1)
    }

    pub fn start(
        &self,
        download: &WKDownload,
        page: Option<Retained<NSURL>>,
        privacy: Privacy,
        asks: bool,
    ) {
        let request = unsafe { download.originalRequest() };
        let url = request.as_ref().and_then(|request| request.URL());
        let name = url.and_then(|url| url.lastPathComponent());
        let state = if asks {
            State::Asking(download.retain(), None)
        } else {
            State::Running(download.retain(), Start::now(0))
        };
        self.add(Download {
            id: self.next_id(),
            // Until the server says another.
            name: file_name::safe(&name.unwrap_or_default().to_string()),
            request,
            page,
            privacy,
            path: None,
            progress: download.progress(),
            at: now(),
            is_earlier: false,
            sender: None,
            state,
        });
        // SAFETY: the browser keeps `Downloads` as long as the app lives.
        unsafe { download.setDelegate(Some(ProtocolObject::from_ref(self))) };
    }

    fn server_answered(&self, download: &WKDownload, destination: Destination) {
        match self.active(download) {
            Some(one) if matches!(one.state, State::Asking(..)) => {
                let state = State::Asking(download.retain(), Some(destination));
                self.change(one.id, |one| one.state = state);
            }
            Some(one) => self.place(&one, &destination),
            None => destination.answer.call((std::ptr::null_mut(),)),
        }
    }

    /// Answers where to write.
    fn place(&self, one: &Download, destination: &Destination) {
        let place = check(&destination.response).and_then(|()| {
            let folder = self.ivars().folder.as_ref();
            let path = self.free_path(folder.ok_or(CANNOT_SAVE)?, &destination.name, one.id);
            let path = path.map_err(|_| CANNOT_SAVE)?;
            let url = NSURL::from_file_path(unfinished(&path)).ok_or(CANNOT_SAVE)?;
            Ok((path, url))
        });
        match place {
            Ok((path, url)) => {
                self.change(one.id, |one| {
                    one.name = name_of(&path);
                    one.path = Some(path);
                    one.sender = destination.response.URL();
                });
                destination
                    .answer
                    .call((Retained::as_ptr(&url).cast_mut(),));
                self.announce();
            }
            Err(reason) => {
                self.stop(one.id, Reason::Failed(reason), None);
                destination.answer.call((std::ptr::null_mut(),));
            }
        }
    }

    fn free_path(&self, folder: &Path, name: &str, id: usize) -> io::Result<PathBuf> {
        fs::create_dir_all(folder)?;
        let taken: Vec<_> = {
            let list = self.ivars().list.borrow();
            let others = list.iter().filter(|one| one.id != id);
            let paths = others.filter(|one| !matches!(one.state, State::Done));
            paths.filter_map(|one| one.path.clone()).collect()
        };
        let is_free = |path: &PathBuf| {
            let same = |other: &PathBuf| lower(other) == lower(path);
            !is_there(path) && !is_there(&unfinished(path)) && !taken.iter().any(same)
        };
        let paths = (0..).map(|n| folder.join(file_name::numbered(name, n)));
        let mut free = paths.take(10_000).filter(is_free);
        free.next().ok_or(io::ErrorKind::AlreadyExists.into())
    }

    fn finish(&self, one: &Download) {
        let path = one.path.clone().ok_or(CANNOT_SAVE);
        match path.and_then(|path| self.give_name(one, path)) {
            Ok(path) => {
                // The file of an older one with this name went away, and this one is not it.
                for older in self.with_earlier() {
                    let had = older.path.as_deref().map(lower);
                    if older.id != one.id && had == Some(lower(&path)) {
                        self.change(older.id, |older| older.path = None);
                    }
                }
                self.change(one.id, |one| {
                    one.name = name_of(&path);
                    one.path = Some(path);
                    one.state = State::Done;
                });
                self.keep();
            }
            Err(reason) => self.stop(one.id, Reason::Failed(reason), None),
        }
    }

    /// Turns the file that is complete into the one that the person sees. Returns where it is.
    fn give_name(&self, one: &Download, mut path: PathBuf) -> Result<PathBuf, Why> {
        let from = NSURL::from_file_path(unfinished(&path)).ok_or(CANNOT_SAVE)?;
        one.mark(&unfinished(&path));
        loop {
            let to = NSURL::from_file_path(&path).ok_or(CANNOT_SAVE)?;
            // It never takes the place of another file.
            match NSFileManager::defaultManager().moveItemAtURL_toURL_error(&from, &to) {
                Ok(()) => return Ok(path),
                // Something else took the name in the meantime.
                Err(_) if is_there(&path) => {
                    let folder = self.ivars().folder.as_ref().ok_or(CANNOT_SAVE)?;
                    let free = self.free_path(folder, &one.name, one.id);
                    path = free.map_err(|_| CANNOT_SAVE)?;
                }
                Err(_) => return Err(CANNOT_SAVE),
            }
        }
    }

    fn stop(&self, id: usize, reason: Reason, resume: Option<&NSData>) {
        let Ok(one) = self.find(id) else { return };
        if let State::Asking(_, Some(destination)) = &one.state {
            destination.answer.call((std::ptr::null_mut(),));
        }
        // What waits is in the temporary folder, where it would outlive a crash.
        let resume = resume.filter(|_| one.privacy == Privacy::Normal);
        let mut resume = resume.map(Message::retain);
        if let Some(path) = &one.path {
            let file = unfinished(path);
            // In another disk it cannot be moved, and then it starts again.
            if resume.is_none() || fs::rename(&file, set_aside(id)).is_err() {
                resume = None;
                let _ = fs::remove_file(file);
            }
        }
        if reason != Reason::Cancelled {
            self.ivars().has_failed.set(true);
        }
        self.change(id, |one| one.state = State::Stopped(reason, resume));
    }

    pub fn cancel(&self, id: usize) -> Result<(), &'static str> {
        let State::Running(download, _) = self.find(id)?.state else {
            return Err("it is not running");
        };
        self.change(id, |one| one.state = State::Changing);
        let this = self.retain();
        let done = RcBlock::new(move |resume: *mut NSData| {
            // SAFETY: WebKit passes a valid object or null.
            this.stop(id, Reason::Cancelled, unsafe { resume.as_ref() });
        });
        unsafe { download.cancel(Some(&done)) };
        Ok(())
    }

    /// From where it stopped, or from the start when the server only knows that.
    pub fn resume(&self, id: usize, page: &WKWebView) -> Result<(), &'static str> {
        let one = self.find(id)?;
        if !one.can_go_on() {
            return Err("it cannot go on");
        }
        let State::Stopped(_, resume) = &one.state else {
            return Err("it is not stopped");
        };
        self.change(id, |one| one.state = State::Changing);
        let file = one.path.as_deref().map(unfinished);
        let back = file.filter(|file| {
            // Nothing in the folder may be lost with this.
            resume.is_some() && !is_there(file) && fs::rename(set_aside(id), file).is_ok()
        });
        let from = back.and_then(|file| Some(fs::metadata(file).ok()?.len()));
        // The page may be in no tab, and has to last until WebKit answers.
        let (this, _page) = (self.retain(), page.retain());
        let started = RcBlock::new(move |download: std::ptr::NonNull<WKDownload>| {
            let _ = &_page;
            // SAFETY: WebKit passes a valid object.
            let download = unsafe { download.as_ref() };
            this.change(id, |one| {
                one.progress = download.progress();
                one.state = State::Running(download.retain(), Start::now(from.unwrap_or(0)));
            });
            // SAFETY: the browser keeps `Downloads` as long as the app lives.
            unsafe { download.setDelegate(Some(ProtocolObject::from_ref(&*this))) };
        });
        match (resume, from, &one.request) {
            (Some(resume), Some(_), _) => unsafe {
                page.resumeDownloadFromResumeData_completionHandler(resume, &started);
            },
            (.., Some(request)) if !sends_a_form(request) => {
                let _ = fs::remove_file(set_aside(id));
                unsafe { page.startDownloadUsingRequest_completionHandler(request, &started) };
            }
            _ => self.stop(id, Reason::Failed(CANNOT_SAVE), None),
        }
        Ok(())
    }

    /// For when there are no private tabs any more. The ones that run go on, and leave when they end.
    pub fn forget_private(&self) {
        let out = self.remove(|one| one.privacy == Privacy::Private && one.is_over());
        if !out.is_empty() {
            discard(&out);
            self.shrunk();
        }
    }

    pub fn clear(&self) {
        self.read_earlier();
        discard(&self.remove(Download::is_over));
        self.forgotten();
    }

    pub fn forget(&self, id: usize) -> Result<(), &'static str> {
        if !self.find(id)?.is_over() {
            return Err("it is not over");
        }
        discard(&self.remove(|one| one.id == id));
        self.forgotten();
        Ok(())
    }

    fn forgotten(&self) {
        self.keep();
        self.shrunk();
    }

    fn shrunk(&self) {
        // Without any there is nothing to wait for.
        let all = self.of_this_run();
        if all.is_empty() {
            self.count_down();
        }
        let failed = |one: &Download| matches!(one.state, State::Stopped(Reason::Failed(_), _));
        if !all.iter().any(failed) {
            self.were_seen();
        }
        self.changed();
    }

    /// For the ones that `page` started and that wait for an answer.
    pub fn answer(&self, page: &WKWebView, answer: Answer) {
        let is_asking = |one: &Download| match &one.state {
            State::Asking(download, _) => {
                // SAFETY: a plain getter.
                let own = unsafe { download.webView() };
                own.is_none_or(|own| std::ptr::eq(&*own, page))
            }
            _ => false,
        };
        if answer == Answer::Nobody {
            let list = self.ivars().list.borrow().clone();
            for one in list.iter().filter(|one| is_asking(one)) {
                if let State::Asking(download, None) = &one.state {
                    unsafe { download.cancel(None) };
                }
                self.stop(one.id, Reason::Failed(NOT_ASKED_FOR), None);
            }
            return;
        }
        if answer == Answer::No {
            for one in self.remove(is_asking) {
                let State::Asking(download, destination) = one.state else {
                    continue;
                };
                match destination {
                    Some(destination) => destination.answer.call((std::ptr::null_mut(),)),
                    None => unsafe { download.cancel(None) },
                }
            }
            return;
        }
        let asking: Vec<_> = {
            let list = self.ivars().list.borrow();
            list.iter().filter(|one| is_asking(one)).cloned().collect()
        };
        for one in asking {
            let State::Asking(download, destination) = &one.state else {
                continue;
            };
            let state = State::Running(download.clone(), Start::now(0));
            self.change(one.id, |one| one.state = state);
            if let Some(destination) = destination {
                self.place(&one, destination);
            }
        }
    }

    /// Saves what a page already has.
    pub fn save(
        &self,
        name: &str,
        bytes: &NSData,
        page: Option<Retained<NSURL>>,
        privacy: Privacy,
    ) {
        let size = bytes.length() as i64;
        let progress = NSProgress::discreteProgressWithTotalUnitCount(size);
        progress.setCompletedUnitCount(size);
        let one = Download {
            id: self.next_id(),
            name: file_name::safe(name),
            request: None,
            page,
            privacy,
            path: None,
            progress,
            at: now(),
            is_earlier: false,
            sender: None,
            state: State::Changing,
        };
        self.add(one.clone());
        let folder = self.ivars().folder.as_ref();
        let path = folder.and_then(|folder| self.free_path(folder, &one.name, one.id).ok());
        let written = path
            .as_ref()
            .map(|path| fs::write(unfinished(path), bytes.to_vec()));
        let one = Download { path, ..one };
        self.change(one.id, |new| new.path = one.path.clone());
        if let Some(Ok(())) = written {
            self.finish(&one);
            self.announce();
        } else {
            self.stop(one.id, Reason::Failed(CANNOT_SAVE), None);
        }
    }

    /// For the end of the run: nobody can continue them after it.
    pub fn discard_unfinished(&self) {
        discard(&self.ivars().list.borrow());
    }
}

impl Download {
    fn earlier(id: usize, file: Finished) -> Self {
        let size = file.size.try_into().unwrap_or(i64::MAX);
        let progress = NSProgress::discreteProgressWithTotalUnitCount(size);
        progress.setCompletedUnitCount(size);
        let from = file.from.as_deref().map(NSString::from_str);
        Self {
            id,
            name: name_of(&file.path),
            request: None,
            page: from.and_then(|from| NSURL::URLWithString(&from)),
            privacy: Privacy::Normal,
            path: Some(file.path),
            progress,
            at: file.at,
            is_earlier: true,
            sender: None,
            state: State::Done,
        }
    }

    /// `None` for one that has no file, and for the ones of a private tab.
    fn to_keep(&self) -> Option<Lasting<Finished>> {
        let path = self
            .path
            .clone()
            .filter(|_| matches!(self.state, State::Done))?;
        let from = self.url().or_else(|| self.page.clone());
        let from = from.and_then(|url| address_to_keep(&url.absoluteString()?.to_string()));
        self.privacy.lasting(Finished {
            path,
            from,
            size: self.received(),
            at: self.at,
        })
    }

    /// Whether nothing more happens to it on its own.
    pub fn is_over(&self) -> bool {
        matches!(self.state, State::Done | State::Stopped(..))
    }

    /// Whether the file is where it was saved.
    pub fn is_there(&self) -> bool {
        self.path.as_deref().is_some_and(is_there)
    }

    pub fn is_running(&self) -> bool {
        matches!(self.state, State::Running(..))
    }

    /// Whether it is stopped and can continue, or start again.
    pub fn can_go_on(&self) -> bool {
        let again = |request: &Retained<NSURLRequest>| !sends_a_form(request);
        match &self.state {
            State::Stopped(_, resume) => {
                resume.is_some() || self.request.as_ref().is_some_and(again)
            }
            _ => false,
        }
    }

    pub fn received(&self) -> u64 {
        self.progress.completedUnitCount().try_into().unwrap_or(0)
    }

    /// `None` when the server does not say it, or what it says makes no sense.
    pub fn total(&self) -> Option<u64> {
        let total = self.progress.totalUnitCount().try_into().ok()?;
        (total > 0 && total >= self.received()).then_some(total)
    }

    /// At the speed that it had until now.
    pub fn time_left(&self) -> Option<Duration> {
        let State::Running(_, start) = &self.state else {
            return None;
        };
        let new = self
            .received()
            .checked_sub(start.from)
            .filter(|new| *new > 0)?;
        let left = (self.total()? - self.received()) as f64;
        // A server can promise more than anybody could wait for.
        Duration::try_from_secs_f64(start.at.elapsed().as_secs_f64() * left / new as f64).ok()
    }

    /// The address that sent the file, when it has one on the web.
    fn url(&self) -> Option<Retained<NSURL>> {
        let asked = || self.request.as_ref().and_then(|request| request.URL());
        let url = self.sender.clone().or_else(asked);
        url.filter(|url| is_web(url))
    }

    /// The site of the file, or of the page that made it.
    pub fn site(&self) -> Option<String> {
        crate::sites::blocker::site(self.url().or_else(|| self.page.clone()).as_deref())
    }

    /// Makes macOS ask before it opens a program that came from the web, and the Finder say from where.
    fn mark(&self, file: &Path) {
        let marks = NSMutableDictionary::<NSString, AnyObject>::new();
        // The names of LaunchServices for `kLSQuarantine...`. It does not keep the addresses that it has names for.
        marks.insert(
            ns_string!("LSQuarantineType"),
            ns_string!("LSQuarantineTypeWebDownload"),
        );
        marks.insert(ns_string!("LSQuarantineAgentName"), ns_string!("Bruma"));
        if let Some(url) = NSURL::from_file_path(file) {
            // WebKit already made a mark without the name of the app. That one stays when this fails.
            // SAFETY: the property takes a dictionary with those keys.
            let _ = unsafe {
                url.setResourceValue_forKey_error(Some(&marks), NSURLQuarantinePropertiesKey)
            };
        }
        let page = self.page.clone().filter(|url| is_web(url));
        let from = [self.url(), page].into_iter().flatten();
        let from = from.filter_map(|url| url.absoluteString());
        let from: Vec<_> = from
            .map(|url| NSString::from_str(&without_password(&url.to_string())))
            .collect();
        let from = self.privacy.lasting(NSArray::from_retained_slice(&from));
        if let Some(from) = from {
            write_origin(file, &from);
        }
    }
}

impl Start {
    fn now(from: u64) -> Self {
        let at = Instant::now();
        Self { at, from }
    }
}

unsafe extern "C" {
    fn setxattr(
        path: *const c_char,
        name: *const c_char,
        value: *const c_void,
        size: usize,
        position: u32,
        options: c_int,
    ) -> c_int;
}

/// What the Finder shows as the origin of a file. A disk that cannot keep it does without.
fn write_origin(file: &Path, from: &Lasting<Retained<NSArray<NSString>>>) {
    // SAFETY: an array of strings can be in a property list.
    let list = unsafe {
        NSPropertyListSerialization::dataWithPropertyList_format_options_error(
            from,
            NSPropertyListFormat::BinaryFormat_v1_0,
            0,
        )
    };
    let path = CString::new(file.as_os_str().as_bytes());
    if let (Ok(list), Ok(path)) = (list, path) {
        let list = list.to_vec();
        let name = c"com.apple.metadata:kMDItemWhereFroms";
        // SAFETY: both strings end in null, and the size is the one of the value.
        unsafe {
            setxattr(
                path.as_ptr(),
                name.as_ptr(),
                list.as_ptr().cast(),
                list.len(),
                0,
                0,
            )
        };
    }
}

fn unfinished(path: &Path) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(UNFINISHED);
    path.into()
}

/// Where the file of a download waits while it is stopped. macOS empties this folder on its own.
fn set_aside(id: usize) -> PathBuf {
    env::temp_dir().join(format!("bruma-{}-{id}{UNFINISHED}", process::id()))
}

/// Deletes the files of the ones that did not finish.
fn discard(list: &[Download]) {
    for one in list {
        let file = match (&one.state, &one.path) {
            (State::Stopped(..), _) => set_aside(one.id),
            (State::Running(..) | State::Changing, Some(path)) => unfinished(path),
            _ => continue,
        };
        let _ = fs::remove_file(file);
    }
}

/// Also for a link that leads nowhere, which still takes the name.
fn is_there(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into()
}

/// The usual disk of a Mac takes `A` and `a` for the same name.
fn lower(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

pub fn is_web(url: &NSURL) -> bool {
    let scheme = url.scheme().unwrap_or_default().to_string();
    scheme == "http" || scheme == "https"
}

fn sends_a_form(request: &NSURLRequest) -> bool {
    let method = request.HTTPMethod();
    method.is_some_and(|method| method.to_string() != "GET")
}

/// What comes with an error is a page that explains it, and not the file.
fn check(response: &NSURLResponse) -> Result<(), Why> {
    let http = response.downcast_ref::<NSHTTPURLResponse>();
    match http.map(NSHTTPURLResponse::statusCode) {
        Some(404 | 410) => Err(Why::Known("downloads.not_on_server")),
        Some(status @ 400..) => Err(Why::Status(status)),
        _ => Ok(()),
    }
}

fn reason(error: &NSError) -> Reason {
    let is_url = error.domain().to_string() == "NSURLErrorDomain";
    let why = match error.code() {
        code if is_url && code == NSURLErrorCancelled => return Reason::Cancelled,
        code if is_url && code == NSURLErrorNotConnectedToInternet => {
            Why::Known("downloads.offline")
        }
        code if is_url && code == NSURLErrorNetworkConnectionLost => Why::Known("downloads.cut"),
        code if is_url
            && [
                NSURLErrorTimedOut,
                NSURLErrorCannotFindHost,
                NSURLErrorCannotConnectToHost,
            ]
            .contains(&code) =>
        {
            Why::Known("downloads.no_server")
        }
        code if is_url
            && (NSURLErrorDownloadDecodingFailedToComplete..=NSURLErrorCannotCreateFile)
                .contains(&code) =>
        {
            CANNOT_SAVE
        }
        _ => Why::Other(failure::reason(error)),
    };
    Reason::Failed(why)
}
