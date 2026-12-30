//! What makes a download start, and what may stop it: the pages, the menus and the person.

use std::mem;
use std::ptr::{self, NonNull};
use std::time::Instant;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread, MainThreadOnly, Message};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::address::inner::Inner;
use bruma_core::tabs::Placement;

use crate::browser::Browser;
use crate::downloads::{Answer, Leaving, State, is_web};
use crate::page::actions::NOTHING_TO_SAVE;
use crate::page::dialogs::{Question, site};
use crate::page::tab::{self, Awake, Page};

/// What a page may download without asking.
#[derive(Clone, Debug, PartialEq)]
pub struct Allowance {
    /// Whether somebody opened the page or did something in it after its last download.
    acted: bool,
    /// Whether somebody ever did something in the page.
    is_used: bool,
    more: More,
}

/// A file that the main frame got as an answer. With the computer busy and a link to another site, WebKit can take it and
/// never begin: the process of the page that did not arrive ends before it hands the file over.
#[derive(Clone)]
pub enum Due {
    Waiting(Retained<NSURLRequest>),
    /// Bruma asked for it again.
    Replaced,
}

/// How long WebKit has to begin a download, in seconds.
const PATIENCE: f64 = 2.0;

/// The answer of a person is for the site that the question names, and for no other in the page.
#[derive(Clone, Debug, PartialEq)]
enum More {
    NotAsked,
    Asking(String),
    Yes(String),
    No,
}

#[derive(Debug, PartialEq)]
enum Verdict {
    Go,
    Ask,
    WaitForAnswer,
    Refuse,
}

impl Default for Allowance {
    fn default() -> Self {
        Self {
            acted: true,
            is_used: false,
            more: More::NotAsked,
        }
    }
}

impl Allowance {
    fn start(&mut self, site: &str) -> Verdict {
        if self.use_act() {
            return Verdict::Go;
        }
        match &self.more {
            More::Asking(asking) if asking == site => Verdict::WaitForAnswer,
            // Nobody reads two questions at once.
            More::Asking(_) | More::No => Verdict::Refuse,
            More::Yes(allowed) if allowed == site => Verdict::Go,
            More::NotAsked | More::Yes(_) => {
                self.more = More::Asking(site.into());
                Verdict::Ask
            }
        }
    }

    /// Whether somebody did something in the page that no other file used.
    pub fn use_act(&mut self) -> bool {
        mem::take(&mut self.acted)
    }

    /// Somebody did something in the page, so it may ask once more.
    fn act(&mut self) {
        self.acted = true;
        self.is_used = true;
        if self.more == More::No {
            self.more = More::NotAsked;
        }
    }

    fn answer(&mut self, yes: bool) {
        if let More::Asking(site) = &self.more {
            self.more = if yes {
                More::Yes(site.clone())
            } else {
                More::No
            };
        }
    }

    /// Another document is in the page. A no stays, or a page could ask again by loading itself. A question goes away on
    /// its own with the last one, and that is a no.
    pub fn leave(&mut self) {
        if matches!(self.more, More::Yes(_)) {
            self.more = More::NotAsked;
        }
    }
}

impl Browser {
    pub fn response_policy(
        &self,
        page: &WKWebView,
        answer: &WKNavigationResponse,
    ) -> WKNavigationResponsePolicy {
        let (can_show, response) = unsafe { (answer.canShowMIMEType(), answer.response()) };
        let http = response.downcast_ref::<NSHTTPURLResponse>();
        let disposition =
            http.and_then(|http| http.valueForHTTPHeaderField(ns_string!("Content-Disposition")));
        if can_show && !disposition.is_some_and(|value| is_attachment(&value.to_string())) {
            WKNavigationResponsePolicy::Allow
        } else if self.downloads().are_possible() {
            if unsafe { answer.isForMainFrame() } {
                self.awake(page, |awake| {
                    awake.due = awake.request.take().map(Due::Waiting)
                });
            }
            WKNavigationResponsePolicy::Download
        } else {
            WKNavigationResponsePolicy::Cancel
        }
    }

