//! Blocks ads and trackers in the pages, with rule lists that another process keeps up to date (see `update`).

use std::cell::{Cell, RefCell};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::Arc;
use std::thread;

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

/// In seconds, like the ones below.
const CHECK_EVERY: f64 = 10.0 * 60.0;
/// The wait after an update that failed when nothing is blocked yet. It doubles each time, up to `CHECK_EVERY`.
const FIRST_RETRY: f64 = 2.0;
/// With a set in place the wait starts at `CHECK_EVERY`, and doubles up to this.
const LONGEST_RETRY: f64 = 60.0 * 60.0;

pub struct Source {
    /// Where the compiled lists are.
    pub folder: PathBuf,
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
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    /// There are no lists yet.
    Preparing,
    On,
    /// The person turned it off for the site, or the page is one of an extension.
    Off,
}

/// What the process that updates the lists says.
#[derive(Clone, Copy, PartialEq)]
enum News {
    /// There are new rules, and it goes on with the scriptlets.
    Rules,
    /// It ended well.
    Updated,
    Failed,
}

pub struct Blocker {
    /// Without one nothing is ever blocked.
    source: Option<Source>,
    lists: RefCell<Vec<Retained<WKContentRuleList>>>,
    /// The previous ones, until no page has them.
    old_lists: RefCell<Vec<Retained<WKContentRuleList>>>,
    scriptlets: Scriptlets,
    /// The updates in a row that failed.
    failures: Cell<i32>,
}

impl Blocker {
    /// Waits for the lists of the last run, so that the first page is protected. Call it before the app runs.
    pub fn new(source: Option<Source>, mtm: MainThreadMarker) -> Rc<Self> {
        let known = source.as_ref().and_then(|source| {
            let manifest = Manifest::read(&source.folder)?;
            let lists = update::wait(|done| look_up(source, &manifest.lists, mtm, done));
            Some((lists, manifest.scriptlets))
        });
        let (lists, lines) = known.unwrap_or_default();
        Rc::new(Self {
            source,
            scriptlets: Scriptlets::new(&lines, mtm),
            lists: RefCell::new(lists),
            old_lists: RefCell::default(),
            failures: Cell::new(0),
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
        self.update_if_due(Rc::new(changed));
    }

    /// Only one check waits at any time, so that the retries never add up.
    fn check_in(self: Rc<Self>, wait: f64, changed: Rc<dyn Fn()>) {
        let check = RcBlock::new(move |_| self.update_if_due(Rc::clone(&changed)));
        // SAFETY: the main thread schedules the timer and runs it.
        let timer =
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(wait, false, &check) };
        timer.setTolerance(wait / 5.0);
    }

    fn update_if_due(self: &Rc<Self>, changed: Rc<dyn Fn()>) {
        let Some(source) = &self.source else { return };
        let is_fresh = Manifest::read(&source.folder).is_some_and(|manifest| {
            !manifest.is_old() && manifest.is_made_from(&source.all_urls())
        });
        if is_fresh && !self.lists.borrow().is_empty() {
            return Rc::clone(self).check_in(CHECK_EVERY, changed);
        }
        let Ok(mut process) = start_update(source) else {
            return Rc::clone(self).check_in(CHECK_EVERY, changed);
        };
        let mtm = MainThreadMarker::new().expect("the main thread checks the lists");
        let back = Arc::new(MainThreadBound::new((Rc::clone(self), changed), mtm));
        thread::spawn(move || {
            let tell = |news| {
                let back = Arc::clone(&back);
                DispatchQueue::main().exec_async(move || {
                    let mtm = MainThreadMarker::new().expect("the main queue");
                    let (this, changed) = back.get(mtm);
                    Rc::clone(this).learn(news, Rc::clone(changed), mtm);
                });
            };
            let output = process.stdout.take().map(BufReader::new);
            for _ in output.into_iter().flat_map(BufRead::lines) {
                tell(News::Rules);
            }
            let updated = process.wait().is_ok_and(|status| status.success());
            tell(if updated { News::Updated } else { News::Failed });
        });
    }

    fn learn(self: Rc<Self>, news: News, changed: Rc<dyn Fn()>, mtm: MainThreadMarker) {
        if news != News::Failed {
            Rc::clone(&self).reload(Rc::clone(&changed), mtm);
        }
        let wait = match news {
            News::Rules => return,
            News::Updated => {
                self.failures.set(0);
                CHECK_EVERY
            }
            News::Failed => {
                let failures = self.failures.get();
                self.failures.set(failures.saturating_add(1));
                retry_after(failures, self.lists.borrow().is_empty())
            }
        };
        self.check_in(wait, changed);
    }

    fn reload(self: Rc<Self>, changed: Rc<dyn Fn()>, mtm: MainThreadMarker) {
        let this = Rc::clone(&self);
        let Some(source) = &self.source else { return };
        let Some(manifest) = Manifest::read(&source.folder) else {
            return;
        };
        let lines = manifest.scriptlets;
        look_up(source, &manifest.lists, mtm, move |lists| {
            if !lists.is_empty() {
                this.old_lists.replace(this.lists.replace(lists));
                this.scriptlets.renew(&lines, mtm);
                changed();
                this.old_lists.take();
            }
        });
    }
}

/// How long to wait after an update that failed, when `failures` before it did too.
fn retry_after(failures: i32, is_first: bool) -> f64 {
    let (first, most) = if is_first {
        (FIRST_RETRY, CHECK_EVERY)
    } else {
        (CHECK_EVERY, LONGEST_RETRY)
    };
    most.min(first * 2_f64.powi(failures))
}

fn start_update(source: &Source) -> io::Result<std::process::Child> {
    Command::new(std::env::current_exe()?)
        .arg("--update-lists")
        .arg(&source.folder)
        .args(source.all_urls())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
}

/// Gives `done` the whole set with those names, or nothing.
fn look_up(
    source: &Source,
    names: &[String],
    mtm: MainThreadMarker,
    done: impl Fn(Vec<Retained<WKContentRuleList>>) + 'static,
) {
    let store = update::store(&source.folder, mtm);
    let count = names.len();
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
    for name in names {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_retries_slow_down() {
        let waits = |is_first| [0, 1, 2, 8, 9, 5000].map(|n| retry_after(n, is_first));
        assert_eq!(waits(true), [2.0, 4.0, 8.0, 512.0, 600.0, 600.0]);
        assert_eq!(
            waits(false),
            [600.0, 1200.0, 2400.0, 3600.0, 3600.0, 3600.0]
        );
    }
}
