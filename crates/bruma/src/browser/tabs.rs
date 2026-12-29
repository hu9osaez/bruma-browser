//! The tabs: opening, closing, changing and waking them.

use std::mem;
use std::ptr;
use std::time::Instant;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, msg_send};
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::address::inner::Inner;
use bruma_core::lasting::Privacy;
use bruma_core::tabs::mute::Mute;
use bruma_core::tabs::{Closed, Group, GroupId, Location, Placement, Tabs};
use bruma_extensions::package::Id;

use super::setup::new_page;
use super::{Browser, NO_GROUP, NO_TAB, OBSERVED};
use crate::history::visits::Visit;
use crate::inner::Beginning;
use crate::page::site_icon::{self, Icon};
use crate::page::sound;
use crate::page::tab::{Awake, Going, Page, State, Tab, extension_of};
use crate::page::web_tab::WebTab;
use crate::sites::blocker;

impl Browser {
    /// All the tabs as they are now, and the position of the one in front.
    pub fn tabs(&self) -> (Vec<Tab>, usize) {
        let tabs = self.ivars().tabs.borrow();
        (tabs.pages().cloned().collect(), tabs.active_index())
    }

    /// The groups as they are now, and the one of each tab.
    pub fn groups(&self) -> (Vec<Group>, Vec<Option<GroupId>>) {
        let tabs = self.ivars().tabs.borrow();
        let own = (0..tabs.len()).map(|index| tabs.group_of(index));
        (tabs.groups().to_vec(), own.collect())
    }

    pub fn pinned_count(&self) -> usize {
        self.ivars().tabs.borrow().pinned_count()
    }

    pub fn is_hidden(&self, index: usize) -> bool {
        self.ivars().tabs.borrow().is_hidden(index)
    }

    pub fn front_tab(&self) -> Retained<WebTab> {
        self.ivars().tabs.borrow().active().web.clone()
    }

    pub fn index_of(&self, web: &WebTab) -> Option<usize> {
        let tabs = self.ivars().tabs.borrow();
        tabs.pages().position(|tab| *tab.web == *web)
    }

    /// `None` when it is closed.
    pub fn tab(&self, web: &WebTab) -> Option<Tab> {
        let index = self.index_of(web)?;
        self.ivars().tabs.borrow().pages().nth(index).cloned()
    }

    /// What is known of the tab in front, awake or asleep.
    pub fn front(&self) -> Tab {
        self.ivars().tabs.borrow().active().clone()
    }

    /// The page in front. `None` while its tab sleeps.
    pub fn front_page(&self) -> Option<Page> {
        self.ivars().tabs.borrow().active().page().cloned()
    }

    pub fn is_front_page(&self, page: &WKWebView) -> bool {
        self.front_page().is_some_and(|front| *front == *page)
    }

    /// The page in front, which wakes up if it was asleep. Only for a person who asks for the page itself, or for what
    /// goes over it: whoever only looks at the tab does not want it to load.
    pub fn wake_front(&self) -> Page {
        let front = self.ivars().tabs.borrow().active_index();
        self.wake(front)
    }

    /// Nobody has to ask for a tab that loads nothing.
    pub(super) fn wake_empty_front(&self) {
        if let State::Asleep(asleep) = &self.front().state
            && asleep.loads_nothing()
        {
            self.wake_front();
        }
    }

    /// The page of a tab that exists.
    pub fn wake(&self, index: usize) -> Page {
        let tab = self.ivars().tabs.borrow().pages().nth(index).cloned();
        let tab = tab.expect("the tab exists");
        let asleep = match tab.state {
            State::Awake(awake) => return awake.page,
            State::Asleep(asleep) => asleep,
        };
        let (page, extension) = self.make_page(asleep.url.as_deref(), tab.privacy);
        // Nobody may see it half restored, so it comes before `adopt`.
        asleep.restore(&page);
        self.adopt(&page);
        let mut awake = Box::new(Awake::new(page.clone(), extension));
        awake.secret_in_history = asleep.secret_in_history;
        awake.visit = Visit::before(&asleep);
        // The empty tab is the only page of Bruma that a private one has.
        awake.beginning = asleep
            .to_beginning()
            .filter(|beginning| tab.privacy == Privacy::Normal || beginning.inner == Inner::NewTab);
        // Muted before anything of it can sound.
        awake.coming = blocker::host(asleep.url.as_deref());
        self.change_tabs(|tabs| tabs.page_mut(index).state = State::Awake(awake));
        self.hush_page(&page);
        page
    }

