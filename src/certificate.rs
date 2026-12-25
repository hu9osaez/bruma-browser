//! Servers with a certificate of their own, like a router or a NAS. A person can enter one from its error page, and only
//! until Bruma closes.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::*;
use objc2_web_kit::{WKFrameInfo, WKNavigationAction, WKNavigationResponse, WKWebView};

use crate::browser::Browser;

/// Where the button of the error page goes. Only that page can use it.
pub const ENTER: &str = "bruma-certificate";

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecTrustCopyCertificateChain(trust: NonNull<c_void>) -> *mut NSArray<AnyObject>;
    fn SecCertificateCopyData(certificate: NonNull<c_void>) -> *mut NSData;
}

/// A server and the certificate that it showed.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    host: String,
    port: isize,
    certificate: Vec<u8>,
}

#[derive(Default)]
pub struct Certificates {
    /// The ones that the person let in.
    entered: RefCell<Vec<Refused>>,
    strict: RefCell<Strict>,
}

/// The sites that said in this run that nobody may enter them without a good certificate (HSTS), and whether that is also
/// for their subdomains. WebKit knows the ones of other runs, but it does not tell.
#[derive(Default)]
struct Strict(Vec<(String, bool)>);

impl Strict {
    /// `rule` is the header `Strict-Transport-Security`.
    fn learn(&mut self, host: &str, rule: &str) {
        self.0.retain(|(own, _)| own != host);
        let rule = rule.to_ascii_lowercase();
        let parts = || rule.split(';').map(str::trim);
        let age = parts().find_map(|part| part.strip_prefix("max-age="));
        let age: Option<u64> = age.and_then(|age| age.trim_matches('"').parse().ok());
        if age.is_some_and(|age| age > 0) {
            let with_subdomains = parts().any(|part| part == "includesubdomains");
            self.0.push((host.into(), with_subdomains));
        }
    }

    fn covers(&self, host: &str) -> bool {
        self.0.iter().any(|(own, with_subdomains)| {
            let rest = host.strip_suffix(own.as_str());
            rest.is_some_and(|rest| rest.is_empty() || *with_subdomains && rest.ends_with('.'))
        })
    }
}

impl Browser {
    /// The credential for a server that the person let in, when `page` is one of its own.
    pub fn credential_for(
        &self,
        page: &WKWebView,
        space: &NSURLProtectionSpace,
    ) -> Option<Retained<NSURLCredential>> {
        if self.certificates().entered.borrow().is_empty() {
            return None;
        }
        // SAFETY: a constant of the system.
        let is_certificate = unsafe { NSURLAuthenticationMethodServerTrust };
        if !space.authenticationMethod().isEqualToString(is_certificate) {
            return None;
        }
        let (host, port) = server(unsafe { page.URL() }.as_deref()?)?;
        // SAFETY: the method takes nothing and returns a trust or null, which `space` keeps.
        let trust: *mut c_void = unsafe { msg_send![space, serverTrust] };
        let trust = NonNull::new(trust)?;
        let shown = Refused {
            host: space.host().to_string(),
            port: space.port(),
            certificate: certificate(trust)?,
        };
        let is_own = (shown.host.as_str(), shown.port) == (host.as_str(), port);
        if !is_own || !self.certificates().entered.borrow().contains(&shown) {
            return None;
        }
        // SAFETY: the method takes the trust and returns a credential.
        unsafe { msg_send![objc2::class!(NSURLCredential), credentialForTrust: trust.as_ptr()] }
    }

    /// What stopped the page, when it is a certificate that the person can let in.
    pub fn refused_certificate(&self, error: &NSError, url: &NSURL) -> Option<Refused> {
        let is_about_it = error.domain().to_string() == "NSURLErrorDomain"
            && (NSURLErrorServerCertificateNotYetValid..=NSURLErrorServerCertificateHasBadDate)
                .contains(&error.code());
        let (host, port) = server(url).filter(|_| is_about_it)?;
        if self.certificates().strict.borrow().covers(&host) {
            return None;
        }
        // SAFETY: a constant of the system.
        let key = unsafe { NSURLErrorFailingURLPeerTrustErrorKey };
        let trust = error.userInfo().objectForKey(key)?;
        Some(Refused {
            certificate: certificate(NonNull::from(&*trust).cast())?,
            host,
            port,
        })
    }

