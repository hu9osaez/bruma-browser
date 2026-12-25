//! The pages of Bruma in a tab. They are native views over the page of the web, which stays empty below: no process, and
//! no bridge that a site could reach.

use std::mem;
use std::rc::Rc;

use objc2_app_kit::{NSResponder, NSView};
use objc2_web_kit::WKWebView;
use serde_json::Value;

use bruma_core::address::Address;
use bruma_core::address::inner::Inner;
use bruma_core::lasting::Privacy;
use bruma_core::tabs::Placement;

use crate::browser::Browser;
use crate::browser::command::Command;
use crate::downloads::page::DownloadsPage;
use crate::extensions::page::ExtensionsPage;
use crate::history::page::HistoryPage;
use crate::page::tab::{Asleep, Awake, Page, State, Tab};
use crate::private::notice::PrivatePage;
use crate::start::page::NewTab;
use crate::welcome;

/// What draws one of them. It lives as long as its tab shows it.
pub trait InnerPage {
    fn view(&self) -> &NSView;

    /// What it shows may not be true any more.
    fn refresh(&self) {}

    /// What gets the keys when the page comes to the front. `None` leaves them in the address.
    fn first(&self) -> Option<&NSResponder> {
        None
    }

    /// Goes to its own search. Returns false when it has none.
    fn search(&self) -> bool {
        false
    }

    /// Writes its texts again in the language of now. Returns false when nobody loses anything if it is drawn again.
    fn speak(&self) -> bool {
        false
    }

    /// What a test wants to know and nobody reads on the screen.
    fn state(&self) -> Value {
        Value::Null
    }
}

/// The page of Bruma where a tab began. All that WebKit has in the history of the tab came after it.
#[derive(Clone)]
pub struct Beginning {
    pub inner: Inner,
    pub place: Place,
    /// What was in the tab until somebody went home. It comes back with "Back".
    pub before: Option<Rc<Asleep>>,
}

#[derive(Clone)]
pub enum Place {
    Front {
        /// `None` until somebody sees the tab.
        drawn: Option<Rc<dyn InnerPage>>,
        /// What comes back with "Forward", after somebody came back here.
        next: Option<Rc<Asleep>>,
    },
    /// The web is in front.
    Behind,
}

impl Beginning {
    pub fn in_front(inner: Inner) -> Self {
        Self {
            inner,
            place: Place::Front {
                drawn: None,
                next: None,
            },
            before: None,
        }
    }

    pub fn behind(inner: Inner) -> Self {
        Self {
            inner,
            place: Place::Behind,
            before: None,
        }
    }

    /// The same with the web in front.
    pub fn at_rest(&self) -> Self {
        Self {
            before: self.before.clone(),
            ..Self::behind(self.inner)
        }
    }
}

impl Awake {
    /// The page of Bruma that it shows.
    pub fn inner(&self) -> Option<Inner> {
        let beginning = self.beginning.as_ref()?;
        matches!(beginning.place, Place::Front { .. }).then_some(beginning.inner)
    }

    fn drawn(&self) -> Option<Rc<dyn InnerPage>> {
        match &self.beginning.as_ref()?.place {
            Place::Front { drawn, .. } => drawn.clone(),
            Place::Behind => None,
        }
    }
}

fn draw(inner: Inner, privacy: Privacy, browser: &Browser) -> Rc<dyn InnerPage> {
    match inner {
        Inner::Extensions => Rc::new(ExtensionsPage::new(browser)),
        Inner::History => Rc::new(HistoryPage::new(browser)),
        Inner::Downloads => Rc::new(DownloadsPage::new(browser)),
        Inner::Welcome => Rc::new(welcome::Page::new(browser)),
        Inner::NewTab if privacy == Privacy::Private => Rc::new(PrivatePage::new(browser)),
        Inner::NewTab => Rc::new(NewTab::new(browser)),
    }
}

impl Browser {
    /// The page of Bruma that the tab of `page` shows.
    pub fn inner_of(&self, page: &WKWebView) -> Option<Inner> {
        self.awake(page, |awake| awake.inner()).flatten()
    }

    /// The one in front, once it is drawn.
    pub fn front_inner(&self) -> Option<Rc<dyn InnerPage>> {
        self.awake(&self.page(), |awake| awake.drawn()).flatten()
    }