    /// A page that can load `url`: the ones of an extension only work with its own configuration, which no private tab has.
    pub fn make_page(&self, url: Option<&NSURL>, privacy: Privacy) -> (Page, Option<Id>) {
        let extension = extension_of(url).filter(|_| privacy == Privacy::Normal);
        let own = extension.and_then(|id| {
            let configuration = self.installed_extensions()?.configuration(&id)?;
            Some((configuration, id))
        });
        let (configuration, extension) = match own {
            Some((configuration, id)) => (configuration, Some(id)),
            None if privacy == Privacy::Private => (self.private_configuration(), None),
            None => (self.ivars().configuration.clone(), None),
        };
        let bounds = self.content().bounds();
        let page = new_page(&configuration, extension.as_ref(), bounds, self.mtm());
        (page, extension)
    }

    pub fn extension_of_page(&self, page: &WKWebView) -> Option<Id> {
        self.awake(page, |awake| awake.made_for.clone()).flatten()
    }

    /// Every change of order or of the tab in front goes through here: the one in front was in use until now.
    pub fn change_tabs<T>(&self, change: impl FnOnce(&mut Tabs<Tab>) -> T) -> T {
        let mut tabs = self.ivars().tabs.borrow_mut();
        let front = tabs.active_mut();
        front.seen = Some(Instant::now());
        if let State::Awake(awake) = &mut front.state {
            awake.used = Instant::now();
        }
        change(&mut tabs)
    }

    /// What each tab was asked about its sound is no change of order or of the tab in front.
    pub fn change_mutes(&self, change: impl FnMut(&mut Tab)) {
        self.ivars().tabs.borrow_mut().pages_mut().for_each(change);
    }

    /// `None` when it is not in a tab. Cheap enough for each request of a page.
    pub fn privacy_of_tab(&self, page: &WKWebView) -> Option<Privacy> {
        let tabs = self.ivars().tabs.borrow();
        let is_own = |tab: &&Tab| tab.page().is_some_and(|own| ptr::eq(&**own, page));
        tabs.pages().find(is_own).map(|tab| tab.privacy)
    }

    /// Changes what is known of a page. `None` when it is not in a tab any more.
    pub fn awake<T>(&self, page: &WKWebView, change: impl FnOnce(&mut Awake) -> T) -> Option<T> {
        let mut tabs = self.ivars().tabs.borrow_mut();
        let mut awake = tabs.pages_mut().filter_map(|tab| match &mut tab.state {
            State::Awake(awake) => Some(&mut **awake),
            State::Asleep(_) => None,
        });
        awake.find(|awake| ptr::eq(&*awake.page, page)).map(change)
    }

    /// The address of what `page` shows, which is not yet the one where it is going.
    pub fn url_of(&self, page: &WKWebView) -> Option<Retained<NSURL>> {
        let own = self.awake(page, |awake| awake.url());
        own.unwrap_or_else(|| unsafe { page.URL() })
    }

    /// The person takes `page` somewhere, so its address can say it at once.
    pub fn go(
        &self,
        page: &WKWebView,
        navigation: Option<Retained<WKNavigation>>,
        request: Option<Retained<NSURLRequest>>,
    ) {
        let going = navigation.map(|navigation| Going {
            navigation,
            request,
            has_begun: false,
        });
        self.awake(page, |awake| awake.going = going);
    }