    /// For a link that is a file.
    pub fn download_policy(&self) -> WKNavigationActionPolicy {
        if self.downloads().are_possible() {
            WKNavigationActionPolicy::Download
        } else {
            WKNavigationActionPolicy::Cancel
        }
    }

    pub fn answer_downloads(
        &self,
        page: &WKWebView,
        answer: &WKNavigationResponse,
        download: &WKDownload,
    ) {
        let is_main = unsafe { answer.isForMainFrame() };
        let due = is_main.then(|| self.awake(page, |awake| awake.due.take()));
        if let Some(Some(Some(Due::Replaced))) = due {
            return unsafe { download.cancel(None) };
        }
        self.page_downloads(page, download);
    }

    /// The load of `page` ended without a page. When a file came instead, its download begins right after.
    pub fn wait_for_download(&self, page: &WKWebView) {
        let is_waiting = |awake: &mut Awake| matches!(awake.due, Some(Due::Waiting(_)));
        if self.awake(page, is_waiting) != Some(true) {
            return;
        }
        let (this, page) = (self.retain(), page.retain());
        let late = RcBlock::new(move |_| {
            let due = this.awake(&page, |awake| match awake.due.take() {
                Some(Due::Waiting(request)) => {
                    awake.due = Some(Due::Replaced);
                    Some(request)
                }
                due => {
                    awake.due = due;
                    None
                }
            });
            let Some(request) = due.flatten() else {
                return;
            };
            let (own, from) = (this.clone(), page.clone());
            let started = RcBlock::new(move |download: NonNull<WKDownload>| {
                // SAFETY: WebKit passes a valid object.
                own.page_downloads(&from, unsafe { download.as_ref() });
            });
            unsafe { page.startDownloadUsingRequest_completionHandler(&request, &started) };
        });
        // SAFETY: the main thread schedules the timer and runs it.
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(PATIENCE, false, &late) };
    }

    pub fn page_downloads(&self, page: &WKWebView, download: &WKDownload) {
        let (url, privacy) = (origin(page, download), self.privacy_of(page));
        // A page that is not in a tab any more had its last click there.
        let site = unsafe { site(&download.originatingFrame()) };
        let verdict = self.awake(page, |awake| awake.downloads.start(&site));
        match verdict.unwrap_or(Verdict::Go) {
            Verdict::Go => self.downloads().start(download, url, privacy, false),
            Verdict::WaitForAnswer => self.downloads().start(download, url, privacy, true),
            Verdict::Ask => {
                self.downloads().start(download, url, privacy, true);
                self.ask_for_more(page, &site);
            }
            Verdict::Refuse => unsafe { download.cancel(None) },
        }
        self.close_if_never_used(page);
    }

    fn ask_for_more(&self, page: &WKWebView, site: &str) {
        let question = Question {
            title: t!("downloads.more", site = site).into(),
            detail: &say!("downloads.more_detail"),
            accept: &t!("common.allow"),
            can_refuse: true,
            field: None,
        };
        let (this, asking) = (self.retain(), page.retain());
        let answered = move |answer: Answer| {
            let yes = answer == Answer::Yes;
            this.awake(&asking, |awake| awake.downloads.answer(yes));
            this.downloads().answer(&asking, answer);
        };
        if !self.can_ask(page) {
            return answered(Answer::Nobody);
        }
        self.show_for_page(&self.new_alert(&question), move |button| {
            answered(match button {
                Some(0) => Answer::Yes,
                Some(_) => Answer::No,
                None => Answer::Nobody,
            });
        });
    }

    /// A tab that opened only for a file goes away, and the one that opened it comes back.
    fn close_if_never_used(&self, page: &WKWebView) {
        let is_used = self.awake(page, |awake| awake.downloads.is_used);
        // One that another page wrote has no history either.
        let is_new =
            is_used == Some(false) && unsafe { page.backForwardList().currentItem() }.is_none();
        let (tabs, front) = self.tabs();
        let mut pages = tabs.iter().map(|tab| tab.page().map(|page| &**page));
        let Some(index) = pages.position(|own| own == Some(page)) else {
            return;
        };
        if !is_new || tabs.len() == 1 {
            return;
        }
        let opener = self.awake(page, |awake| awake.opener.load()).flatten();
        if index == front {
            let target = opener
                .and_then(|opener| {
                    let mut pages = tabs.iter().map(|tab| tab.page().map(|page| &**page));
                    pages.position(|own| own == Some(&*opener))
                })
                .filter(|target| *target != index)
                .or_else(|| index.checked_sub(1));
            if let Some(target) = target {
                self.change_tabs(|tabs| tabs.select(target));
            }
        }
        self.drop_tab(index);
    }

    pub fn person_downloads(&self, page: &WKWebView, download: &WKDownload) {
        if self.downloads().are_possible() {
            let (url, privacy) = (origin(page, download), self.privacy_of(page));
            self.downloads().start(download, url, privacy, false);
        } else {
            unsafe { download.cancel(None) };
        }
    }

    /// Notices every click and key in the window of the page in front, wherever it is: in full screen it has another one.
    /// The buttons at the side of a mouse end here, in any window.
    pub fn watch_actions(&self) {
        let this = self.retain();
        let handler = RcBlock::new(move |event: NonNull<NSEvent>| {
            // SAFETY: AppKit passes a valid event.
            let seen = unsafe { event.as_ref() };
            if this.take_side_button(seen) {
                return ptr::null_mut();
            }
            this.notice_event(seen);
            event.as_ptr()
        });
        let actions = NSEventMask::LeftMouseDown
            | NSEventMask::RightMouseDown
            | NSEventMask::OtherMouseDown
            | NSEventMask::LeftMouseUp
            | NSEventMask::OtherMouseUp
            | NSEventMask::KeyDown;
        // SAFETY: the handler gives back the event that it gets, or null.
        let monitor =
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(actions, &handler) };
        // It has to last as long as the app.
        mem::forget(monitor);

        // The menu of a page opens links too. No event comes from there.
        let this = self.retain();
        let chosen = RcBlock::new(move |note: NonNull<NSNotification>| {
            // SAFETY: AppKit passes a valid notification.
            let menu = unsafe { note.as_ref() }.object();
            let menu = menu.and_then(|menu| menu.downcast::<NSMenu>().ok());
            if menu.is_some_and(|menu| !is_in_menu_bar(&menu)) {
                this.person_pressed();
            }
        });
        // SAFETY: the notification comes on the main thread, where the browser lives.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSMenuWillSendActionNotification),
                None,
                None,
                &chosen,
            );
        }
    }

    fn notice_event(&self, event: &NSEvent) {
        let window = event.window(self.mtm());
        let Some(page) = self.front_page().filter(|_| window.is_some()) else {
            return;
        };
        // Over a page there can be its article.
        let view = self.view_of(&page);
        if view.window() != window {
            return;
        }
        let is_key = event.r#type() == NSEventType::KeyDown;
        let is_in_page = if is_key {
            let focus = window.and_then(|window| window.firstResponder());
            let focus = focus.and_then(|focus| focus.downcast::<NSView>().ok());
            !event.isARepeat() && focus.is_some_and(|focus| focus.isDescendantOf(&view))
        } else {
            let point = view.convertPoint_fromView(event.locationInWindow(), None);
            view.mouse_inRect(point, view.bounds())
        };
        if [NSEventType::LeftMouseUp, NSEventType::OtherMouseUp].contains(&event.r#type()) {
            self.awake(&page, |awake| awake.gesture.release(Instant::now()));
        } else if is_in_page {
            self.person_pressed();
        } else {
            self.person_acted();
        }
    }

    pub fn person_acted(&self) {
        if let Some(page) = self.front_page() {
            self.awake(&page, |awake| {
                awake.downloads.act();
                awake.gesture.act();
                awake.dialogs.end();
            });
        }
    }

    /// In the page in front, and not only in its window.
    pub fn person_pressed(&self) {
        self.person_acted();
        if let Some(page) = self.front_page() {
            self.awake(&page, |awake| awake.gesture.press(Instant::now()));
        }
    }

    /// The page in front when it has something to save, and whether its address is enough to load it again. A PDF of the
    /// disk is saved already.
    pub fn page_to_save(&self) -> Option<(Page, bool)> {
        let front = self.front();
        let can = self.downloads().are_possible();
        let awake = front.as_awake().filter(|_| can)?;
        if self
            .url_of(&awake.page)
            .is_some_and(|url| tab::is_pdf_file(&url))
        {
            return None;
        }
        Some((awake.page.clone(), awake.document.as_ref()?.can_return))
    }

    /// The file that the tab shows. The answer to a form has no address, so it comes from the page itself.
    pub fn save_page(&self) -> Result<(), &'static str> {
        let (page, has_address) = self.page_to_save().ok_or(NOTHING_TO_SAVE)?;
        let url = self.url_of(&page).ok_or(NOTHING_TO_SAVE)?;
        let (this, privacy) = (self.retain(), self.privacy_of(&page));
        if has_address && is_web(&url) {
            let from = url.clone();
            let started = RcBlock::new(move |download: NonNull<WKDownload>| {
                // SAFETY: WebKit passes a valid object.
                let download = unsafe { download.as_ref() };
                let from = Some(from.clone());
                this.downloads().start(download, from, privacy, false);
            });
            let request = NSURLRequest::requestWithURL(&url);
            unsafe { page.startDownloadUsingRequest_completionHandler(&request, &started) };
        } else {
            let asking = page.clone();
            let archived = RcBlock::new(move |archive: *mut NSData, _error: *mut NSError| {
                // SAFETY: WebKit passes a valid object or null.
                match unsafe { archive.as_ref() }.and_then(|archive| html(archive, &url)) {
                    Some((name, bytes)) => {
                        let from = Some(url.clone());
                        this.downloads().save(&name, &bytes, from, privacy);
                    }
                    None => this.say_not_saved(&asking),
                }
            });
            unsafe { page.createWebArchiveDataWithCompletionHandler(&archived) };
        }
        Ok(())
    }

    fn say_not_saved(&self, page: &WKWebView) {
        let question = Question {
            title: t!("downloads.cannot_save_page").into(),
            detail: &say!("downloads.cannot_save_page_detail"),
            accept: &t!("common.accept"),
            can_refuse: false,
            field: None,
        };
        self.ask(page, question, |_| ());
    }

    /// With a page that has the cookies of the tab where it started, and no others.
    pub fn resume_download(&self, id: usize) -> Result<(), &'static str> {
        let privacy = self.downloads().find(id)?.privacy;
        let front = self
            .front_page()
            .filter(|page| self.privacy_of(page) == privacy);
        let page = front.unwrap_or_else(|| self.make_page(None, privacy).0);
        self.downloads().resume(id, &page)
    }

    /// A PDF in a tab, as private as the one that it came from, and any other file in its app.
    pub fn open_download(&self, id: usize) -> Result<(), &'static str> {
        let one = self.downloads().find(id)?;
        let Ok(url) = self.finished_file(id) else {
            // Its row still offers it.
            self.downloads_changed();
            self.say_not_opened(&one.name, &t!("downloads.gone"));
            return Ok(());
        };
        if !tab::is_pdf_file(&url) {
            // When there is no app for it macOS says so, and lets the person choose one.
            let opened = NSWorkspace::sharedWorkspace().openURL(&url);
            return opened.then_some(()).ok_or("nothing can open it");
        }
        if tab::is_broken_pdf(&url) {
            self.say_not_opened(&one.name, &t!("downloads.broken_pdf"));
            return Ok(());
        }
        let request = NSURLRequest::requestWithURL(&url);
        self.load_in_new_page(&request, Placement::Front, one.privacy);
        self.sync();
        self.focus_page();
        Ok(())
    }

    pub fn say_not_opened(&self, name: &str, why: &str) {
        self.say_so(&t!("downloads.not_opened", name = name), why);
    }

    pub fn reveal_download(&self, id: usize) -> Result<(), &'static str> {
        let files = NSArray::from_retained_slice(&[self.finished_file(id)?]);
        NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&files);
        Ok(())
    }

    fn finished_file(&self, id: usize) -> Result<Retained<NSURL>, &'static str> {
        let one = self.downloads().find(id)?;
        let is_done = matches!(one.state, State::Done);
        let path = one.path.filter(|path| is_done && path.exists());
        path.and_then(NSURL::from_file_path).ok_or("no such file")
    }

    pub fn downloads_changed(&self) {
        if !self.has_private_tabs() {
            self.downloads().forget_private();
        }
        // It says first whether somebody sees them there.
        self.inner_changed(Inner::Downloads);
        self.download_list().refresh();
        self.refresh_dock();
    }

    /// For what ends Bruma with its window. It waits when somebody has to answer first.
    pub fn close_when_allowed(&self, close: fn(&Browser)) {
        // macOS does not let an app end while it prints or asks for a file, and Bruma would go on without its window.
        if self.window().attachedSheet().is_some() {
            return NSBeep();
        }
        let reply = self.ask_before_leaving(move |this, yes| {
            if yes {
                close(this);
            }
        });
        if reply == NSApplicationTerminateReply::TerminateNow {
            close(self);
        }
    }

    /// For a run that nobody watches.
    pub fn leave_without_asking(&self) {
        self.downloads().leaving().set(Leaving::Yes);
        NSApplication::sharedApplication(self.mtm()).terminate(None);
    }

    /// Whether Bruma can end now. When it is later, `answered` gets what the person says.
    pub fn ask_before_leaving(
        &self,
        answered: impl Fn(&Browser, bool) + 'static,
    ) -> NSApplicationTerminateReply {
        let leaving = self.downloads().leaving();
        let (running, stopped) = (self.downloads().running(), self.downloads().unfinished());
        match leaving.get() {
            Leaving::Asking => return NSApplicationTerminateReply::TerminateCancel,
            Leaving::No if running + stopped > 0 => leaving.set(Leaving::Asking),
            _ => return NSApplicationTerminateReply::TerminateNow,
        }
        let question = Question {
            title: match running {
                0 => many!("downloads.leave_stopped", stopped),
                _ => many!("downloads.leave_running", running),
            },
            detail: &say!("downloads.leave_detail"),
            accept: &t!("downloads.leave"),
            can_refuse: true,
            field: None,
        };
        let this = self.retain();
        self.show_sheet(question, move |answer| {
            let yes = answer.is_some();
            let leaving = if yes { Leaving::Yes } else { Leaving::No };
            this.downloads().leaving().set(leaving);
            answered(&this, yes);
        });
        NSApplicationTerminateReply::TerminateLater
    }
}

