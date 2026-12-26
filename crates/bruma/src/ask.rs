//! What Bruma asks for on its own, without a page: how a search goes on, the weather and the extension that somebody
//! installs from the store. Nothing else sends what a person types, or where they are. The blocking lists have their own way,
//! which sends nothing.

use std::cell::{Cell, OnceCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_foundation::*;

use crate::browser::user_agent;

const LIMIT: Duration = Duration::from_secs(10);
/// No answer that Bruma reads is as long as this one.
const LONGEST: usize = 1 << 20;
/// For a file, which can have hundreds of megabytes.
const DOWNLOAD_LIMIT: Duration = Duration::from_secs(15 * 60);

pub struct Asker {
    /// Without cookies or files. It starts with the first question.
    session: OnceCell<Retained<NSURLSession>>,
    downloads: OnceCell<Retained<NSURLSession>>,
    from: From,
}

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
    task: Option<Retained<NSURLSessionTask>>,
    is_wanted: Rc<Cell<bool>>,
}

impl Asked {
    /// Without this no answer comes.
    pub fn is_on_its_way(&self) -> bool {
        self.task.is_some()
    }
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
            downloads: OnceCell::new(),
            from,
        }
    }

    /// `done` gets the answer later, or `None` without a good one.
    pub fn get(&self, url: &str, done: impl Fn(Option<Vec<u8>>) + 'static) -> Asked {
        let is_wanted = Rc::new(Cell::new(true));
        let task = self.address(url).map(|url| {
            let is_wanted = Rc::clone(&is_wanted);
            let answered = RcBlock::new(
                move |data: *mut NSData, response: *mut NSURLResponse, _error: *mut NSError| {
                    if is_wanted.get() {
                        // SAFETY: NSURLSession passes valid objects or null.
                        done(unsafe { good(data.as_ref(), response.as_ref()) });
                    }
                },
            );
            let session = self.session.get_or_init(|| new_session(LIMIT));
            // SAFETY: the block runs in the main queue, where it was made.
            let task = unsafe { session.dataTaskWithURL_completionHandler(&url, &answered) };
            task.resume();
            Retained::into_super(task)
        });
        Asked { task, is_wanted }
    }

    /// Leaves what is at `url` in the new file `into`. `done` learns later whether it is there. macOS follows no redirect
    /// that leaves https.
    pub fn download(&self, url: &str, into: PathBuf, done: impl Fn(bool) + 'static) -> Asked {
        let is_wanted = Rc::new(Cell::new(true));
        let url = Some(url).filter(|url| url.starts_with("https://"));
        let task = url.and_then(|url| self.address(url)).map(|url| {
            let is_wanted = Rc::clone(&is_wanted);
            let arrived = RcBlock::new(
                move |file: *mut NSURL, response: *mut NSURLResponse, _error: *mut NSError| {
                    if is_wanted.get() {
                        // SAFETY: NSURLSession passes valid objects or null.
                        let (file, response) = unsafe { (file.as_ref(), response.as_ref()) };
                        done(keep(file, response, &into).is_some());
                    }
                },
            );
            let session = self.downloads.get_or_init(|| new_session(DOWNLOAD_LIMIT));
            // SAFETY: the block runs in the main queue, where it was made.
            let task = unsafe { session.downloadTaskWithURL_completionHandler(&url, &arrived) };
            task.resume();
            Retained::into_super(task)
        });
        Asked { task, is_wanted }
    }

    fn address(&self, url: &str) -> Option<Retained<NSURL>> {
        let url = match self.from {
            From::Web => url.to_owned(),
            From::Port(port) => {
                let path = url.split_once("://").map_or(url, |(_, rest)| rest);
                format!("http://127.0.0.1:{port}/{path}")
            }
            From::Nobody => return None,
        };
        NSURL::URLWithString(&NSString::from_str(&url))
    }
}

fn good(data: Option<&NSData>, response: Option<&NSURLResponse>) -> Option<Vec<u8>> {
    let data = data.filter(|data| is_good(response) && data.length() <= LONGEST)?;
    Some(data.to_vec())
}

fn is_good(response: Option<&NSURLResponse>) -> bool {
    let response = response.and_then(|response| response.downcast_ref::<NSHTTPURLResponse>());
    response.is_some_and(|response| response.statusCode() == 200)
}

/// macOS deletes `file` as soon as it said where it is.
fn keep(file: Option<&NSURL>, response: Option<&NSURLResponse>, into: &Path) -> Option<()> {
    let file = file.filter(|_| is_good(response))?.to_file_path()?;
    fs::create_dir_all(into.parent()?).ok()?;
    // They can be in different disks.
    let moved = fs::rename(&file, into).or_else(|_| fs::copy(&file, into).map(drop));
    moved.ok()
}

fn new_session(limit: Duration) -> Retained<NSURLSession> {
    let configuration = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    configuration.setTimeoutIntervalForResource(limit.as_secs_f64());
    configuration.setHTTPCookieAcceptPolicy(NSHTTPCookieAcceptPolicy::Never);
    configuration.setHTTPShouldSetCookies(false);
    configuration.setURLCache(None);
    // Some engines answer only to a browser.
    let headers = NSDictionary::from_slices(&[ns_string!("User-Agent")], &[&*user_agent()]);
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
