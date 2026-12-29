//! What sounds and what is muted. `bruma_core::tabs::mute` decides, and this tells the pages.
//! WebKit has no public way to do either: without its private one nothing is muted and nothing is said to play.

use objc2::runtime::NSObjectProtocol;
use objc2::{msg_send, sel};
use objc2_foundation::NSUInteger;
use objc2_web_kit::WKWebView;

use bruma_core::lasting::Privacy;
use bruma_core::tabs::mute::MutedHosts;

use crate::browser::{Browser, NO_TAB};
use crate::page::tab::{State, Tab, url_on_screen};
use crate::sites::blocker;
use crate::strip::picture::Sound;

/// The key that WebKit changes when a page starts or stops making sound.
pub const PLAYING: &str = "_isPlayingAudio";
/// Of `_WKMediaMutedState`. The other bits are for the camera, the microphone and the screen.
const AUDIO: NSUInteger = 1;

pub fn says_when_it_plays(page: &WKWebView) -> bool {
    page.respondsToSelector(sel!(_isPlayingAudio))
}

/// Also while it is muted. Without an answer it is not, unlike in `sleep`, which would rather keep the tab awake.
fn is_playing(page: &WKWebView) -> bool {
    // SAFETY: it takes nothing and returns a boolean.
    says_when_it_plays(page) && unsafe { msg_send![page, _isPlayingAudio] }
}

fn can_mute(page: &WKWebView) -> bool {
    page.respondsToSelector(sel!(_mediaMutedState)) && page.respondsToSelector(sel!(_setPageMuted:))
}

/// `None` when this WebKit cannot say.
pub fn is_muted(page: &WKWebView) -> Option<bool> {
    // SAFETY: it takes nothing and returns a set of options.
    let state = || -> NSUInteger { unsafe { msg_send![page, _mediaMutedState] } };
    can_mute(page).then(|| state() & AUDIO != 0)
}

fn set_muted(page: &WKWebView, muted: bool) {
    if is_muted(page).is_none_or(|now| now == muted) {
        return;
    }
    // SAFETY: the same options go there and back, and only the one of the audio changes.
    unsafe {
        let state: NSUInteger = msg_send![page, _mediaMutedState];
        let state = if muted { state | AUDIO } else { state & !AUDIO };
        let _: () = msg_send![page, _setPageMuted: state];
    }
}

impl Tab {
    /// The host of what it shows, or of what comes back when it wakes up. Only of the web, over http or https.
    pub fn host(&self) -> Option<String> {
        match &self.state {
            State::Awake(awake) => blocker::host(url_on_screen(&awake.page).as_deref())
                .or_else(|| awake.coming.clone()),
            State::Asleep(asleep) => blocker::host(asleep.url.as_deref()),
        }
    }
}

impl Browser {
    /// The sites muted for the tabs of that kind.
    pub fn with_muted<T>(&self, privacy: Privacy, look: impl FnOnce(&MutedHosts) -> T) -> T {
        if privacy == Privacy::Private
            && let Some(muted) = self.private().muted()
        {
            return look(&muted);
        }
        look(&self.muted().borrow())
    }

    fn silences(&self, tab: &Tab) -> bool {
        self.with_muted(tab.privacy, |muted| {
            let silences = |host: Option<&str>| tab.mute.silences(host, muted);
            match &tab.state {
                State::Awake(awake) => {
                    let shown = blocker::host(url_on_screen(&awake.page).as_deref());
                    // What is about to arrive may be muted before what it replaces leaves, never the other way.
                    let coming = awake.coming.as_deref();
                    silences(shown.as_deref()) || coming.is_some_and(|host| silences(Some(host)))
                }
                State::Asleep(_) => silences(tab.host().as_deref()),
            }
        })
    }

    /// Makes the page of `tab` as the person decided, and returns what the strip shows of it. Safe to call at any time.
    pub fn hush(&self, tab: &Tab) -> Sound {
        let muted = self.silences(tab);
        if let Some(page) = tab.page() {
            set_muted(page, muted);
        }
        if muted {
            Sound::Muted
        } else if tab.page().is_some_and(|page| is_playing(page)) {
            Sound::Playing
        } else {
            Sound::Quiet
        }
    }

    /// The same for a page that may not be in a tab yet, or any more.
    pub fn hush_page(&self, page: &WKWebView) {
        let tabs = self.tabs().0;
        if let Some(tab) = tabs.iter().find(|tab| {
            let own = tab.page();
            own.is_some_and(|own| std::ptr::eq(&**own, page))
        }) {
            self.hush(tab);
        }
    }

    /// A document of `host` is about to take the place of the one of `page`, and none of it may be heard if muted.
    /// `None` when it arrived or will not.
    pub fn set_coming(&self, page: &WKWebView, host: Option<String>) {
        self.awake(page, |awake| awake.coming = host);
        self.hush_page(page);
    }

    pub fn mute_tab(&self, index: usize, silent: bool) -> Result<(), &'static str> {
        let tab = self.tabs().0.into_iter().nth(index).ok_or(NO_TAB)?;
        if tab.page().is_some_and(|page| !can_mute(page)) {
            return Err("this WebKit cannot mute a page");
        }
        let (host, mut mute) = (tab.host(), tab.mute.clone());
        self.with_muted(tab.privacy, |muted| {
            mute.choose(silent, host.as_deref(), muted)
        });
        self.change_mutes(|own| {
            if own.web == tab.web {
                own.mute = mute.clone();
            }
        });
        Ok(())
    }

    /// For the tabs like the one where the person decides it, following `decide`: what they decide for the normal ones is
    /// for the private ones too, unless they already said something else there.
    pub fn mute_site(&self, privacy: Privacy, host: &str, silent: bool) {
        let before = self.muted().borrow().has(host);
        if privacy == Privacy::Normal {
            self.muted().borrow_mut().set(host, silent);
        }
        self.private().change_muted(|muted| {
            if privacy == Privacy::Private || muted.has(host) == before {
                muted.set(host, silent);
            }
        });
        self.change_mutes(|tab| {
            if !self.with_muted(tab.privacy, |muted| muted.has(host)) {
                tab.mute.site_unmuted(host);
            }
        });
    }

    /// `page` shows another document now.
    pub fn hush_arrival(&self, page: &WKWebView) {
        let host = blocker::host(url_on_screen(page).as_deref());
        self.change_mutes(|tab| {
            if tab.page().is_some_and(|own| std::ptr::eq(&**own, page)) {
                tab.mute.arrived_at(host.as_deref());
            }
        });
        self.hush_page(page);
    }
}
