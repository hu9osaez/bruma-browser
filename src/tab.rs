//! A tab, and what it holds in each of its two states.

use std::time::Instant;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::*;
use objc2_web_kit::{WKFrameInfo, WKWebView};

pub type Page = Retained<WKWebView>;

#[derive(Clone)]
pub enum Tab {
    Awake(Awake),
    Asleep(Asleep),
}

#[derive(Clone)]
pub struct Awake {
    pub page: Page,
    /// When it stopped being in front, or opened behind.
    pub used: Instant,
    /// Whether the last navigation of the main frame sends a form.
    pub sending_form: bool,
    /// `None` until the first one loads, and after a crash.
    pub document: Option<Document>,
}

/// What would be lost with the document that a page shows.
#[derive(Clone)]
pub struct Document {
    /// Whether its address is enough to load it again. The answer to a form would send the form again.
    pub can_return: bool,
    /// The frames where something was edited.
    pub edited: Vec<Retained<WKFrameInfo>>,
}

#[derive(Clone)]
pub struct Asleep {
    url: Option<Retained<NSURL>>,
    title: Retained<NSString>,
    zoom: f64,
    /// History, scroll and simple fields, as WebKit keeps them.
    state: Option<Retained<AnyObject>>,
}

impl Tab {
    pub fn awake(page: Page) -> Self {
        Self::Awake(Awake {
            page,
            used: Instant::now(),
            sending_form: false,
            document: None,
        })
    }

    pub fn page(&self) -> Option<&Page> {
        match self {
            Self::Awake(awake) => Some(&awake.page),
            Self::Asleep(_) => None,
        }
    }

    /// Empty for a tab where nothing was loaded.
    pub fn url(&self) -> Retained<NSString> {
        match self {
            Self::Awake(awake) => url(&awake.page),
            Self::Asleep(asleep) => text(asleep.url.as_deref()),
        }
    }

    /// Empty for a page without one.
    pub fn title(&self) -> Retained<NSString> {
        match self {
            Self::Awake(awake) => title(&awake.page),
            Self::Asleep(asleep) => asleep.title.clone(),
        }
    }

    /// What to call the tab in the window.
    pub fn label(&self) -> Retained<NSString> {
        let title = self.title();
        if !title.is_empty() {
            return title;
        }
        let url = self.url();
        if url.is_empty() {
            ns_string!("Nueva pestaña").into()
        } else {
            url
        }
    }
}

impl Asleep {
    pub fn new(page: &WKWebView) -> Self {
        unsafe {
            Self {
                url: page.URL(),
                title: title(page),
                zoom: page.pageZoom(),
                state: page.interactionState(),
            }
        }
    }

    /// Brings everything back in a new page.
    pub fn restore(&self, page: &WKWebView) {
        // SAFETY: the state comes from another page.
        unsafe {
            page.setPageZoom(self.zoom);
            page.setInteractionState(self.state.as_deref());
            // A page that died before its first answer is not in the history.
            if let Some(url) = &self.url
                && page.URL().as_ref() != Some(url)
            {
                page.loadRequest(&NSURLRequest::requestWithURL(url));
            }
        }
    }
}

pub fn url(page: &WKWebView) -> Retained<NSString> {
    text(unsafe { page.URL() }.as_deref())
}

/// Another page fills in what `about:` and `blob:` show. A pop-up like that takes the address of its opener later on.
pub fn is_written_by_another(page: &WKWebView) -> bool {
    unsafe { page.URL() }
        .and_then(|url| url.scheme())
        .is_some_and(|scheme| ["about", "blob"].contains(&scheme.to_string().as_str()))
}

fn text(url: Option<&NSURL>) -> Retained<NSString> {
    url.and_then(|url| url.absoluteString()).unwrap_or_default()
}

/// A page that is coming back has no title yet, but its history does.
fn title(page: &WKWebView) -> Retained<NSString> {
    unsafe {
        let title = page.title().unwrap_or_default();
        if !title.is_empty() {
            return title;
        }
        page.backForwardList()
            .currentItem()
            .filter(|item| Some(item.URL()) == page.URL())
            .and_then(|item| item.title())
            .unwrap_or_default()
    }
}
