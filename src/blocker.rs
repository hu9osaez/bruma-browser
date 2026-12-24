//! Blocks ads and trackers in the pages, with rule lists that another process keeps up to date (see `update`).

use std::cell::{Cell, RefCell};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_foundation::*;
use objc2_web_kit::{WKContentRuleList, WKWebView};

use crate::sites::{self, Sites};
use crate::tab::extension_of;
use crate::update::{self, Manifest};

/// What EasyList and EasyPrivacy declare.
const EXPIRY: Duration = Duration::from_secs(4 * 24 * 60 * 60);
const CHECK_EVERY: f64 = 10.0 * 60.0;
const SITES_KEY: &str = "sitesWithoutBlocking";

pub struct Source {
    /// Where the compiled lists are.
    pub folder: PathBuf,
    /// URLs of the filter lists.
    pub urls: Vec<String>,
}

impl Source {
    /// `folder` is the one of the app.
    pub fn standard(folder: &Path) -> Self {
        Self {
            folder: folder.join("blocking"),
            urls: [
                "https://easylist.to/easylist/easylist.txt",
                "https://easylist.to/easylist/easyprivacy.txt",
                "https://easylist-downloads.adblockplus.org/easylistspanish.txt",
            ]
            .map(String::from)
            .into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    /// There are no lists yet.
    Preparing,
    On,
    /// The person turned it off for the site, or the page is one of an extension.
    Off,
}

pub struct Blocker {
    /// Without one nothing is ever blocked.
    source: Option<Source>,
    lists: RefCell<Vec<Retained<WKContentRuleList>>>,
    /// The previous ones, until no page has them.
    old_lists: RefCell<Vec<Retained<WKContentRuleList>>>,
    sites: RefCell<Sites>,
    /// Keeps the sites for the next run.
    defaults: Option<Retained<NSUserDefaults>>,
    updating: Cell<bool>,
}

impl Blocker {
    /// Waits for the lists of the last run, so that the first page is protected. Call it before the app runs.
    pub fn new(
        source: Option<Source>,
        defaults: Option<Retained<NSUserDefaults>>,
        mtm: MainThreadMarker,
    ) -> Rc<Self> {
        let sites = defaults
            .as_ref()
            .and_then(|defaults| defaults.stringArrayForKey(&NSString::from_str(SITES_KEY)))
            .map_or_else(Vec::new, |names| {
                names.iter().map(|name| name.to_string()).collect()
            });
        let lists = source.as_ref().map_or_else(Vec::new, |source| {
            update::wait(|done| look_up(source, mtm, done))
        });
        Rc::new(Self {
            source,
            lists: RefCell::new(lists),
            old_lists: RefCell::default(),
            sites: RefCell::new(Sites::new(sites)),
            defaults,
            updating: Cell::new(false),
        })
    }

    pub fn status(&self, url: Option<&NSURL>) -> Status {
        if self.lists.borrow().is_empty() {
            Status::Preparing
        } else if extension_of(url).is_some()
            || host(url).is_some_and(|host| self.sites.borrow().covers(&host))
        {
            Status::Off
        } else {
            Status::On
        }
    }

    /// Makes `page` block what it has to while it shows `url`.
    pub fn apply(&self, page: &WKWebView, url: Option<&NSURL>) {
        // Those of the extensions are in the same place, and they have to stay.
        let lists = self.lists.borrow().clone();
        let old = self.old_lists.borrow().clone();
        unsafe {
            let controller = page.configuration().userContentController();
            for list in old.iter().chain(&lists) {
                controller.removeContentRuleList(list);
            }
            if self.status(url) == Status::On {
                for list in &lists {
                    controller.addContentRuleList(list);
                }
            }
        }
    }

    pub fn can_toggle(&self, url: Option<&NSURL>) -> bool {
        host(url).is_some() && self.status(url) != Status::Preparing
    }

    /// Turns blocking off or on for the site of `url`. The pages do not change until the next `apply`.
    pub fn toggle(&self, url: Option<&NSURL>) {
        let Some(host) = host(url) else { return };
        self.sites.borrow_mut().toggle(&host);
        if let Some(defaults) = &self.defaults {
            let names: Retained<NSArray<NSString>> = self
                .sites
                .borrow()
                .names()
                .iter()
                .map(|name| NSString::from_str(name))
                .collect();
            // SAFETY: an array of strings can be kept in the defaults.
            unsafe { defaults.setObject_forKey(Some(&names), &NSString::from_str(SITES_KEY)) };
        }
    }

    /// Updates the lists now and later, whenever they need it. Calls `changed` each time there are new ones.
    pub fn keep_updated(self: &Rc<Self>, changed: impl Fn() + 'static) {
        let (this, changed) = (Rc::clone(self), Rc::new(changed));
        let check = move || this.update_if_due(Rc::clone(&changed) as Rc<dyn Fn()>);
        check();
        let check = RcBlock::new(move |_| check());
        // SAFETY: the main thread schedules the timer and runs it.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(CHECK_EVERY, true, &check)
        };
        timer.setTolerance(CHECK_EVERY / 5.0);
    }

    fn update_if_due(self: &Rc<Self>, changed: Rc<dyn Fn()>) {
        let Some(source) = &self.source else { return };
        let is_fresh =
            Manifest::read(&source.folder).is_some_and(|manifest| !manifest.is_older_than(EXPIRY));
        if self.updating.get() || is_fresh && !self.lists.borrow().is_empty() {
            return;
        }
        let Ok(mut process) = start_update(source) else {
            return;
        };
        self.updating.set(true);
        let mtm = MainThreadMarker::new().expect("the main thread checks the lists");
        let back = MainThreadBound::new((Rc::clone(self), changed), mtm);
        thread::spawn(move || {
            let updated = process.wait().is_ok_and(|status| status.success());
            DispatchQueue::main().exec_async(move || {
                let mtm = MainThreadMarker::new().expect("the main queue");
                let (this, changed) = back.into_inner(mtm);
                this.updating.set(false);
                if updated {
                    this.reload(changed, mtm);
                }
            });
        });
    }

    fn reload(self: Rc<Self>, changed: Rc<dyn Fn()>, mtm: MainThreadMarker) {
        let this = Rc::clone(&self);
        let Some(source) = &self.source else { return };
        look_up(source, mtm, move |lists| {
            if !lists.is_empty() {
                this.old_lists.replace(this.lists.replace(lists));
                changed();
                this.old_lists.take();
            }
        });
    }
}

fn start_update(source: &Source) -> io::Result<std::process::Child> {
    Command::new(std::env::current_exe()?)
        .arg("--update-lists")
        .arg(&source.folder)
        .args(&source.urls)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
}

/// Gives `done` the whole set that the manifest names, or nothing.
fn look_up(
    source: &Source,
    mtm: MainThreadMarker,
    done: impl Fn(Vec<Retained<WKContentRuleList>>) + 'static,
) {
    let Some(manifest) = Manifest::read(&source.folder) else {
        return done(Vec::new());
    };
    let store = update::store(&source.folder, mtm);
    let count = manifest.lists.len();
    let found = RefCell::new(Vec::new());
    let one = RcBlock::new(move |list: *mut WKContentRuleList, _: *mut NSError| {
        // SAFETY: WebKit passes a valid list or null.
        found.borrow_mut().push(unsafe { Retained::retain(list) });
        if found.borrow().len() == count {
            done(
                found
                    .take()
                    .into_iter()
                    .collect::<Option<_>>()
                    .unwrap_or_default(),
            );
        }
    });
    for name in &manifest.lists {
        unsafe {
            store.lookUpContentRuleListForIdentifier_completionHandler(
                Some(&NSString::from_str(name)),
                Some(&one),
            )
        };
    }
}

/// The site of a web page, as a person would name it.
pub fn site(url: Option<&NSURL>) -> Option<String> {
    host(url).map(|host| sites::name(&host).into())
}

fn host(url: Option<&NSURL>) -> Option<String> {
    let url = url?;
    let scheme = url.scheme()?.to_string();
    let host = url
        .host()
        .filter(|_| scheme == "http" || scheme == "https")?;
    Some(host.to_string())
}
