//! What a page asks of the browser: where it may go, which windows it may open, and what shows when it cannot load.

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
use crate::page::tab::{EXTENSION_SCHEME, Page, extension_of, url_on_screen};

impl Browser {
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
    pub(super) fn can_open(&self, page: &WKWebView, url: &NSURL) -> bool {
        let Some(id) = extension_of(Some(url)) else {
            return true;
        };
        if self.privacy_of(page) == Privacy::Private {
            return false;
        }
        let path = url.path().unwrap_or_default().to_string();
        let extensions = self.installed_extensions();
        self.extension_of_page(page).as_ref() == Some(&id)
            || extensions.is_some_and(|extensions| extensions.offers(&id, &path))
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
            self.ask_to_leave(opener, url);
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
        self.present(&page, url.as_deref());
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
            self.ask_to_leave(page, url);
            return WKNavigationActionPolicy::Cancel;
        }
        if !self.can_open(page, &url) {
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
                if self.needs_another_page(page, Some(&url)) {
                    self.load_in(page, &request);
                    self.sync();
                    return WKNavigationActionPolicy::Cancel;
                }
                self.block(page, Some(&url));
                if self.redirect_again(page, action) {
                    return WKNavigationActionPolicy::Cancel;
                }
                self.present(page, Some(&url));
                self.awake(page, |awake| {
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
            title: "¿Enviar el formulario otra vez?".into(),
            detail: ns_string!(
                "Esta página es la respuesta a un formulario. Para mostrarla de nuevo hay que volver a enviarlo, y eso podría repetir una compra o cualquier otra acción."
            ),
            accept: "Enviar otra vez",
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
                this.show_error(&asking, &url, "El formulario no se volvió a enviar.");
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
            let reason = error.localizedDescription().to_string();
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
