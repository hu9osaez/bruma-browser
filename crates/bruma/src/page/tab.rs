use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::{msg_send, sel};
use objc2_core_graphics::CGPDFDocument;
use objc2_foundation::*;
use objc2_web_kit::{WKFrameInfo, WKNavigation, WKWebView};

use bruma_core::address::inner::Inner;
use bruma_core::address::without_password;
use bruma_core::gesture::Gesture;
use bruma_core::lasting::{Lasting, Privacy};
use bruma_core::session::SavedTab;
use bruma_core::tabs::Member;
use bruma_core::tabs::memory::Left;
use bruma_core::tabs::mute::Mute;
use bruma_extensions::package::Id;

use crate::downloads::downloading::{Allowance, Due};
use crate::history::visits::Visit;
use crate::inner::Beginning;
use crate::page::certificate::Refused;
use crate::page::held::Row;
use crate::page::look::Look;
use crate::page::popups::Blocked;
use crate::page::site_icon::Icon;
use crate::page::web_tab::WebTab;
use crate::reader::{Probe, Reader};
use crate::sites::blocker::Status;
use crate::strip::picture::Mark;

/// How much of a title or an address the window shows. A page can write megabytes.
const LONGEST_LABEL: usize = 500;

/// The scheme that WebKit has for the pages of extensions.
pub const EXTENSION_SCHEME: &str = "webkit-extension";

pub type Page = Retained<WKWebView>;

#[derive(Clone)]
pub struct Tab {
    /// Who the tab is for extensions, whatever it holds.
    pub web: Retained<WebTab>,
    pub privacy: Privacy,
    pub state: State,
    /// When it was last in front, or opened. `None` for one of the last time that nobody has seen yet.
    pub seen: Option<Instant>,
    pub icon: Option<Icon>,
    /// Of this run only: neither the session nor another tab like it has it.
    pub mute: Mute,
}

#[derive(Clone)]
pub enum State {
    Awake(Box<Awake>),
    Asleep(Asleep),
}

/// What the person asked for.
#[derive(Clone)]
pub struct Going {
    pub navigation: Retained<WKNavigation>,
    /// To ask again when WebKit forgets it. `None` for a place in the history.
    pub request: Option<Retained<NSURLRequest>>,
    pub has_begun: bool,
}

impl Going {
    pub fn is(&self, navigation: Option<&WKNavigation>) -> bool {
        navigation.is_some_and(|other| std::ptr::eq(other, &*self.navigation))
    }
}

#[derive(Clone)]
pub struct Awake {
    pub page: Page,
    pub made_for: Option<Id>,
    /// When it stopped being in front, or opened behind.
    pub used: Instant,
    /// Whether the last navigation of the main frame sends a form.
    pub sending_form: bool,
    /// Bruma asked for the PDF inside an address that comes next: WebKit refuses the ones that a page asks for.
    pub asked_for_pdf: bool,
    /// Whether a form is being sent and its answer did not arrive yet.
    pub form_on_its_way: bool,
    /// Whether the history may have a password, or something else that somebody sent in a form.
    pub secret_in_history: bool,
    /// `None` until the first one loads, and after a crash.
    pub document: Option<Document>,
    pub left: Left,
    /// The load of an error page that did not arrive yet.
    pub failure: Option<Retained<WKNavigation>>,
    /// What is on the screen is the page of an error, which any site can copy.
    pub is_own: bool,
    pub visit: Visit,
    pub downloads: Allowance,
    /// What the main frame asked for last. `None` for a form, which nobody sends twice.
    pub request: Option<Retained<NSURLRequest>>,
    pub due: Option<Due>,
    /// How many times the main frame got a yes to go somewhere, and neither arrived nor failed.
    pub leaving: usize,
    pub titles: Titles,
    pub blocks: Option<Status>,
    pub gesture: Gesture,
    pub dialogs: Row,
    /// What the error page of the tab can let in.
    pub refused: Option<Box<Refused>>,
    /// Where the person is going, until something arrives. A page that goes somewhere on its own is not there yet.
    pub going: Option<Going>,
    /// Whether the page that opened this one can write in it before anything arrives.
    pub is_written_by_opener: bool,
    /// The page that opened this one with a script or a link, if it is still there.
    pub opener: Weak<WKWebView>,
    pub probe: Probe,
    /// While WebKit must not suspend the document, though nobody sees it.
    pub runs: Option<Rc<()>>,
    /// While somebody reads the article of the page.
    pub reader: Option<Retained<Reader>>,
    /// `None` for a tab that began with the web.
    pub beginning: Option<Beginning>,
    /// The host of a document that the main frame still has to show. See `Browser::set_coming`.
    pub coming: Option<String>,
}

