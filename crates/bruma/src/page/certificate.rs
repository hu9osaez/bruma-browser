//! Servers with a certificate of their own, like a router or a NAS. A person can enter one from its error page, and only
//! until Bruma closes.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::*;
use objc2_web_kit::{WKNavigationAction, WKWebView, WKWebsiteDataRecord};

use bruma_core::lasting::Privacy;

use crate::browser::Browser;
use crate::browser::pages::source;
use crate::page::held::UNSEEN;
use crate::page::popups::is_assisted;

/// Where the button of the error page goes. Only that page can use it.
pub const ENTER: &str = "bruma-certificate";

/// Between a press on the button and what it asks for.
const PRESS: Duration = Duration::from_secs(1);

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecTrustCopyCertificateChain(trust: NonNull<c_void>) -> *mut NSArray<AnyObject>;
    fn SecCertificateCopyData(certificate: NonNull<c_void>) -> *mut NSData;
}

/// A server and the certificate that it showed.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    pub host: String,
    port: isize,
    certificate: Vec<u8>,
}

#[derive(Default)]
pub struct AcceptedServers(RefCell<Vec<(Privacy, Refused)>>);

impl AcceptedServers {
    fn has(&self, privacy: Privacy, is: impl Fn(&Refused) -> bool) -> bool {
        let entered = self.0.borrow();
        entered.iter().any(|(own, one)| *own == privacy && is(one))
    }

    pub fn forget_private(&self) {
        self.0
            .borrow_mut()
            .retain(|(own, _)| *own == Privacy::Normal);
    }
}

/// What WebKit keeps of the sites that said that nobody may enter them without a good certificate (HSTS). It writes only the
/// end of their names, without `www`.
const STRICT: &str = "_WKWebsiteDataTypeHSTSCache";
/// What fails when the system goes for an address with `http` to a proxy that is not there, or does not let the app go. With a
/// site that it knows as strict it changes the address to `https` before any of that, and another thing fails.
const STAYED_HTTP: [isize; 2] = [306, NSURLErrorAppTransportSecurityRequiresSecureConnection];

impl Browser {
    /// The credential for a server that the person let in, when `page` is one of its own.
    pub fn credential_for(
        &self,
        page: &WKWebView,
        space: &NSURLProtectionSpace,
    ) -> Option<Retained<NSURLCredential>> {
        if self.certificates().0.borrow().is_empty() {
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
            certificate: server_certificate(trust)?,
        };
        let is_own = (shown.host.as_str(), shown.port) == (host.as_str(), port);
        let privacy = self.privacy_of(page);
        if !is_own || !self.certificates().has(privacy, |one| *one == shown) {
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
        // SAFETY: a constant of the system.
        let key = unsafe { NSURLErrorFailingURLPeerTrustErrorKey };
        let trust = error.userInfo().objectForKey(key)?;
        Some(Refused {
            certificate: server_certificate(NonNull::from(&*trust).cast())?,
            host,
            port,
        })
    }

    /// For the button of the error page. Another page can send the one with the error to the same address, so can the script of
    /// an extension, and a click that was for the page before can fall on the button.
    pub fn enter_anyway(&self, page: &WKWebView, action: &WKNavigationAction) {
        let is_own = source(action).is_some_and(|frame| unsafe {
            frame.isMainFrame() && frame.webView().is_some_and(|own| *own == *page)
        });
        let refused = self.awake(page, |awake| {
            let document = awake.document.as_ref();
            let was_seen =
                document.is_some_and(|d| d.is_error && d.since.elapsed().as_secs_f64() >= UNSEEN);
            let is_asked =
                is_own && was_seen && (is_assisted() || awake.gesture.take(Instant::now(), PRESS));
            awake.refused.take_if(|_| is_asked)
        });
        if let Some(refused) = refused.flatten()
            && let Some(url) = self.url_of(page)
        {
            let entered = (self.privacy_of(page), *refused);
            self.certificates().0.borrow_mut().push(entered);
            unsafe { page.loadRequest(&NSURLRequest::requestWithURL(&url)) };
        }
    }

    /// Whether what `page` shows comes from a server that the person let in.
    pub fn is_unsafe(&self, page: &WKWebView) -> bool {
        if self.certificates().0.borrow().is_empty() {
            return false;
        }
        let url = self.url_of(page);
        let server = url.and_then(|url| server(&url));
        server.is_some_and(|(host, port)| {
            let is_it = |one: &Refused| (one.host.as_str(), one.port) == (host.as_str(), port);
            self.certificates().has(self.privacy_of(page), is_it)
        })
    }

    /// Whether `host` let nobody in without a good certificate, in this run or before, or macOS says so. Nothing goes out to
    /// the network for this.
    pub fn is_strict(&self, page: &WKWebView, host: String, answer: impl Fn(bool) + 'static) {
        let types = NSSet::setWithObject(&*NSString::from_str(STRICT));
        let answer = Rc::new(answer);
        let known = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
            // SAFETY: WebKit passes a valid array.
            let mut records = unsafe { records.as_ref() }.iter();
            let is_known = records.any(|site| {
                let name = unsafe { site.displayName() }.to_string();
                let rest = host.strip_suffix(&name);
                rest.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
            });
            if is_known {
                answer(true);
            } else {
                system_is_strict(&host, answer.clone());
            }
        });
        unsafe {
            let store = page.configuration().websiteDataStore();
            store.fetchDataRecordsOfTypes_completionHandler(&types, &known);
        }
    }
}

fn system_is_strict(host: &str, answer: Rc<dyn Fn(bool)>) {
    let Some(url) = NSURL::URLWithString(&NSString::from_str(&format!("http://{host}/"))) else {
        return answer(true);
    };
    let (on, port) = (NSNumber::new_i32(1), NSNumber::new_i32(9));
    let own = NSString::from_str("127.0.0.1");
    let nowhere = NSMutableDictionary::<NSString, AnyObject>::new();
    for scheme in ["HTTP", "HTTPS"] {
        let name = |part| NSString::from_str(&format!("{scheme}{part}"));
        nowhere.insert(&*name("Enable"), &on);
        nowhere.insert(&*name("Proxy"), &own);
        nowhere.insert(&*name("Port"), &port);
    }
    let failed = RcBlock::new(
        move |_: *mut NSData, _: *mut NSURLResponse, error: *mut NSError| {
            // SAFETY: the system passes a valid object or null.
            let error = unsafe { error.as_ref() };
            answer(error.is_none_or(|error| !STAYED_HTTP.contains(&error.code())));
        },
    );
    // SAFETY: the types of what goes in the dictionary. The block runs in the main queue, where it was made.
    unsafe {
        let configuration = NSURLSessionConfiguration::ephemeralSessionConfiguration();
        configuration.setConnectionProxyDictionary(Some(nowhere.cast_unchecked()));
        let queue = NSOperationQueue::mainQueue();
        let session = NSURLSession::sessionWithConfiguration_delegate_delegateQueue(
            &configuration,
            None,
            Some(&queue),
        );
        session
            .dataTaskWithURL_completionHandler(&url, &failed)
            .resume();
        session.finishTasksAndInvalidate();
    }
}

/// `None` for an address without a certificate.
fn server(url: &NSURL) -> Option<(String, isize)> {
    let is_https = url.scheme()?.to_string().eq_ignore_ascii_case("https");
    let port = url.port().map_or(443, |port| port.integerValue());
    let host = url.host().filter(|_| is_https)?;
    Some((host.to_string().to_ascii_lowercase(), port))
}

fn server_certificate(trust: NonNull<c_void>) -> Option<Vec<u8>> {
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