    /// Goes to the tab that has it, or opens it in front. An empty tab becomes it.
    pub fn open_inner(&self, inner: Inner) {
        let is_it = |tab: &Tab| tab.as_awake().and_then(Awake::inner) == Some(inner);
        let there = self.tabs().0.iter().position(is_it);
        if let Some(index) = there.filter(|_| inner != Inner::NewTab) {
            self.change_tabs(|tabs| tabs.select(index));
            return;
        }
        let page = self.page();
        let is_free = self.inner_of(&page) == Some(Inner::NewTab)
            && self.privacy_of(&page) == Privacy::Normal
            && unsafe { page.URL() }.is_none();
        if !is_free {
            self.open_url(None, Placement::Last);
        }
        self.begin(&self.page(), Beginning::in_front(inner));
    }

    pub fn begin(&self, page: &WKWebView, beginning: Beginning) {
        // Outlives the borrow, because a view that goes away can call the browser.
        let old = self.awake(page, |awake| awake.beginning.replace(beginning));
        erase(old.flatten(), page);
    }

    /// Draws the page of Bruma of the tab in front, if it is the turn of one. Safe to call at any time.
    pub fn show_inner(&self, page: &Page) {
        let Some(inner) = self.inner_of(page) else {
            return;
        };
        if let Some(drawn) = self.awake(page, |awake| awake.drawn()).flatten() {
            // Another tab may have had it meanwhile.
            put(drawn.view(), page);
            return;
        }
        let new = draw(inner, self.privacy_of(page), self);
        put(new.view(), page);
        self.awake(page, |awake| {
            if let Some(Beginning {
                place: Place::Front { drawn, .. },
                ..
            }) = &mut awake.beginning
            {
                *drawn = Some(new);
            }
        });
        if inner != Inner::NewTab {
            self.focus_page();
        }
    }

    /// Something of the web arrived in the tab.
    pub fn leave_inner(&self, page: &WKWebView) {
        let left = self.awake(page, |awake| {
            let beginning = awake.beginning.as_mut()?;
            let place = mem::replace(&mut beginning.place, Place::Behind);
            Some(Beginning {
                place,
                ..Beginning::behind(beginning.inner)
            })
        });
        let had_keys = self.front_inner_has_keys(left.as_ref().and_then(Option::as_ref));
        erase(left.flatten(), page);
        if had_keys {
            self.focus_page();
        }
    }

    /// Whether the keys go to something inside the page of `beginning`, which would take them with it.
    fn front_inner_has_keys(&self, beginning: Option<&Beginning>) -> bool {
        let Some(Place::Front {
            drawn: Some(drawn), ..
        }) = beginning.map(|it| &it.place)
        else {
            return false;
        };
        let focus = self.window().firstResponder();
        let focus = focus.and_then(|focus| focus.downcast::<NSView>().ok());
        focus.is_some_and(|focus| focus.isDescendantOf(drawn.view()))
    }

    /// Whether "Back" goes to the page of Bruma where the tab began.
    pub fn can_return_to_inner(&self, page: &WKWebView) -> bool {
        let is_behind = |awake: &mut Awake| {
            let beginning = awake.beginning.as_ref();
            beginning.is_some_and(|beginning| matches!(beginning.place, Place::Behind))
        };
        !unsafe { page.canGoBack() } && self.awake(page, is_behind) == Some(true)
    }

    /// What was in the tab waits asleep for "Forward", so nothing of it goes on where nobody sees it.
    pub fn return_to_inner(&self, page: &Page) -> bool {
        if !self.can_return_to_inner(page) {
            return false;
        }
        let is_own = |tab: &Tab| tab.page().is_some_and(|own| own == page);
        let Some(next) = self
            .tabs()
            .0
            .iter()
            .find(|tab| is_own(tab))
            .map(Tab::asleep)
        else {
            return false;
        };
        let Some(beginning) = next.beginning.clone() else {
            return false;
        };
        let place = Place::Front {
            drawn: None,
            next: Some(Rc::new(next)),
        };
        self.start_again(page, Beginning { place, ..beginning });
        true
    }

    /// In a new page, because the old one would go on below.
    fn start_again(&self, page: &Page, beginning: Beginning) {
        let (new, extension) = self.make_page(None, self.privacy_of(page));
        self.adopt(&new);
        let mut awake = Awake::new(new, extension);
        awake.beginning = Some(beginning);
        self.replace(page, State::Awake(Box::new(awake)));
        self.retire(page);
    }