#[derive(Clone, Default)]
pub struct Titles {
    since: Option<Instant>,
    count: usize,
}

impl Titles {
    /// As many as a page that loads, or that counts something, can need.
    const MOST: usize = 10;

    /// Whether there is room for another one.
    pub fn next(&mut self, now: Instant) -> bool {
        let is_old = |since: Instant| now.duration_since(since) >= Duration::from_secs(1);
        if self.since.is_none_or(is_old) {
            *self = Self {
                since: Some(now),
                count: 0,
            };
        }
        self.count += 1;
        self.count <= Self::MOST
    }
}

/// A page can make frames without end. One with this many counts as one with something to lose.
pub const MOST_EDITED: usize = 200;

/// What would be lost with the document that a page shows.
#[derive(Clone)]
pub struct Document {
    /// Whether its address is enough to load it again. The answer to a form would send the form again.
    pub can_return: bool,
    pub is_error: bool,
    pub since: Instant,
    /// The frames where something was edited, up to `MOST_EDITED`.
    pub edited: Vec<Retained<WKFrameInfo>>,
    /// Whether somebody gave it a file, which it may send piece by piece.
    pub has_files: bool,
    pub blocked: Blocked,
    /// How wide its icon is, in pixels. Zero until it arrives.
    pub icon: usize,
}

#[derive(Clone)]
pub struct Asleep {
    pub url: Option<Retained<NSURL>>,
    title: Retained<NSString>,
    zoom: f64,
    /// History, scroll and simple fields, as WebKit keeps them.
    state: Option<Retained<AnyObject>>,
    /// The same as in `Awake`.
    pub secret_in_history: bool,
    /// Whether something was already seen in the tab. Then what comes back in it is not a visit.
    pub was_visited: bool,
    /// The page of Bruma that goes before `url`, or that is there.
    pub beginning: Option<Beginning>,
    /// `None` for a tab that did not go to sleep in this run, such as the ones of the last time.
    pub slept: Option<Slept>,
}

#[derive(Clone)]
pub struct Slept {
    /// By the clock of the wall, because the other one stops while the Mac sleeps.
    pub since: SystemTime,
    pub look: Option<Rc<Look>>,
}

impl Awake {
    pub fn new(page: Page, extension: Option<Id>) -> Self {
        Self {
            page,
            made_for: extension,
            used: Instant::now(),
            sending_form: false,
            asked_for_pdf: false,
            form_on_its_way: false,
            secret_in_history: false,
            document: None,
            left: Left::default(),
            failure: None,
            is_own: false,
            visit: Visit::None,
            downloads: Allowance::default(),
            request: None,
            due: None,
            leaving: 0,
            titles: Titles::default(),
            blocks: None,
            gesture: Gesture::default(),
            dialogs: Row::default(),
            refused: None,
            going: None,
            is_written_by_opener: false,
            opener: Weak::default(),
            probe: Probe::default(),
            runs: None,
            reader: None,
            beginning: None,
            coming: None,
        }
    }

    /// The address of what the tab shows. The `URL` of a page is already the next one while a page that went there on its
    /// own is still on the screen, for as long as the other server wants.
    pub fn url(&self) -> Option<Retained<NSURL>> {
        let next = || unsafe { self.page.URL() };
        if let Some(going) = &self.going {
            // WebKit can take a while to say it, and the page on the screen is not it.
            let asked = || going.request.as_ref()?.URL();
            let is_there = |url: &Retained<NSURL>| Some(url) != url_on_screen(&self.page).as_ref();
            return next().filter(is_there).or_else(asked).or_else(next);
        }
        if let Some(inner) = self.inner_at_rest() {
            return address_of(inner);
        }
        url_on_screen(&self.page).or_else(|| next().filter(|_| !self.is_written_by_opener))
    }

    pub fn has_files(&self) -> bool {
        self.document.as_ref().is_some_and(|d| d.has_files)
    }

    pub fn is_failure(&self, navigation: &WKNavigation) -> bool {
        let failure = self.failure.as_deref();
        failure.is_some_and(|failure| std::ptr::eq(failure, navigation))
    }

    /// The page of Bruma that it shows, while nothing is on its way.
    fn inner_at_rest(&self) -> Option<Inner> {
        self.inner()
            .filter(|_| unsafe { self.page.URL() }.is_none())
    }
}

/// `None` for the new tab, whose address nobody needs to read.
fn address_of(inner: Inner) -> Option<Retained<NSURL>> {
    let address = NSString::from_str(&inner.address());
    NSURL::URLWithString(&address).filter(|_| inner != Inner::NewTab)
}

