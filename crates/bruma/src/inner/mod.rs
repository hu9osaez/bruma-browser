//! The pages of Bruma in a tab. They are native views over the page of the web, which stays empty below: no process, and
//! no bridge that a site could reach.

use std::mem;
use std::rc::Rc;

use objc2_app_kit::{
    NSAccessibility, NSLayoutPriorityDefaultLow, NSResponder, NSScrollView, NSSearchField,
    NSTextField, NSView,
};
use objc2_foundation::NSString;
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
use crate::ui::layout::activate;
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

    pub fn moved_behind(&self) -> Self {
        Self {
            before: self.before.clone(),
            ..Self::behind(self.inner)
        }
    }
}

impl Awake {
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
    pub fn inner_of(&self, page: &WKWebView) -> Option<Inner> {
        self.awake(page, |awake| awake.inner()).flatten()
    }

    pub fn front_inner(&self) -> Option<Rc<dyn InnerPage>> {
        self.front().as_awake()?.drawn()
    }

    /// Goes to the tab that has it, or opens it in front. An empty tab becomes it.
    pub fn open_inner(&self, inner: Inner) {
        let is_it = |tab: &Tab| tab.as_awake().and_then(Awake::inner) == Some(inner);
        let there = self.tabs().0.iter().position(is_it);
        if let Some(index) = there.filter(|_| inner != Inner::NewTab) {
            self.change_tabs(|tabs| tabs.select(index));
            return;
        }
        let front = self.front();
        if !front.is_new() || front.is_private() {
            self.open_url(None, Placement::Last);
        }
        // It is an empty one now, which loads nothing.
        self.begin(&self.wake_front(), Beginning::in_front(inner));
    }

    pub fn begin(&self, page: &WKWebView, beginning: Beginning) {
        // Outlives the borrow, because a view that goes away can call the browser.
        let old = self.awake(page, |awake| awake.beginning.replace(beginning));
        erase(old.flatten().map(|old| old.place), page);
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
            Some(mem::replace(&mut beginning.place, Place::Behind))
        });
        let left = left.flatten();
        let had_keys = self.front_inner_has_keys(left.as_ref());
        erase(left, page);
        if had_keys {
            self.focus_page();
        }
    }

    /// Whether the keys go to something inside the page of `place`, which would take them with it.
    fn front_inner_has_keys(&self, place: Option<&Place>) -> bool {
        let Some(Place::Front {
            drawn: Some(drawn), ..
        }) = place
        else {
            return false;
        };
        let focus = self.window().firstResponder();
        let focus = focus.and_then(|focus| focus.downcast::<NSView>().ok());
        focus.is_some_and(|focus| focus.isDescendantOf(drawn.view()))
    }

    pub fn can_return_to_inner(&self, page: &WKWebView) -> bool {
        let is_behind = |awake: &mut Awake| {
            let beginning = awake.beginning.as_ref();
            beginning.is_some_and(|beginning| matches!(beginning.place, Place::Behind))
        };
        !unsafe { page.canGoBack() } && self.awake(page, is_behind) == Some(true)
    }

    /// What was in the tab waits asleep for "Forward", so nothing of it goes on where nobody sees it.
    pub fn return_to_inner(&self, page: &Page) -> bool {
        let front = self.front();
        if front.page() != Some(page) || !self.can_return_to_inner(page) {
            return false;
        }
        let next = front.asleep();
        let Some(beginning) = next.beginning.clone() else {
            return false;
        };
        let place = Place::Front {
            drawn: None,
            next: Some(Rc::new(next)),
        };
        self.start_again(Beginning { place, ..beginning });
        true
    }

    /// The tab in front, in a new page, because the old one would go on below.
    fn start_again(&self, beginning: Beginning) {
        let (new, extension) = self.make_page(None, self.front().privacy);
        self.adopt(&new);
        let mut awake = Awake::new(new, extension);
        awake.beginning = Some(beginning);
        if let State::Awake(old) = self.replace_front(State::Awake(Box::new(awake))) {
            self.retire(&old.page);
        }
        // A page of Bruma is no host, so the tab left the one it had.
        let front = self.front_tab();
        self.change_mutes(|tab| {
            if tab.web == front {
                tab.mute.arrived_at(None);
            }
        });
    }

    /// Goes to the home of the person in the tab in front. One that sleeps does not have to wake up for that.
    pub fn go_home(&self) -> Result<(), &'static str> {
        let home = self.settings().now().home.goal();
        if home != Address::Inner(Inner::NewTab) {
            return self.run(Command::Go(home));
        }
        let front = self.front();
        if front.address().is_none() {
            self.run(Command::EditAddress)
        } else if front.is_private() {
            self.run(Command::NewPrivateTab(None))
        } else {
            self.start_again(Beginning {
                before: Some(Rc::new(front.asleep())),
                ..Beginning::in_front(Inner::NewTab)
            });
            Ok(())
        }
    }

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
        self.put_back(before.flatten())
    }

    fn put_back(&self, asleep: Option<Rc<Asleep>>) -> bool {
        let Some(asleep) = asleep else {
            return false;
        };
        let asleep = State::Asleep(Rc::unwrap_or_clone(asleep));
        if let State::Awake(old) = self.replace_front(asleep) {
            self.retire(&old.page);
        }
        self.wake_front();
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
        self.put_back(next.flatten())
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

    pub fn inner_changed(&self, inner: Inner) {
        for tab in self.tabs().0 {
            let own = tab.as_awake().filter(|awake| awake.inner() == Some(inner));
            if let Some(drawn) = own.and_then(Awake::drawn) {
                drawn.refresh();
            }
        }
    }
}

pub fn is_in(view: &NSView, parent: &NSView) -> bool {
    // SAFETY: a view that has another one lives.
    unsafe { view.superview() }.is_some_and(|own| *own == *parent)
}

fn put(view: &NSView, page: &WKWebView) {
    if !is_in(view, page) {
        view.setFrame(page.bounds());
        page.addSubview(view);
    }
}

/// `hint` is also its name for VoiceOver. It is narrower than `width` when there is no room for it.
pub fn set_search(search: &NSSearchField, hint: &NSString, width: f64) {
    search.setPlaceholderString(Some(hint));
    search.setAccessibilityLabel(Some(hint));
    let width = search.widthAnchor().constraintEqualToConstant(width);
    width.setPriority(NSLayoutPriorityDefaultLow);
    activate(&[width]);
}

/// The text of a list with nothing, in the middle of its place.
pub fn put_in_list(nothing: &NSTextField, ground: &NSView, scroll: &NSScrollView) {
    nothing.setTranslatesAutoresizingMaskIntoConstraints(false);
    ground.addSubview(nothing);
    let (across, down) = (nothing.centerXAnchor(), nothing.centerYAnchor());
    activate(&[
        across.constraintEqualToAnchor(&ground.centerXAnchor()),
        down.constraintEqualToAnchor(&scroll.centerYAnchor()),
    ]);
}

/// Takes it from `page`. It may be already in another tab.
fn erase(place: Option<Place>, page: &WKWebView) {
    if let Some(Place::Front {
        drawn: Some(drawn), ..
    }) = place
        && is_in(drawn.view(), page)
    {
        drawn.view().removeFromSuperview();
    }
}
