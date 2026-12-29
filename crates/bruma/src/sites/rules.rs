//! What happens in the browser when the person decides something for a site.

use std::borrow::Cow;
use std::rc::Rc;

use objc2::Message;
use objc2_foundation::NSURL;
use objc2_web_kit::WKWebView;

use bruma_core::lasting::Privacy;
use bruma_core::sites::zooms::Zooms;
use bruma_core::sites::{Rule, Sites};

use crate::browser::Browser;
use crate::page::dialogs::Question;
use crate::page::sleep::Leaves;
use crate::page::tab::{Page, State, Tab, extension_of};
use crate::sites::blocker;

/// What the switch of `rule` says next to it.
pub fn title(rule: Rule) -> Cow<'static, str> {
    match rule {
        Rule::ShowsAds => t!("sites.block_ads"),
        Rule::StaysAwake => t!("sites.keep_awake"),
        Rule::OpensWindows => t!("sites.allow_windows"),
    }
}

/// Whether that switch is on for `site`.
pub fn is_on(sites: &Sites, site: &str, rule: Rule) -> bool {
    sites.has(site, rule) != (rule == Rule::ShowsAds)
}

fn site_at(url: Option<&NSURL>, is_error: bool) -> Result<String, &'static str> {
    if url.is_none() {
        Err("sites.no_page")
    } else if is_error {
        Err("sites.is_error")
    } else if extension_of(url).is_some() {
        Err("sites.is_extension")
    } else {
        blocker::site(url).ok_or("sites.is_none")
    }
}

impl Tab {
    /// Its site, or the name of the text that says why it has none. The same while it sleeps.
    pub fn site(&self) -> Result<String, &'static str> {
        site_at(self.address().as_deref(), self.is_error())
    }
}

impl Browser {
    /// The site of `page`, or the name of the text that says why it has none.
    pub fn site_of(&self, page: &WKWebView) -> Result<String, &'static str> {
        let is_error = self.awake(page, |awake| {
            let document = awake.document.as_ref();
            document.is_some_and(|document| document.is_error)
        });
        site_at(self.url_of(page).as_deref(), is_error == Some(true))
    }

    /// Whether the site of `page` has `rule`.
    pub fn site_has(&self, page: &WKWebView, rule: Rule) -> bool {
        self.rule_at(self.url_of(page).as_deref(), self.privacy_of(page), rule)
    }

    /// Whether the site of `url` has `rule` in the tabs of that kind.
    pub fn rule_at(&self, url: Option<&NSURL>, privacy: Privacy, rule: Rule) -> bool {
        let site = blocker::site(url);
        site.is_some_and(|site| self.with_sites(privacy, |sites| sites.has(&site, rule)))
    }

    /// For the tabs like the one where the person decides it.
    pub fn toggle_rule(&self, privacy: Privacy, site: &str, rule: Rule) {
        self.change_sites(privacy, site, &|sites| sites.toggle(site, rule));
    }

    pub fn forget_site(&self, site: &str) {
        self.change_zooms(Privacy::Normal, &|zooms| zooms.forget(site));
        self.change_sites(Privacy::Normal, site, &|sites| sites.forget(site));
    }

    /// For the whole site, and for the next times. A page without one only has it until it leaves.
    pub fn set_zoom(&self, page: &WKWebView, zoom: f64) {
        match self.site_of(page) {
            Ok(site) => {
                self.change_zooms(self.privacy_of(page), &|zooms| zooms.set(&site, zoom));
            }
            Err(_) => {
                unsafe { page.setPageZoom(zoom) };
                if self.is_front_page(page) {
                    self.place_in_address();
                }
            }
        }
    }

    /// For the tabs like the one where the person decides it.
    fn change_zooms(&self, privacy: Privacy, change: &dyn Fn(&mut Zooms)) {
        self.decide_zoom(privacy, change);
        for page in self.tabs().0.iter().filter_map(Tab::page) {
            self.zoom_as_its_site(page);
        }
        self.place_in_address();
        self.settings_changed();
    }

    /// For a page that just arrived too. One without a site stays as it is.
    pub fn zoom_as_its_site(&self, page: &WKWebView) {
        if let Ok(site) = self.site_of(page) {
            let zoom = self.zoom_of(self.privacy_of(page), &site);
            unsafe { page.setPageZoom(zoom) };
        }
    }

    /// The page in front loads again when the change is about it. One behind goes to sleep when it loses nothing with that,
    /// and wakes up with the change. The others have it the next time that they load.
    fn change_sites(&self, privacy: Privacy, site: &str, change: &dyn Fn(&mut Sites)) {
        let (tabs, active) = self.tabs();
        let awake = |state| match state {
            State::Awake(awake) => Some(awake),
            State::Asleep(_) => None,
        };
        let tabs = tabs.into_iter().enumerate();
        let pages = tabs.filter_map(|(index, tab)| Some((index, awake(tab.state)?)));
        let pages: Vec<_> = pages
            .map(|(index, awake)| {
                let now = self.blocking(&awake.page);
                (index, awake, now)
            })
            .collect();
        self.decide(privacy, site, change);
        for (index, awake, before) in pages {
            let page = &awake.page;
            if self.blocking(page) == before {
                continue;
            }
            self.treat(page);
            if index == active {
                self.load_again(page);
            } else if !self.site_has(page, Rule::StaysAwake) {
                self.sleep_if_safe(page.clone(), awake.used, Leaves::Look, Rc::new(|_| ()));
            }
        }
        self.let_rest();
        self.settings_changed();
    }

    /// Asks first when that would lose what somebody wrote.
    fn load_again(&self, page: &Page) {
        let (this, page) = (self.retain(), page.clone());
        let asked = page.clone();
        let answer = move |unsent| {
            let page = page.clone();
            if !unsent {
                unsafe { page.reload() };
                return;
            }
            let question = Question {
                title: t!("sites.ask_reload").into(),
                detail: &say!("sites.ask_reload_detail"),
                accept: &t!("sites.reload"),
                can_refuse: true,
                field: None,
            };
            this.ask(&page.clone(), question, move |answer| {
                if answer.is_some() {
                    unsafe { page.reload() };
                }
            });
        };
        self.find_unsent(&asked, Rc::new(answer));
    }
}
