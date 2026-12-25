//! What Bruma asks for on its own, without a page: how a search goes on and the weather. Nothing else sends what a person
//! types, or where they are. The blocking lists have their own way, which sends nothing.
#![allow(dead_code)] // Until every page is in.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_foundation::*;

use crate::browser::safari_version;

const LIMIT: Duration = Duration::from_secs(10);
/// No answer that Bruma reads is as long as this one.
const LONGEST: usize = 1 << 20;

pub struct Asker {
    /// Without cookies or files. It starts with the first question.
    session: OnceCell<Retained<NSURLSession>>,
    from: From,
}

/// Who answers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum From {
    Web,
    /// A server of a test, which gets the host as the first part of the path.
    Port(u16),
    /// A test that asks for nothing.
    Nobody,
}

/// Nobody waits for the answer once it is dropped.
pub struct Asked {
    task: Option<Retained<NSURLSessionDataTask>>,
    is_wanted: Rc<Cell<bool>>,
}

impl Drop for Asked {
    fn drop(&mut self) {
        self.is_wanted.set(false);
        if let Some(task) = &self.task {
            task.cancel();
        }
    }
}

impl Asker {
    pub fn new(from: From) -> Self {
        Self {
            session: OnceCell::new(),
            from,
        }
    }

    /// `done` gets the answer later, or `None` without a good one.
    pub fn get(&self, url: &str, done: impl Fn(Option<Vec<u8>>) + 'static) -> Asked {
        let is_wanted = Rc::new(Cell::new(true));
        let url = match self.from {
            From::Web => Some(url.to_owned()),
            From::Port(port) => {
                let path = url.split_once("://").map_or(url, |(_, rest)| rest);
                Some(format!("http://127.0.0.1:{port}/{path}"))
            }
            From::Nobody => None,
        };
        let url = url.and_then(|url| NSURL::URLWithString(&NSString::from_str(&url)));
        let task = url.map(|url| {
            let is_wanted = Rc::clone(&is_wanted);
            let answered = RcBlock::new(
                move |data: *mut NSData, response: *mut NSURLResponse, _error: *mut NSError| {
                    if is_wanted.get() {
                        // SAFETY: NSURLSession passes valid objects or null.
                        done(unsafe { good(data.as_ref(), response.as_ref()) });
                    }
                },
            );
            let session = self.session.get_or_init(new_session);
            // SAFETY: the block runs in the main queue, where it was made.
            let task = unsafe { session.dataTaskWithURL_completionHandler(&url, &answered) };
            task.resume();
            task
        });
        Asked { task, is_wanted }
    }
}

fn good(data: Option<&NSData>, response: Option<&NSURLResponse>) -> Option<Vec<u8>> {
    let status = response?.downcast_ref::<NSHTTPURLResponse>()?.statusCode();
    let data = data.filter(|data| status == 200 && data.length() <= LONGEST)?;
    Some(data.to_vec())
}

/// One that knows nothing of the pages, and that keeps nothing between two runs.
fn new_session() -> Retained<NSURLSession> {
    let configuration = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    configuration.setTimeoutIntervalForResource(LIMIT.as_secs_f64());
    configuration.setHTTPCookieAcceptPolicy(NSHTTPCookieAcceptPolicy::Never);
    configuration.setHTTPShouldSetCookies(false);
    configuration.setURLCache(None);
    // Some engines answer only to a browser.
    let agent = format!(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{} Safari/605.1.15",
        safari_version()
    );
    let agent = NSString::from_str(&agent);
    let headers = NSDictionary::from_slices(&[ns_string!("User-Agent")], &[&*agent]);
    // SAFETY: the headers are strings.
    unsafe { configuration.setHTTPAdditionalHeaders(Some(headers.cast_unchecked())) };
    let queue = NSOperationQueue::mainQueue();
    // SAFETY: there is no delegate.
    unsafe {
        NSURLSession::sessionWithConfiguration_delegate_delegateQueue(
            &configuration,
            None,
            Some(&queue),
        )
    }
}
