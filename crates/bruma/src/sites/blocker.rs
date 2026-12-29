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

use bruma_blocking::scriptlets::Scriptlets;
use bruma_blocking::update::{self, Manifest};
use bruma_core::sites::{self, Rule, Sites};

use crate::page::tab::extension_of;

/// What EasyList and EasyPrivacy declare.
const EXPIRY: Duration = Duration::from_secs(4 * 24 * 60 * 60);
const CHECK_EVERY: f64 = 10.0 * 60.0;

pub struct Source {
    /// Where the compiled lists are.
    pub folder: PathBuf,
    /// URLs of the filter lists.
    pub urls: Vec<String>,
    /// URLs of the lists that are only read for their scriptlets.
    pub scriptlets: Vec<String>,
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
            // The first one has what YouTube needs, and the second one what changed this week.
            scriptlets: [
                "https://ublockorigin.github.io/uAssets/filters/filters.txt",
                "https://ublockorigin.github.io/uAssets/filters/quick-fixes.txt",
            ]
            .map(String::from)
            .into(),
        }
    }

    /// As `update::run` takes them.
    fn all_urls(&self) -> Vec<String> {
        let separator = (!self.scriptlets.is_empty()).then(|| update::SCRIPTLETS.into());
        let urls = self.urls.iter().cloned();
        urls.chain(separator)
            .chain(self.scriptlets.iter().cloned())
            .collect()
    }

    /// What the last update found for the pages.
    fn scriptlet_lines(&self) -> Vec<String> {
        Manifest::read(&self.folder).map_or_else(Vec::new, |manifest| manifest.scriptlets)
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
    scriptlets: Scriptlets,
    updating: Cell<bool>,
}

impl Blocker {
    /// Waits for the lists of the last run, so that the first page is protected. Call it before the app runs.
    pub fn new(source: Option<Source>, mtm: MainThreadMarker) -> Rc<Self> {
        let lists = source.as_ref().map_or_else(Vec::new, |source| {
            update::wait(|done| look_up(source, mtm, done))
        });
        let lines = source
            .as_ref()
            .map_or_else(Vec::new, Source::scriptlet_lines);
        Rc::new(Self {
            source,
            scriptlets: Scriptlets::new(&lines, mtm),
            lists: RefCell::new(lists),
            old_lists: RefCell::default(),
            updating: Cell::new(false),
        })
    }

    /// `sites` is what the person decided for the tab with `url`.
    pub fn status(&self, url: Option<&NSURL>, sites: &Sites) -> Status {
        if extension_of(url).is_some()
            || host(url).is_some_and(|host| sites.has(&host, Rule::ShowsAds))
        {
            Status::Off
        } else if self.lists.borrow().is_empty() {
            Status::Preparing
        } else {
            Status::On
        }
    }

    /// Whether the list with that name is one of Bruma, and not of an extension.
    pub fn has(&self, name: &NSString) -> bool {
        let lists = self.lists.borrow();
        let mut names = lists.iter().map(|list| unsafe { list.identifier() });
        names.any(|own| *own == *name)
    }

    /// Makes `page` block what the status of its address says.
    pub fn apply(&self, page: &WKWebView, status: Status) {
        // Those of the extensions are in the same place, and they have to stay.
        let lists = self.lists.borrow().clone();
        let old = self.old_lists.borrow().clone();
        unsafe {
            let controller = page.configuration().userContentController();
            for list in old.iter().chain(&lists) {
                controller.removeContentRuleList(list);
            }
            if status == Status::On {
                for list in &lists {
                    controller.addContentRuleList(list);
                }
            }
            // The ones that come with Bruma do not wait for the lists.
            let has_scriptlets = self.source.is_some() && status != Status::Off;
            self.scriptlets.apply(&controller, has_scriptlets);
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
        let is_fresh = Manifest::read(&source.folder).is_some_and(|manifest| {
            !manifest.is_older_than(EXPIRY) && manifest.is_made_from(&source.all_urls())
        });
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
                let lines = this.source.as_ref().map(Source::scriptlet_lines);
                this.scriptlets.renew(&lines.unwrap_or_default(), mtm);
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
        .args(source.all_urls())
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

pub fn host(url: Option<&NSURL>) -> Option<String> {
    let url = url?;
    let scheme = url.scheme()?.to_string();
    let host = url
        .host()
        .filter(|_| scheme == "http" || scheme == "https")?;
    Some(host.to_string())
}