/// The page that has the link. In a new tab only the request knows it.
fn origin(page: &WKWebView, download: &WKDownload) -> Option<Retained<NSURL>> {
    unsafe {
        // The address of `page` can be the one of the file at this point.
        if let Some(item) = page.backForwardList().currentItem() {
            return Some(item.URL());
        }
        let request = download.originalRequest()?;
        NSURL::URLWithString(&*request.valueForHTTPHeaderField(ns_string!("Referer"))?)
    }
}

fn is_attachment(disposition: &str) -> bool {
    let kind = disposition.split(';').next().unwrap_or_default();
    kind.trim().eq_ignore_ascii_case("attachment")
}

/// The page of a web archive, with a name for it. For anything but HTML the archive has a page that WebKit made.
fn html(archive: &NSData, url: &NSURL) -> Option<(String, Retained<NSData>)> {
    // SAFETY: without a pointer it does not write the format.
    let archive = unsafe {
        NSPropertyListSerialization::propertyListWithData_options_format_error(
            archive,
            NSPropertyListReadOptions::empty(),
            std::ptr::null_mut(),
        )
    };
    let get = |from: &AnyObject, key: &str| {
        let from = from.downcast_ref::<NSDictionary>()?;
        from.objectForKey(&NSString::from_str(key))
    };
    let main = get(&*archive.ok()?, "WebMainResource")?;
    let bytes = get(&main, "WebResourceData")?.downcast::<NSData>().ok()?;
    let kind = get(&main, "WebResourceMIMEType")?.downcast::<NSString>();
    let kind = kind.ok().filter(|kind| kind.to_string() == "text/html")?;
    let response = NSURLResponse::initWithURL_MIMEType_expectedContentLength_textEncodingName(
        NSURLResponse::alloc(),
        url,
        Some(&kind),
        bytes.length() as NSInteger,
        None,
    );
    Some((response.suggestedFilename()?.to_string(), bytes))
}

