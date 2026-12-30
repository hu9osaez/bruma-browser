//! What a page asks of the browser: where it may go, which windows it may open, and what shows when it cannot load.

use std::mem;
use std::time::Instant;

use block2::DynBlock;
use objc2::rc::{Retained, Weak};
use objc2::{MainThreadOnly, Message, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_web_kit::*;

use bruma_core::address::{Address, inner};
use bruma_core::lasting::Privacy;
use bruma_core::tabs::Placement;

use super::{Browser, CLICK, MIDDLE_BUTTON};
use crate::page::certificate::{self};
use crate::page::dialogs::Question;
use crate::page::error_page;
use crate::page::failure;
use crate::page::tab::{self, EXTENSION_SCHEME, Going, Page, extension_of, url_on_screen};

impl Browser {
    pub fn navigation_ended(&self, page: &WKWebView, navigation: Option<&WKNavigation>) {
        self.set_coming(page, None);
        let was_going = self.awake(page, |awake| {
            let is_own = |going: &mut Going| navigation.is_none() || going.is(navigation);
            awake.going.take_if(is_own).is_some()
        });
        if was_going == Some(true) {
            self.sync();
        }
    }

    /// What loads `address`, with the engine of the person for what they look for.
    pub fn request(&self, address: &Address) -> Result<Retained<NSURLRequest>, &'static str> {
        let engine = self.settings().now().search.engine;
        let url = NSURL::URLWithString(&NSString::from_str(&address.url(engine)));
        Ok(NSURLRequest::requestWithURL(
            &*url.ok_or("not a valid address")?,
        ))
    }

    /// The pages of an extension can do whatever it can, so the web and the other extensions only open what it offers.
    /// A private tab opens none.
    pub(super) fn can_open(
        &self,
        page: &WKWebView,
        action: &WKNavigationAction,
        url: &NSURL,
    ) -> bool {
        let Some(id) = extension_of(Some(url)) else {
            return true;
        };
        if self.privacy_of(page) == Privacy::Private {
            return false;
        }
        let path = url.path().unwrap_or_default().to_string();
        let extensions = self.installed_extensions();
        let from = asking(action);
        let is_own = match &from {
            Some(from) => extension_of(Some(from)),
            None if is_from_bruma(page, action) => self.extension_of_page(page),
            None => None,
        };
        is_own.as_ref() == Some(&id)
            || extensions.is_some_and(|extensions| extensions.offers(&id, &path, from.as_deref()))
    }

    pub(super) fn window_for(
        &self,
        opener: &WKWebView,
        configuration: &WKWebViewConfiguration,
        action: &WKNavigationAction,
    ) -> Option<Page> {
        let url = unsafe { action.request() }.URL();
        if url.as_deref().is_some_and(is_inner) {
            return None;
        }
        if let Some(url) = url.filter(|url| self.is_for_another_app(url)) {
            self.ask_to_leave(opener, source(action).as_deref(), url);
            return None;
        }
        let page = self.open_window(opener, action, || {
            self.open_page(
                configuration,
                self.extension_of_page(opener),
                Placement::Front,
            )
        })?;
        self.awake(&page, |awake| {
            awake.opener = Weak::new(opener);
            awake.is_written_by_opener = is_written_by_opener(action);
        });
        // A pop-up that its opener fills in never navigates.
        let url = self.url_of(opener);
        self.block(&page, url.as_deref());
        self.sync();
        self.focus_page();
        Some(page)
    }

    pub(super) fn is_for_another_app(&self, url: &NSURL) -> bool {
        let scheme = url.scheme().unwrap_or_default();
        let is_extension = scheme.to_string() == EXTENSION_SCHEME;
        !scheme.is_empty()
            && !is_extension
            && !unsafe { WKWebView::handlesURLScheme(&scheme, self.mtm()) }
    }

    pub fn policy(
        &self,
        page: &WKWebView,
        action: &WKNavigationAction,
    ) -> WKNavigationActionPolicy {
        let request = unsafe { action.request() };
        let Some(url) = request.URL() else {
            return WKNavigationActionPolicy::Allow;
        };
        if url
            .scheme()
            .is_some_and(|own| own.to_string() == certificate::ENTER)
        {
            self.enter_anyway(page, action);
            return WKNavigationActionPolicy::Cancel;
        }
        if is_inner(&url) {
            return WKNavigationActionPolicy::Cancel;
        }
        if self.is_for_another_app(&url) {
            self.ask_to_leave(page, source(action).as_deref(), url);
            return WKNavigationActionPolicy::Cancel;
        }
        if !self.can_open(page, action, &url) {
            return WKNavigationActionPolicy::Cancel;
        }
        if unsafe { action.shouldPerformDownload() } {
            return self.download_policy();
        }
        let (keys, button, kind) = unsafe {
            (
                action.modifierFlags(),
                action.buttonNumber(),
                action.navigationType(),
            )
        };
        let new_tab = keys.contains(NSEventModifierFlags::Command) || button == MIDDLE_BUTTON;
        if kind == WKNavigationType::LinkActivated
            && !new_tab
            && keys.contains(NSEventModifierFlags::Option)
        {
            return self.download_policy();
        }
        if kind != WKNavigationType::LinkActivated || !new_tab {
            let frame = unsafe { action.targetFrame() };
            let method = request.HTTPMethod();
            let sending_form = method.is_some_and(|method| method.to_string() != "GET");
            // Without a frame a new tab opens, which asks here on its own.
            let in_main_frame = frame.map(|frame| unsafe { frame.isMainFrame() });
            if in_main_frame == Some(true) {
                // WebKit shows the PDF inside an address when Bruma asks for it, and says nothing when a page does.
                // Nothing in the action tells one from the other, so Bruma asks once more and remembers it.
                let is_new =
                    kind != WKNavigationType::BackForward && kind != WKNavigationType::Reload;
                if is_new && tab::is_pdf_inside(&url) {
                    let asked =
                        self.awake(page, |awake| mem::replace(&mut awake.asked_for_pdf, true));
                    if asked == Some(false) {
                        self.load_in(page, &request);
                        return WKNavigationActionPolicy::Cancel;
                    }
                    self.awake(page, |awake| {
                        awake.asked_for_pdf = false;
                        awake.secret_in_history = true;
                    });
                }
                if self.needs_another_page(page, Some(&url)) {
                    self.load_in(page, &request);
                    self.sync();
                    return WKNavigationActionPolicy::Cancel;
                }
                self.block_on_the_way(page, &url);
                self.awake(page, |awake| {
                    awake.leaving += 1;
                    awake.sending_form = sending_form;
                    awake.form_on_its_way |= sending_form;
                    awake.request = (!sending_form).then(|| request.clone());
                });
            } else if in_main_frame == Some(false) && sending_form {
                self.awake(page, |awake| awake.secret_in_history = true);
            }
            return WKNavigationActionPolicy::Allow;
        }
        // A page can press its own links with the keys of a real click.
        let pressed = self.awake(page, |awake| awake.gesture.take(Instant::now(), CLICK));
        if pressed != Some(true) {
            return WKNavigationActionPolicy::Cancel;
        }
        let in_front = keys.contains(NSEventModifierFlags::Shift);
        self.load_in_new_page(
            &request,
            if in_front {
                Placement::Front
            } else {
                Placement::Behind
            },
            self.privacy_of(page),
        );
        self.sync();
        WKNavigationActionPolicy::Cancel
    }

    /// The page is the answer to a form, and loading it means sending the form once more.
    pub(super) fn ask_to_send_again(
        &self,
        page: &WKWebView,
        action: &WKNavigationAction,
        decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
    ) {
        let question = Question {
            title: t!("form.title").into(),
            detail: &say!("form.detail"),
            accept: &t!("form.send"),
            can_refuse: true,
            field: None,
        };
        let (this, asking) = (self.retain(), page.retain());
        let (action, decide) = (action.retain(), decide.copy());
        self.ask(page, question, move |answer| {
            if answer.is_some() {
                return decide.call((this.policy(&asking, &action),));
            }
            decide.call((WKNavigationActionPolicy::Cancel,));
            // After a crash there is nothing behind the question.
            let is_blank = this.awake(&asking, |awake| awake.document.is_none());
            if is_blank == Some(true)
                && let Some(url) = unsafe { action.request() }.URL()
            {
                this.show_error(&asking, &url, &t!("form.not_sent"));
            }
        });
    }

    pub(super) fn page_failed(&self, page: &WKWebView, error: &NSError) {
        let is = |domain: &str, code| error.code() == code && error.domain().to_string() == domain;
        // Not failures: the load was cancelled, or a policy stopped it.
        if is("NSURLErrorDomain", NSURLErrorCancelled) || is("WebKitErrorDomain", 102) {
            return;
        }
        let url = error
            .userInfo()
            .objectForKey(unsafe { NSURLErrorFailingURLErrorKey });
        if let Some(url) = url.and_then(|url| url.downcast::<NSURL>().ok())
            && !self.goes_on(page, &url)
        {
            let reason = failure::reason(error);
            let Some(refused) = self.refused_certificate(error, &url) else {
                self.awake(page, |awake| awake.refused = None);
                return self.show_error(page, &url, &reason);
            };
            let (this, own) = (self.retain(), page.retain());
            self.is_strict(page, refused.host.clone(), move |is_strict| {
                let refused = (!is_strict).then(|| Box::new(refused.clone()));
                let is_there = this.awake(&own, |awake| awake.refused = refused).is_some();
                if is_there && !this.goes_on(&own, &url) {
                    this.show_error(&own, &url, &reason);
                }
            });
        }
    }

    /// The tab keeps the address that failed, so reloading tries it again.
    pub(super) fn show_error(&self, page: &WKWebView, url: &NSURL, reason: &str) {
        let shown = url.absoluteString().unwrap_or_default().to_string();
        let can_enter = self.awake(page, |awake| awake.refused.is_some()) == Some(true);
        let html = NSString::from_str(&error_page::html(&shown, reason, can_enter));
        let request = NSURLRequest::requestWithURL(url);
        let load = unsafe { page.loadSimulatedRequest_responseHTMLString(&request, &html) };
        self.awake(page, |awake| awake.failure = Some(load));
    }

    /// Whether `page` is already on its way to another place than `failed`, whose error page would take the place of that one.
    fn goes_on(&self, page: &WKWebView, failed: &NSURL) -> bool {
        // WebKit says nothing of what the person asked for until it begins. This was the last one before it.
        let asked = self.awake(page, |awake| {
            let going = awake.going.as_mut();
            going.map(|going| going.has_begun = true).is_some()
        });
        // What is on the screen can be loading too, such as the page of the error before this one.
        let (next, is_loading) = unsafe { (page.URL(), page.isLoading()) };
        asked == Some(true)
            || is_loading && next.as_deref() != Some(failed) && next != url_on_screen(page)
    }
}