/// The new tab has none, as any other empty tab.
fn title_of(inner: Inner) -> Retained<NSString> {
    if inner == Inner::NewTab {
        NSString::new()
    } else {
        NSString::from_str(&inner.title())
    }
}

pub fn inner_at(url: Option<&NSURL>) -> Option<Inner> {
    Inner::from_address(&text(url).to_string())
}

/// `None` while nothing arrived.
pub fn url_on_screen(page: &WKWebView) -> Option<Retained<NSURL>> {
    if !page.respondsToSelector(sel!(_committedURL)) {
        return unsafe { page.URL() };
    }
    // SAFETY: the method takes nothing and returns a URL or null.
    unsafe { msg_send![page, _committedURL] }
}

/// A group comes back the next time, and its name would tell what was in it.
impl Member for Tab {
    fn joins_groups(&self) -> bool {
        !self.is_private()
    }
}

impl Tab {
    pub fn is_private(&self) -> bool {
        self.privacy == Privacy::Private
    }

    pub fn page(&self) -> Option<&Page> {
        self.as_awake().map(|awake| &awake.page)
    }

    pub fn as_awake(&self) -> Option<&Awake> {
        match &self.state {
            State::Awake(awake) => Some(awake),
            State::Asleep(_) => None,
        }
    }

    pub fn is_loading(&self) -> bool {
        self.page().is_some_and(|page| unsafe { page.isLoading() })
    }

    /// The zoom that a sleeping tab keeps for when it wakes.
    pub fn zoom(&self) -> Option<f64> {
        match &self.state {
            State::Asleep(asleep) => Some(asleep.zoom),
            State::Awake(_) => None,
        }
    }

    /// What the tab holds, or would hold, asleep.
    pub fn asleep(&self) -> Asleep {
        match &self.state {
            State::Awake(awake) => Asleep::new(awake),
            // Whoever takes it does not leave it waiting.
            State::Asleep(asleep) => Asleep {
                slept: None,
                ..asleep.clone()
            },
        }
    }

    /// `None` for a tab that no address brings back, and for a private one.
    pub fn to_saved(&self) -> Option<Lasting<SavedTab>> {
        let tab = self.privacy.lasting(self)?;
        let saved = tab.asleep().to_saved(tab.icon.as_ref())?;
        Some(tab.map(|_| saved))
    }

    pub fn extension(&self) -> Option<Id> {
        match &self.state {
            State::Awake(awake) => awake.made_for.clone(),
            State::Asleep(asleep) => extension_of(asleep.url.as_deref()),
        }
    }

    /// Of what it shows, or of what comes back when it wakes up. `None` for a tab where nothing was loaded.
    pub fn address(&self) -> Option<Retained<NSURL>> {
        match &self.state {
            State::Awake(awake) => awake.url(),
            State::Asleep(asleep) => asleep.url.clone(),
        }
    }

    /// The same as text. Empty for a tab where nothing was loaded.
    pub fn url(&self) -> Retained<NSString> {
        text(self.address().as_deref())
    }

    pub fn is_error(&self) -> bool {
        let document = self.as_awake().and_then(|awake| awake.document.as_ref());
        document.is_some_and(|document| document.is_error)
    }

    /// Whether something of the web is there, or on its way. No page of Bruma counts.
    pub fn has_web(&self) -> bool {
        match &self.state {
            State::Awake(awake) => unsafe { awake.page.URL() }.is_some(),
            State::Asleep(asleep) => !asleep.loads_nothing(),
        }
    }

    /// Whether it is an empty tab, where a page of Bruma can go.
    pub fn is_new(&self) -> bool {
        match &self.state {
            State::Awake(awake) => awake.inner_at_rest() == Some(Inner::NewTab),
            State::Asleep(asleep) => asleep.url.is_none(),
        }
    }

    /// Empty for a page without one.
    pub fn title(&self) -> Retained<NSString> {
        match &self.state {
            State::Awake(awake) => match awake.inner_at_rest() {
                Some(inner) => title_of(inner),
                None => title(&awake.page),
            },
            State::Asleep(asleep) => asleep.title.clone(),
        }
    }

    pub fn mark(&self) -> Mark {
        let url = self.address();
        if let Some(inner) = inner_at(url.as_deref()) {
            return Mark::Inner(inner);
        }
        match &self.icon {
            Some(icon) if icon.is_for(url.as_deref()) => Mark::Site(icon.clone()),
            _ if url.is_some() => Mark::Globe,
            _ => Mark::Nothing,
        }
    }