    /// For the button of the error page. Another page can send the one with the error to the same address.
    pub fn enter_anyway(&self, page: &WKWebView, action: &WKNavigationAction) {
        // SAFETY: the method returns a frame, or null for what no page asked for.
        let source: Option<Retained<WKFrameInfo>> = unsafe { msg_send![action, sourceFrame] };
        let is_own = source.is_some_and(|frame| unsafe {
            frame.isMainFrame() && frame.webView().is_some_and(|own| *own == *page)
        });
        let refused = self.awake(page, |awake| {
            let is_error = awake.document.as_ref().is_some_and(|d| d.is_error);
            awake.refused.take_if(|_| is_own && is_error)
        });
        if let Some(refused) = refused.flatten()
            && let Some(url) = unsafe { page.URL() }
        {
            self.certificates().entered.borrow_mut().push(*refused);
            unsafe { page.loadRequest(&NSURLRequest::requestWithURL(&url)) };
        }
    }

    /// Whether what `page` shows comes from a server that the person let in.
    pub fn is_unsafe(&self, page: &WKWebView) -> bool {
        let entered = self.certificates().entered.borrow();
        if entered.is_empty() {
            return false;
        }
        let url = unsafe { page.URL() };
        let server = url.and_then(|url| server(&url));
        server.is_some_and(|(host, port)| {
            let mut entered = entered.iter();
            entered.any(|one| (one.host.as_str(), one.port) == (host.as_str(), port))
        })
    }

    pub fn learn_strict(&self, response: &WKNavigationResponse) {
        let response = unsafe { response.response() };
        let Some(http) = response.downcast_ref::<NSHTTPURLResponse>() else {
            return;
        };
        let Some(rule) = http.valueForHTTPHeaderField(ns_string!("Strict-Transport-Security"))
        else {
            return;
        };
        let Some((host, _)) = response.URL().and_then(|url| server(&url)) else {
            return;
        };
        // A router can say it too, and its certificate does not get better with that.
        let entered = self.certificates().entered.borrow();
        if !entered.iter().any(|one| one.host == host) {
            let mut strict = self.certificates().strict.borrow_mut();
            strict.learn(&host, &rule.to_string());
        }
    }
}

/// `None` for an address without a certificate.
fn server(url: &NSURL) -> Option<(String, isize)> {
    let is_https = url.scheme()?.to_string().eq_ignore_ascii_case("https");
    let port = url.port().map_or(443, |port| port.integerValue());
    let host = url.host().filter(|_| is_https)?;
    Some((host.to_string().to_ascii_lowercase(), port))
}

/// The one of the server itself.
fn certificate(trust: NonNull<c_void>) -> Option<Vec<u8>> {
    // SAFETY: `trust` is a SecTrust. Both functions return an object that the caller owns, or null.
    unsafe {
        let chain = Retained::from_raw(SecTrustCopyCertificateChain(trust))?;
        let first = chain.firstObject()?;
        let data = Retained::from_raw(SecCertificateCopyData(NonNull::from(&*first).cast()))?;
        Some(data.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_that_says_so_is_strict_until_it_says_no() {
        let mut strict = Strict::default();
        strict.learn("bank.test", "max-age=31536000; includeSubDomains; preload");
        strict.learn("shop.test", "max-age=\"60\"");
        strict.learn("odd.test", "includeSubDomains");
        for (host, is_strict) in [
            ("bank.test", true),
            ("www.bank.test", true),
            ("notbank.test", false),
            ("shop.test", true),
            ("www.shop.test", false),
            ("odd.test", false),
        ] {
            assert_eq!(strict.covers(host), is_strict, "{host}");
        }
        strict.learn("bank.test", "max-age=0");
        assert!(!strict.covers("bank.test"));
    }

    #[test]
    fn a_server_is_a_host_and_a_port_with_https() {
        let read = |url: &str| server(&NSURL::URLWithString(&NSString::from_str(url)).unwrap());
        assert_eq!(read("https://NAS.test/a"), Some(("nas.test".into(), 443)));
        assert_eq!(
            read("https://nas.test:5001/"),
            Some(("nas.test".into(), 5001))
        );
        assert_eq!(read("http://nas.test/"), None);
        assert_eq!(read("about:blank"), None);
    }
}