    /// Changes what the tab of `page` holds. Returns false when there is none.
    pub fn replace(&self, page: &WKWebView, state: State) -> bool {
        // Outlives the borrow, because letting a page go calls WebKit.
        let _old = {
            let mut tabs = self.ivars().tabs.borrow_mut();
            let place = tabs
                .pages_mut()
                .find(|tab| tab.page().is_some_and(|p| ptr::eq(&**p, page)));
            match place {
                Some(place) => mem::replace(&mut place.state, state),
                None => return false,
            }
        };
        true
    }

    /// Changes what the tab in front holds, and gives back what it had, because letting a page go calls WebKit.
    pub fn replace_front(&self, state: State) -> State {
        self.change_tabs(|tabs| mem::replace(&mut tabs.active_mut().state, state))
    }

    pub fn change_icon(&self, page: &WKWebView, icon: Icon) {
        let mut tabs = self.ivars().tabs.borrow_mut();
        let own = tabs
            .pages_mut()
            .find(|tab| tab.page().is_some_and(|p| ptr::eq(&**p, page)));
        if let Some(tab) = own {
            tab.icon = Some(icon);
        }
    }

    pub(super) fn close(&self, index: usize) -> Result<(), &'static str> {
        let (closed, location) = self.change_tabs(|tabs| {
            let location = match tabs.location_of(index) {
                Some(Location::Pinned) => Location::Pinned,
                _ => Location::Regular(tabs.group_of(index).and_then(|id| tabs.group(id)).cloned()),
            };
            (tabs.close(index), location)
        });
        let closed = closed.ok_or(NO_TAB)?;
        match closed {
            Closed::Window => self.close_when_allowed(|this| {
                this.end_session();
                this.window().close();
            }),
            Closed::Page(tab) => {
                self.keep_closed(&tab, location);
                if let State::Awake(awake) = &tab.state {
                    self.retire(&awake.page);
                }
            }
        }
        Ok(())
    }

    pub(super) fn close_group(&self, id: GroupId) -> Result<(), &'static str> {
        let range = self.ivars().tabs.borrow().range(id).ok_or(NO_GROUP)?;
        // Whoever closes a group wants to go on. Without this the last tab would take the window with it.
        if range.len() == self.tabs().0.len() {
            self.open_url(None, Placement::Last);
        }
        for index in range.rev() {
            self.close(index)?;
        }
        Ok(())
    }

    /// For a tab that nobody would want back.
    pub fn drop_tab(&self, index: usize) {
        if let Some(Closed::Page(tab)) = self.change_tabs(|tabs| tabs.close(index))
            && let State::Awake(awake) = &tab.state
        {
            self.retire(&awake.page);
        }
        self.sync();
    }

    /// For what an extension closes: the last tab would take the browser with it.
    pub fn close_but_not_the_window(&self, web: &WebTab) {
        if self.tabs().0.len() == 1 {
            self.open_url(None, Placement::Last);
        }
        if let Some(index) = self.index_of(web) {
            let _ = self.close(index);
        }
        self.sync();
    }

    pub fn close_pages_of(&self, id: &Id) {
        for tab in self.tabs().0 {
            if tab.extension().as_ref() == Some(id) {
                self.close_but_not_the_window(&tab.web);
            }
        }
    }

    pub fn activate(&self, web: &WebTab) {
        if let Some(index) = self.index_of(web) {
            self.change_tabs(|tabs| tabs.select(index));
            self.sync();
        }
    }

    /// Lets go of a page that is not in a tab any more.
    pub fn retire(&self, page: &WKWebView) {
        self.refuse_held(page);
        for key in observed(page) {
            // SAFETY: `adopt` added this observer.
            unsafe { page.removeObserver_forKeyPath(self, &NSString::from_str(key)) };
        }
        page.removeFromSuperview();
    }

    /// An empty tab without a `url`. It is never private.
    pub fn open_url(&self, url: Option<&NSURL>, placement: Placement) -> Retained<WebTab> {
        let (page, extension) = self.make_page(url, Privacy::Normal);
        let web = self.open_tab(&page, extension, placement);
        match url {
            Some(url) => drop(unsafe { page.loadRequest(&NSURLRequest::requestWithURL(url)) }),
            None => self.begin(&page, Beginning::in_front(Inner::NewTab)),
        }
        web
    }

    pub fn load_in_new_page(&self, request: &NSURLRequest, placement: Placement, privacy: Privacy) {
        let (page, extension) = self.make_page(request.URL().as_deref(), privacy);
        self.open_tab(&page, extension, placement);
        unsafe { page.loadRequest(request) };
    }

    pub(super) fn open_page(
        &self,
        configuration: &WKWebViewConfiguration,
        extension: Option<Id>,
        placement: Placement,
    ) -> Page {
        let bounds = self.content().bounds();
        let page = new_page(configuration, extension.as_ref(), bounds, self.mtm());
        self.open_tab(&page, extension, placement);
        page
    }

    /// The tab is as private as `page`.
    pub fn open_tab(
        &self,
        page: &Page,
        extension: Option<Id>,
        placement: Placement,
    ) -> Retained<WebTab> {
        self.adopt(page);
        let state = State::Awake(Box::new(Awake::new(page.clone(), extension)));
        let tab = self.new_tab(state, self.privacy_of(page));
        let web = tab.web.clone();
        self.change_tabs(|tabs| tabs.open(tab, placement));
        web
    }

    /// Not in the window yet.
    pub fn new_tab(&self, state: State, privacy: Privacy) -> Tab {
        let web = WebTab::new(&self.ivars().web);
        let seen = matches!(state, State::Awake(_)).then(Instant::now);
        Tab {
            web,
            privacy,
            state,
            seen,
            icon: None,
            mute: Mute::default(),
        }
    }

    /// In the tab of `page`, which gets another page when this one cannot show it.
    pub fn load_in(&self, page: &WKWebView, request: &NSURLRequest) {
        let url = request.URL();
        if !self.needs_another_page(page, url.as_deref()) {
            unsafe { page.loadRequest(request) };
            return;
        }
        let (new, extension) = self.make_page(url.as_deref(), self.privacy_of(page));
        self.adopt(&new);
        let mut awake = Box::new(Awake::new(new.clone(), extension));
        let beginning = self.awake(page, |awake| {
            awake.beginning.as_ref().map(Beginning::moved_behind)
        });
        awake.beginning = beginning.flatten();
        if self.replace(page, State::Awake(awake)) {
            self.retire(page);
            self.hush_page(&new);
            unsafe { new.loadRequest(request) };
        } else {
            self.retire(&new);
        }
    }

    /// Pages that others fill in, like `about:blank`, stay where they are.
    pub(super) fn needs_another_page(&self, page: &WKWebView, url: Option<&NSURL>) -> bool {
        let extension = extension_of(url);
        let scheme = url.and_then(|url| url.scheme());
        let is_web =
            scheme.is_some_and(|scheme| ["http", "https"].contains(&scheme.to_string().as_str()));
        (is_web || extension.is_some()) && extension != self.extension_of_page(page)
    }

    pub fn adopt(&self, page: &WKWebView) {
        self.listen_to_edits(page);
        self.listen_to_store(page);
        site_icon::listen(page, self);
        if self.ivars().in_sight {
            // SAFETY: it takes a boolean and returns nothing. Only a test gets here.
            unsafe { msg_send![page, _setWindowOcclusionDetectionEnabled: false] }
        }
        // SAFETY: the browser lives as long as the app, and `retire` removes the observer.
        unsafe {
            page.setNavigationDelegate(Some(ProtocolObject::from_ref(self)));
            page.setUIDelegate(Some(ProtocolObject::from_ref(self)));
            for key in observed(page) {
                page.addObserver_forKeyPath_options_context(
                    self,
                    &NSString::from_str(key),
                    NSKeyValueObservingOptions::empty(),
                    ptr::null_mut(),
                );
            }
        }
    }
}

/// The keys of `page` that the window follows. The same for a page as long as it lives.
fn observed(page: &WKWebView) -> impl Iterator<Item = &'static str> {
    let playing = sound::says_when_it_plays(page).then_some(sound::PLAYING);
    OBSERVED.into_iter().chain(playing)
}