fn is_in_menu_bar(menu: &NSMenu) -> bool {
    let bar = NSApplication::sharedApplication(menu.mtm()).mainMenu();
    let mut top = menu.retain();
    // SAFETY: a menu outlives the ones inside it.
    while let Some(above) = unsafe { top.supermenu() } {
        top = above;
    }
    Some(top) == bar
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_gets_one_download_for_each_action() {
        let mut page = Allowance::default();
        assert_eq!(page.start("a"), Verdict::Go);
        page.act();
        page.act();
        assert_eq!(page.start("a"), Verdict::Go);
        assert_eq!(page.start("a"), Verdict::Ask);
        assert_eq!(page.start("a"), Verdict::WaitForAnswer);
    }

    #[test]
    fn an_answer_is_only_for_the_site_in_the_question() {
        let mut page = Allowance::default();
        assert_eq!(
            (page.start("a"), page.start("a")),
            (Verdict::Go, Verdict::Ask)
        );
        assert_eq!(page.start("b"), Verdict::Refuse);
        page.answer(true);
        assert_eq!(
            (page.start("a"), page.start("b")),
            (Verdict::Go, Verdict::Ask)
        );
        page.answer(false);
        assert_eq!(
            (page.start("a"), page.start("b")),
            (Verdict::Refuse, Verdict::Refuse)
        );
    }

    #[test]
    fn an_answer_without_a_question_is_nothing() {
        let mut page = Allowance::default();
        assert_eq!(
            (page.start("a"), page.start("a")),
            (Verdict::Go, Verdict::Ask)
        );
        page.leave();
        page.answer(false);
        page.answer(true);
        assert_eq!(page.start("a"), Verdict::Refuse);
    }

    #[test]
    fn a_yes_ends_with_the_document() {
        let mut page = Allowance::default();
        assert_eq!(
            (page.start("a"), page.start("a")),
            (Verdict::Go, Verdict::Ask)
        );
        page.answer(true);
        assert_eq!(
            (page.start("a"), page.start("a")),
            (Verdict::Go, Verdict::Go)
        );
        page.leave();
        assert_eq!(page.start("a"), Verdict::Ask);
    }

    #[test]
    fn a_no_ends_when_somebody_does_something() {
        let mut page = Allowance::default();
        assert_eq!(
            (page.start("a"), page.start("a")),
            (Verdict::Go, Verdict::Ask)
        );
        page.answer(false);
        page.leave();
        assert_eq!(page.start("a"), Verdict::Refuse);
        page.act();
        assert_eq!(
            (page.start("a"), page.start("a")),
            (Verdict::Go, Verdict::Ask)
        );
    }

    #[test]
    fn only_an_attachment_is_not_for_the_page() {
        for (disposition, expected) in [
            ("attachment", true),
            (" Attachment ; filename=a.pdf", true),
            ("inline; filename=attachment.pdf", false),
            ("", false),
        ] {
            assert_eq!(is_attachment(disposition), expected, "{disposition}");
        }
    }
}