    pub fn label(&self) -> Retained<NSString> {
        let title = self.title();
        if title.length() > LONGEST_LABEL {
            let start = title
                .to_string()
                .chars()
                .take(LONGEST_LABEL)
                .collect::<String>();
            return NSString::from_str(&start);
        }
        if !title.is_empty() {
            return title;
        }
        let url = self.url();
        if url.is_empty() && self.is_private() {
            say!("common.private_tab")
        } else if url.is_empty() {
            say!("common.new_tab")
        } else {
            NSString::from_str(&address_to_show(&url.to_string()))
        }
    }
}

/// An address in place of a title, without who enters there: it looks like another server.
pub fn address_to_show(url: &str) -> String {
    without_password(url).chars().take(LONGEST_LABEL).collect()
}

impl Asleep {
    pub fn new(awake: &Awake) -> Self {
        let page = &awake.page;
        let beginning = awake.beginning.as_ref().map(Beginning::moved_behind);
        if let Some(inner) = awake.inner_at_rest() {
            return Self {
                title: title_of(inner),
                beginning,
                ..Self::at(address_of(inner))
            };
        }
        unsafe {
            Self {
                url: page.URL(),
                title: title(page),
                zoom: page.pageZoom(),
                // It does not say what a page could read, and WebKit gives the whole disk to a file that comes back with it.
                // With a PDF in it the tab loses the pages around it instead.
                state: page.interactionState().filter(|_| !has_pdf_file(page)),
                secret_in_history: awake.secret_in_history || awake.form_on_its_way,
                was_visited: awake.document.is_some(),
                beginning,
                slept: None,
            }
        }
    }

    /// Loads `url` when it wakes up. An empty tab without one.
    pub fn at(url: Option<Retained<NSURL>>) -> Self {
        Self {
            url,
            title: Retained::default(),
            zoom: 1.0,
            state: None,
            secret_in_history: false,
            was_visited: false,
            beginning: None,
            slept: None,
        }
    }

    /// The name until the page loads.
    pub fn with_title(mut self, title: &str) -> Self {
        self.title = NSString::from_str(title);
        self
    }

    pub fn from_saved(saved: &SavedTab) -> Option<Self> {
        let url = NSURL::URLWithString(&NSString::from_str(&saved.url))?;
        // Older versions kept the state of a PDF too. `Asleep::new` says why it has to go.
        let state = saved.state.as_ref().filter(|_| !is_pdf_file(&url));
        let state = state.map(|state| NSData::with_bytes(state));
        Some(Self {
            title: NSString::from_str(&saved.title),
            zoom: saved.zoom,
            state: state.map(Into::into),
            was_visited: true,
            ..Self::at(Some(url))
        })
    }

    /// `None` for a tab that no address brings back.
    fn to_saved(&self, icon: Option<&Icon>) -> Option<SavedTab> {
        // The next time it would be the welcome of somebody who already was here.
        if inner_at(self.url.as_deref()) == Some(Inner::Welcome) {
            return None;
        }
        // The address is the whole document, and nobody asked to keep it.
        if self.url.as_deref().is_some_and(is_pdf_inside) {
            return None;
        }
        // All of it is there in clear text.
        let state = self.state.as_ref().filter(|_| !self.secret_in_history);
        self.has_address().then(|| SavedTab {
            url: without_password(&text(self.url.as_deref()).to_string()),
            title: self.title.to_string(),
            zoom: self.zoom,
            state: state
                .and_then(|state| state.downcast_ref::<NSData>())
                .map(NSData::to_vec),
            icon: icon
                .filter(|icon| icon.is_for(self.url.as_deref()))
                .and_then(Icon::pixels),
            group: None,
            pinned: false,
        })
    }

    /// An empty tab and a page of Bruma ask nobody for anything, and they have no process.
    pub fn loads_nothing(&self) -> bool {
        self.url.is_none() || inner_at(self.url.as_deref()).is_some()
    }

    pub fn has_address(&self) -> bool {
        self.url.is_some() && !is_written_by_another(self.url.as_deref())
    }

    /// Where the tab begins once it is awake.
    pub fn to_beginning(&self) -> Option<Beginning> {
        let inner = match &self.url {
            None => Some(Inner::NewTab),
            Some(url) => inner_at(Some(url)),
        };
        let own = self.beginning.clone();
        let Some(inner) = inner else {
            return own;
        };
        Some(Beginning {
            before: own.and_then(|own| own.before),
            ..Beginning::in_front(inner)
        })
    }