/// The frame that a navigation comes from. `None` for what Bruma asked for.
pub fn source(action: &WKNavigationAction) -> Option<Retained<WKFrameInfo>> {
    // SAFETY: the method takes nothing and returns a frame or null.
    unsafe { msg_send![action, sourceFrame] }
}

/// The root of the site of that frame, which can be another one than the site of its page. `None` too for a frame without a
/// site.
pub fn asking(action: &WKNavigationAction) -> Option<Retained<NSURL>> {
    let origin = unsafe { source(action)?.securityOrigin() };
    let (scheme, host, port) = unsafe { (origin.protocol(), origin.host(), origin.port()) };
    let port = Some(port).filter(|port| *port != 0);
    let port = port.map_or(String::new(), |port| format!(":{port}"));
    let site = NSString::from_str(&format!("{scheme}://{host}{port}/"));
    NSURL::URLWithString(&site).filter(|_| !scheme.is_empty() && !host.is_empty())
}

/// Whether Bruma asked, or a page where nothing arrived yet, as one that comes back.
fn is_from_bruma(page: &WKWebView, action: &WKNavigationAction) -> bool {
    source(action).is_none_or(|frame| {
        let is_own =
            unsafe { frame.isMainFrame() && frame.webView().is_some_and(|own| *own == *page) };
        is_own && url_on_screen(page).is_none()
    })
}

/// A script can write in the window that it opens, but a link lets go of it.
pub(super) fn is_written_by_opener(action: &WKNavigationAction) -> bool {
    if !action.respondsToSelector(sel!(_hasOpener)) {
        return true;
    }
    // SAFETY: the method takes nothing and returns a BOOL.
    unsafe { msg_send![action, _hasOpener] }
}

/// The pages of the web go to none of Bruma, not even with a redirect or in a frame.
fn is_inner(url: &NSURL) -> bool {
    let scheme = url.scheme().unwrap_or_default().to_string();
    scheme.eq_ignore_ascii_case(inner::SCHEME)
}
