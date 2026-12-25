//! What the private tabs share, from the first one until the last one closes: a store in memory, that no other tab uses,
//! and what the person decides for the sites meanwhile.

pub mod notice;

use std::cell::RefCell;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{MainThreadOnly, msg_send, sel};
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::lasting::Privacy;
use bruma_core::sites::Sites;
use bruma_core::sites::zooms::Zooms;
use bruma_core::tabs::Placement;

use crate::browser::{Browser, new_configuration, use_proxy};
use crate::page::tab::Tab;
use crate::private::notice::PrivateNotice;

/// What `Browser` keeps for the private tabs.
pub struct Private {
    /// Local port of the proxy that every page uses, in an automated run.
    proxy: Option<u16>,
    /// `None` while there are no private tabs.
    shared: RefCell<Option<Shared>>,
    /// Only while an empty private tab is in front.
    notice: RefCell<Option<Retained<PrivateNotice>>>,
}

struct Shared {
    /// Without extensions, which only come with the configuration of the other tabs.
    configuration: Retained<WKWebViewConfiguration>,
    /// It starts as what the person decided for the other tabs.
    sites: Sites,
    zooms: Zooms,
}

impl Private {
    pub fn new(proxy: Option<u16>) -> Self {
        Self {
            proxy,
            shared: RefCell::default(),
            notice: RefCell::default(),
        }
    }

    /// Whether a person sees the text of an empty private tab.
    pub fn is_noticed(&self) -> bool {
        let notice = self.notice.borrow();
        notice
            .as_ref()
            .is_some_and(|notice| notice.window().is_some())
    }
}

/// Makes what a page can measure of this Mac, such as how it draws, different in each site and in each run, as Safari does
/// in its private windows. Otherwise a site could tell that a private tab and a normal one are of the same person.
fn blur(configuration: &WKWebViewConfiguration) {
    /// Of `_WKWebsiteNetworkConnectionIntegrityPolicy`.
    const FINGERPRINTS: usize = 1 << 6;
    let pages = unsafe { configuration.defaultWebpagePreferences() };
    if pages.respondsToSelector(sel!(_setNetworkConnectionIntegrityPolicy:)) {
        // SAFETY: it takes a set of options and returns nothing.
        unsafe { msg_send![&pages, _setNetworkConnectionIntegrityPolicy: FINGERPRINTS] }
    }
}

impl Browser {
    /// The one that the private pages start from, new when there were none.
    pub fn private_configuration(&self) -> Retained<WKWebViewConfiguration> {
        let private = self.private();
        if let Some(shared) = &*private.shared.borrow() {
            return shared.configuration.clone();
        }
        let store = unsafe { WKWebsiteDataStore::nonPersistentDataStore(self.mtm()) };
        use_proxy(&store, private.proxy);
        let configuration = new_configuration(self.mtm());
        unsafe { configuration.setWebsiteDataStore(&store) };
        blur(&configuration);
        private.shared.replace(Some(Shared {
            configuration: configuration.clone(),
            sites: self.settings().now().sites.clone().into_inner(),
            zooms: self.settings().now().zooms.clone().into_inner(),
        }));
        configuration
    }

    pub fn has_private_tabs(&self) -> bool {
        self.tabs().0.iter().any(Tab::is_private)
    }

    /// A page in no tab is as private as its store: something of it can arrive after its tab closed.
    pub fn privacy_of(&self, page: &WKWebView) -> Privacy {
        let tabs = self.tabs().0;
        let own = tabs
            .iter()
            .find(|tab| tab.page().is_some_and(|own| **own == *page));
        own.map_or_else(|| self.privacy_of_store(page), |tab| tab.privacy)
    }

    /// The pages of automated runs have a store in memory too, but it is another one.
    fn privacy_of_store(&self, page: &WKWebView) -> Privacy {
        let (own, normal) = unsafe {
            (
                page.configuration().websiteDataStore(),
                self.web_configuration().websiteDataStore(),
            )
        };
        if unsafe { own.isPersistent() } || own == normal {
            Privacy::Normal
        } else {
            Privacy::Private
        }
    }

    /// An empty one without a `url`.
    pub fn open_private(&self, request: Option<&NSURLRequest>) {
        let (page, extension) = self.make_page(None, Privacy::Private);
        self.open_tab(&page, extension, Placement::Last);
        if let Some(request) = request {
            unsafe { page.loadRequest(request) };
        }
    }

    /// Shows what the person decided for the sites in the tabs of that kind.
    pub fn with_sites<T>(&self, privacy: Privacy, look: impl FnOnce(&Sites) -> T) -> T {
        if privacy == Privacy::Private
            && let Some(shared) = &*self.private().shared.borrow()
        {
            return look(&shared.sites);
        }
        look(&self.settings().now().sites)
    }

    /// Changes what the person decided for `site`. What they decide in a private tab ends with the private tabs, and what
    /// they decide for the others is for these too, unless they already said something else there.
    pub fn decide(&self, privacy: Privacy, site: &str, change: &dyn Fn(&mut Sites)) {
        let before = self.settings().now().sites.clone();
        let mut after = before.clone().into_inner();
        change(&mut after);
        let lasting = privacy.lasting(after);
        let is_for_private = lasting.is_none();
        if let Some(after) = lasting {
            self.settings().change(|now| now.sites = after);
        }
        if let Some(shared) = &mut *self.private().shared.borrow_mut()
            && (is_for_private || shared.sites.agree(&before, site))
        {
            change(&mut shared.sites);
        }
    }

    pub fn zoom_of(&self, privacy: Privacy, site: &str) -> f64 {
        if privacy == Privacy::Private
            && let Some(shared) = &*self.private().shared.borrow()
        {
            return shared.zooms.of(site);
        }
        self.settings().now().zooms.of(site)
    }

    /// The private tabs start with the sizes of the others, and what the person changes there ends with them.
    pub fn decide_zoom(&self, privacy: Privacy, change: &dyn Fn(&mut Zooms)) {
        let mut after = self.settings().now().zooms.clone().into_inner();
        change(&mut after);
        if let Some(after) = privacy.lasting(after) {
            self.settings().change(|now| now.zooms = after);
        }
        if let Some(shared) = &mut *self.private().shared.borrow_mut() {
            change(&mut shared.zooms);
        }
    }

    /// Ends what the private tabs shared when none is left. Safe to call at any time.
    pub fn end_private(&self) {
        if self.private().shared.borrow().is_none() || self.has_private_tabs() {
            return;
        }
        let Some(shared) = self.private().shared.take() else {
            return;
        };
        // The store goes with its last page, but WebKit may take a while to let go of that one.
        unsafe {
            let store = shared.configuration.websiteDataStore();
            store.removeDataOfTypes_modifiedSince_completionHandler(
                &WKWebsiteDataStore::allWebsiteDataTypes(self.mtm()),
                &NSDate::distantPast(),
                &RcBlock::new(|| ()),
            );
        }
        self.downloads().forget_private();
        self.certificates().forget_private();
        self.forget_usage();
    }

    /// Says what private means over an empty private tab.
    pub fn show_private_notice(&self, page: &WKWebView) {
        let is_needed =
            self.privacy_of(page) == Privacy::Private && unsafe { page.URL() }.is_none();
        let private = self.private();
        if !is_needed {
            if let Some(notice) = private.notice.take() {
                notice.remove();
            }
            return;
        }
        let shown = private.notice.borrow().clone();
        let notice = shown.unwrap_or_else(|| {
            let notice = PrivateNotice::new(self.mtm());
            private.notice.replace(Some(notice.clone()));
            notice
        });
        notice.cover(page);
    }
}