    pub fn restore(&self, page: &WKWebView) {
        if inner_at(self.url.as_deref()).is_some() {
            return;
        }
        // SAFETY: the state comes from another page, maybe of another run.
        unsafe {
            page.setPageZoom(self.zoom);
            if let Some(state) = &self.state {
                page.setInteractionState(Some(state));
            }
            // A page that died before its first answer is not in the history.
            if let Some(url) = &self.url
                && page.URL().as_ref() != Some(url)
            {
                load(page, &NSURLRequest::requestWithURL(url));
            }
        }
    }
}

pub fn extension_of(url: Option<&NSURL>) -> Option<Id> {
    let is_page = |url: &&NSURL| {
        url.scheme()
            .is_some_and(|s| s.to_string() == EXTENSION_SCHEME)
    };
    Id::parse(&url.filter(is_page)?.host()?.to_string())
}

/// Another page fills in what `about:` and `blob:` show. A pop-up like that takes the address of its opener later on.
pub fn is_written_by_another(url: Option<&NSURL>) -> bool {
    url.and_then(|url| url.scheme())
        .is_some_and(|scheme| ["about", "blob"].contains(&scheme.to_string().as_str()))
}

/// Every load that can be a file goes through here. For one WebKit lets a page read the whole disk, and a PDF only needs
/// itself. A page may have its pictures anywhere, and after a PDF in the same tab WebKit takes its folder for allowed
/// unless it is asked.
pub fn load(page: &WKWebView, request: &NSURLRequest) -> Option<Retained<WKNavigation>> {
    match request.URL().filter(|url| url.isFileURL()) {
        Some(file) => {
            let disk = NSURL::fileURLWithPath(ns_string!("/"));
            let allowed = if is_pdf_file(&file) { &file } else { &disk };
            unsafe { page.loadFileURL_allowingReadAccessToURL(&file, allowed) }
        }
        None => unsafe { page.loadRequest(request) },
    }
}

pub fn is_pdf_file(url: &NSURL) -> bool {
    let kind = url.pathExtension().unwrap_or_default().to_string();
    url.isFileURL() && kind.eq_ignore_ascii_case("pdf")
}

/// WebKit shows nothing for one that is damaged, or for the page of an error that a site sends with the name of a PDF.
pub fn is_broken_pdf(url: &NSURL) -> bool {
    let is_there = || url.to_file_path().is_some_and(|path| path.exists());
    is_pdf_file(url) && is_there() && CGPDFDocument::with_url(Some(url.as_ref())).is_none()
}

/// In the page or in the ones before and after it.
fn has_pdf_file(page: &WKWebView) -> bool {
    // SAFETY: plain getters.
    unsafe {
        let list = page.backForwardList();
        let around = list.backList().into_iter().chain(list.forwardList());
        let urls = around.chain(list.currentItem()).map(|item| item.URL());
        urls.chain(page.URL()).any(|url| is_pdf_file(&url))
    }
}

/// Whether the address has a whole PDF in it, as `data:application/pdf;base64,…`.
pub fn is_pdf_inside(url: &NSURL) -> bool {
    if url.scheme().is_none_or(|own| own.to_string() != "data") {
        return false;
    }
    let inside = url.resourceSpecifier().unwrap_or_default().to_string();
    let kind = inside.split([';', ',']).next().unwrap_or_default();
    kind.trim().eq_ignore_ascii_case("application/pdf")
}

pub fn text(url: Option<&NSURL>) -> Retained<NSString> {
    url.and_then(|url| url.absoluteString()).unwrap_or_default()
}

pub fn has_password(url: Option<&NSURL>) -> bool {
    url.is_some_and(|url| url.user().is_some() || url.password().is_some())
}

/// A page that is coming back has no title yet, but its history does.
fn title(page: &WKWebView) -> Retained<NSString> {
    unsafe {
        let title = page.title().unwrap_or_default();
        if !title.is_empty() {
            return title;
        }
        // WebKit gives it no title, and its address begins with the folders, which hide the name in a tab.
        if let Some(file) = page.URL().filter(|url| is_pdf_file(url)) {
            return file.lastPathComponent().unwrap_or_default();
        }
        page.backForwardList()
            .currentItem()
            .filter(|item| Some(item.URL()) == page.URL())
            .and_then(|item| item.title())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_has_a_few_titles_in_a_second() {
        let (mut titles, start) = (Titles::default(), Instant::now());
        assert!((0..Titles::MOST).all(|_| titles.next(start)));
        assert!(!titles.next(start));
        assert!(!titles.next(start + Duration::from_millis(999)));
        assert!(titles.next(start + Duration::from_secs(1)));
    }
}