    /// Goes to the home of the person in the tab of `page`.
    pub fn go_home(&self, page: &Page) -> Result<(), &'static str> {
        let home = self.settings().now().home.goal();
        if home != Address::Inner(Inner::NewTab) {
            return self.run(Command::Go(home));
        }
        let is_there = self.url_of(page).is_none();
        if is_there {
            self.run(Command::EditAddress)
        } else if self.privacy_of(page) == Privacy::Private {
            self.run(Command::NewPrivateTab(None))
        } else {
            let tab = self.tabs();
            let before = Some(Rc::new(tab.0[tab.1].asleep()));
            let beginning = Beginning::in_front(Inner::NewTab);
            self.start_again(
                page,
                Beginning {
                    before,
                    ..beginning
                },
            );
            Ok(())
        }
    }

    /// Whether "Back" goes to what was in the tab before its page of Bruma.
    pub fn can_go_before_inner(&self, page: &WKWebView) -> bool {
        let has_before = |awake: &mut Awake| {
            let beginning = awake.beginning.as_ref().filter(|_| awake.inner().is_some());
            beginning.is_some_and(|beginning| beginning.before.is_some())
        };
        self.awake(page, has_before) == Some(true)
    }

    pub fn go_before_inner(&self, page: &Page) -> bool {
        if !self.can_go_before_inner(page) {
            return false;
        }
        let before = self.awake(page, |awake| awake.beginning.as_mut()?.before.take());
        self.put_back(page, before.flatten())
    }

    /// Wakes `asleep` in the tab of `page`. Returns false without one.
    fn put_back(&self, page: &Page, asleep: Option<Rc<Asleep>>) -> bool {
        let Some(asleep) = asleep else {
            return false;
        };
        self.replace(page, State::Asleep(Rc::unwrap_or_clone(asleep)));
        self.retire(page);
        true
    }

    pub fn can_go_on_from_inner(&self, page: &WKWebView) -> bool {
        let has_next = |awake: &mut Awake| {
            let beginning = awake.beginning.as_ref();
            beginning.is_some_and(|it| matches!(it.place, Place::Front { next: Some(_), .. }))
        };
        self.awake(page, has_next) == Some(true)
    }

    pub fn go_on_from_inner(&self, page: &Page) -> bool {
        let next = self.awake(page, |awake| match &mut awake.beginning.as_mut()?.place {
            Place::Front { next, .. } => next.take(),
            Place::Behind => None,
        });
        self.put_back(page, next.flatten())
    }

    /// The pages of Bruma have the texts of another language. Each one is drawn again when somebody sees it.
    pub fn draw_inner_again(&self) {
        for tab in self.tabs().0 {
            let Some(page) = tab.page() else {
                continue;
            };
            let drawn = self.awake(page, |awake| awake.drawn()).flatten();
            if drawn.is_none_or(|drawn| drawn.speak()) {
                continue;
            }
            let old = self.awake(page, |awake| match &mut awake.beginning.as_mut()?.place {
                Place::Front { drawn, .. } => drawn.take(),
                Place::Behind => None,
            });
            if let Some(old) = old.flatten().filter(|old| is_in(old.view(), page)) {
                old.view().removeFromSuperview();
            }
        }
    }

    /// Every tab with that page of Bruma shows what there is now.
    pub fn inner_changed(&self, inner: Inner) {
        for tab in self.tabs().0 {
            let own = tab.as_awake().filter(|awake| awake.inner() == Some(inner));
            if let Some(drawn) = own.and_then(Awake::drawn) {
                drawn.refresh();
            }
        }
    }
}

fn is_in(view: &NSView, page: &WKWebView) -> bool {
    // SAFETY: a view that has another one lives.
    unsafe { view.superview() }.is_some_and(|place| *place == **page)
}

fn put(view: &NSView, page: &WKWebView) {
    if !is_in(view, page) {
        view.setFrame(page.bounds());
        page.addSubview(view);
    }
}

/// Takes it from `page`. It may be already in another tab.
fn erase(beginning: Option<Beginning>, page: &WKWebView) {
    if let Some(Beginning {
        place: Place::Front {
            drawn: Some(drawn), ..
        },
        ..
    }) = beginning
        && is_in(drawn.view(), page)
    {
        drawn.view().removeFromSuperview();
    }
}
