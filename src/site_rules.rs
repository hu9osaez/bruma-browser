//! What happens in the browser when the person decides something for a site.

use std::rc::Rc;

use objc2_web_kit::WKWebView;

use crate::blocker::{self, Status};
use crate::browser::Browser;
use crate::quirks;
use crate::sites::{Rule, Sites};
use crate::tab::{State, extension_of};

/// What the switch of `rule` says next to it.
pub fn title(rule: Rule) -> &'static str {
    match rule {
        Rule::ShowsAds => "Bloquear anuncios",
        Rule::StaysAwake => "Mantener despierto",
        Rule::SeesChrome | Rule::SeesBruma => "Presentarse como Chrome",
    }
}

/// Whether that switch is on for `site`.
pub fn is_on(sites: &Sites, site: &str, rule: Rule) -> bool {
    quirks::applies(sites, site, rule) != (rule == Rule::ShowsAds)
}

impl Browser {
    /// The site of `page`, or why it has none.
    pub fn site_of(&self, page: &WKWebView) -> Result<String, &'static str> {
        let url = unsafe { page.URL() };
        let is_error = self.awake(page, |awake| {
            let document = awake.document.as_ref();
            document.is_some_and(|document| document.is_error)
        });
        if url.is_none() {
            Err("Abre un sitio para ver y cambiar lo que Bruma hace en él.")
        } else if is_error == Some(true) {
            Err("Esta página no se pudo abrir.")
        } else if extension_of(url.as_deref()).is_some() {
            Err("Esta página es de una extensión.")
        } else {
            blocker::site(url.as_deref()).ok_or("Esta página no es de ningún sitio.")
        }
    }

    pub fn toggle_rule(&self, site: &str, rule: Rule) {
        self.change_sites(|sites| quirks::toggle(sites, site, rule));
    }

    pub fn forget_site(&self, site: &str) {
        self.change_sites(|sites| sites.forget(site));
    }

    /// The page in front loads again when the change is about it. One behind goes to sleep when it loses nothing with that,
    /// and wakes up with the change. The others have it the next time that they load.
    fn change_sites(&self, change: impl FnOnce(&mut Sites)) {
        let (tabs, active) = self.tabs();
        let awake = |state| match state {
            State::Awake(awake) => Some(awake),
            State::Asleep(_) => None,
        };
        let tabs = tabs.into_iter().enumerate();
        let pages = tabs.filter_map(|(index, tab)| Some((index, awake(tab.state)?)));
        let pages: Vec<_> = pages
            .map(|(index, awake)| {
                let now = self.treatment(&awake.page);
                (index, awake, now)
            })
            .collect();
        self.settings().change(|now| change(&mut now.sites));
        for (index, awake, before) in pages {
            let page = &awake.page;
            if self.treatment(page) == before {
                continue;
            }
            self.treat(page);
            if index == active {
                unsafe { page.reload() };
            } else if !self.site_has(page, Rule::StaysAwake) {
                self.sleep_if_safe(page.clone(), awake.used, Rc::new(|_| ()));
            }
        }
        self.settings_changed();
    }

    /// What a page has to load again for.
    fn treatment(&self, page: &WKWebView) -> (Status, bool) {
        (self.blocking(page), self.site_has(page, Rule::SeesChrome))
    }
}
