//! `bruma --update-lists <folder> <url>... [--scriptlets <url>...]`: downloads the filter lists and compiles them for WebKit.
//!
//! A process of its own, because converting and compiling leave over 150 MB behind in the one that does it.
//! The manifest names the set in use. It changes in one step, so a failure at any point leaves the previous set.

use std::cell::Cell;
use std::error::Error;
use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use block2::RcBlock;
use bruma_core::receive;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_foundation::*;
use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore};
use serde_json::{Value, json};

use crate::{filters, scriptlets};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// What comes before the URLs of the lists that are only read for their scriptlets.
pub const SCRIPTLETS: &str = "--scriptlets";
const MANIFEST: &str = "manifest.json";
/// In seconds. Without a limit, a server that never finishes would block every later update.
const DOWNLOAD_LIMIT: f64 = 300.0;
/// In bytes. The longest of the lists that Bruma asks for has less than five megabytes.
const LONGEST_LIST: usize = 32 << 20;

pub struct Manifest {
    /// Since 1970.
    time: Duration,
    /// Identifiers in the store.
    pub lists: Vec<String>,
    /// Lines of the filter lists that `scriptlets` follows.
    pub scriptlets: Vec<String>,
    urls: Vec<String>,
    /// The `filters::VERSION` that converted them.
    version: u64,
}

impl Manifest {
    /// `None` when there is no set that can be used.
    pub fn read(folder: &Path) -> Option<Self> {
        let manifest: Value =
            serde_json::from_slice(&fs::read(folder.join(MANIFEST)).ok()?).ok()?;
        let texts = |value: &Value| -> Option<Vec<String>> {
            let text = |value: &Value| value.as_str().map(String::from);
            value.as_array()?.iter().map(text).collect()
        };
        let lists = texts(&manifest["lists"])?;
        let time = Duration::from_secs(manifest["time"].as_u64()?);
        (!lists.is_empty()).then(|| Self {
            time,
            lists,
            // The first manifests did not have these, so their set is due.
            scriptlets: texts(&manifest["scriptlets"]).unwrap_or_default(),
            urls: texts(&manifest["urls"]).unwrap_or_default(),
            version: manifest["version"].as_u64().unwrap_or_default(),
        })
    }

    /// Whether this Bruma would make the same set from the same lists.
    pub fn is_made_from(&self, urls: &[String]) -> bool {
        self.version == filters::VERSION && self.urls == urls
    }

    /// A time in the future is a clock that was wrong, so it counts as old.
    pub fn is_older_than(&self, age: Duration) -> bool {
        now().abs_diff(self.time) > age
    }

    fn write(&self, folder: &Path) -> io::Result<()> {
        let new = folder.join("manifest.new");
        fs::write(
            &new,
            json!({
                "time": self.time.as_secs(),
                "lists": self.lists,
                "scriptlets": self.scriptlets,
                "urls": self.urls,
                "version": self.version,
            })
            .to_string(),
        )?;
        fs::rename(new, folder.join(MANIFEST))
    }
}

pub fn run(folder: &Path, urls: &[&str], mtm: MainThreadMarker) -> Result<()> {
    fs::create_dir_all(folder)?;
    // Two updates at once would remove each other's lists. The lock goes away with the process.
    let lock = File::open(folder)?;
    lock.try_lock()?;
    exclude_from_backups(folder);

    let (block, page) = match urls.iter().position(|url| *url == SCRIPTLETS) {
        Some(at) => (&urls[..at], &urls[at + 1..]),
        None => (urls, &[][..]),
    };
    let texts = download(block)?;
    let scriptlets = download(page).map_or_else(
        |error| {
            eprintln!("{error}");
            Manifest::read(folder).map_or_else(Vec::new, |manifest| manifest.scriptlets)
        },
        |texts| scriptlets::choose(&texts),
    );
    let store = store(folder, mtm);
    remove_unused(&store, folder);
    let converted = require_rules(filters::convert(texts, filters::MAX_RULES))?;
    let time = now();
    let mut lists = Vec::new();
    for (index, rules) in converted.iter().enumerate() {
        let name = format!("{}-{index}", time.as_nanos());
        compile(&store, &name, rules)?;
        lists.push(name);
    }
    Manifest {
        time,
        lists,
        scriptlets,
        urls: urls.iter().map(|&url| url.into()).collect(),
        version: filters::VERSION,
    }
    .write(folder)?;
    remove_unused(&store, folder);
    Ok(())
}

/// A list with no blocking rule at all would replace the ones in use with nothing.
fn require_rules(converted: Vec<String>) -> Result<Vec<String>> {
    // A quote inside of a text has a `\` before it, so this is only found where a rule says what it does.
    let blocks = |list: &String| list.contains(r#""type":"block""#);
    if !converted.iter().any(blocks) {
        return Err("the lists have no usable rule".into());
    }
    Ok(converted)
}

fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

fn exclude_from_backups(folder: &Path) {
    let url = NSURL::from_directory_path(folder);
    let yes = NSNumber::new_bool(true);
    // SAFETY: the key takes a boolean number.
    let _ = url.map(|url| unsafe {
        url.setResourceValue_forKey_error(Some(&yes), NSURLIsExcludedFromBackupKey)
    });
}

pub fn store(folder: &Path, mtm: MainThreadMarker) -> Retained<WKContentRuleListStore> {
    let url = NSURL::from_directory_path(folder);
    unsafe { WKContentRuleListStore::storeWithURL(url.as_deref(), mtm) }
        .expect("a store for a folder")
}

/// All of them, or nothing.
fn download(urls: &[&str]) -> Result<Vec<String>> {
    let configuration = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    configuration.setTimeoutIntervalForResource(DOWNLOAD_LIMIT);
    let session = NSURLSession::sessionWithConfiguration(&configuration);
    let mut answers = Vec::new();
    for url in urls {
        let address = NSURL::URLWithString(&NSString::from_str(url)).ok_or("not a URL")?;
        let (send, answer) = mpsc::channel();
        receive::get(&session, &address, LONGEST_LIST, move |got| {
            let list = got.and_then(|data| filter_list(data).ok_or("not a filter list".into()));
            let _ = send.send(list);
        });
        answers.push((url, answer));
    }
    answers
        .into_iter()
        .map(|(url, answer)| Ok(answer.recv()?.map_err(|error| format!("{url}: {error}"))?))
        .collect()
}

/// A network with a sign-in page answers any address with that page, and says that all went well.
fn filter_list(data: Vec<u8>) -> Option<String> {
    let text = String::from_utf8(data).ok()?;
    text.starts_with(['[', '!']).then_some(text)
}

fn compile(store: &WKContentRuleListStore, name: &str, rules: &str) -> Result<()> {
    let error = wait(|done| {
        let done = RcBlock::new(move |_: *mut WKContentRuleList, error: *mut NSError| {
            // SAFETY: WebKit passes a valid error or null.
            done(unsafe { error.as_ref() }.map(|error| error.to_string()));
        });
        let (name, rules) = (NSString::from_str(name), NSString::from_str(rules));
        unsafe {
            store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                Some(&name),
                Some(&rules),
                Some(&done),
            );
        }
    });
    error.map_or(Ok(()), |error| Err(error.into()))
}

/// What the manifest does not name: the previous set, or what an update that failed left behind.
fn remove_unused(store: &WKContentRuleListStore, folder: &Path) {
    let used = Manifest::read(folder).map_or_else(Vec::new, |manifest| manifest.lists);
    let names = wait(|done| {
        let done = RcBlock::new(move |names: *mut NSArray<NSString>| {
            // SAFETY: WebKit passes a valid array or null.
            done(unsafe { names.as_ref() }.map_or_else(Vec::new, NSArray::to_vec));
        });
        unsafe { store.getAvailableContentRuleListIdentifiers(Some(&done)) };
    });
    for name in names
        .iter()
        .filter(|name| !used.contains(&name.to_string()))
    {
        wait(|done| {
            let done = RcBlock::new(move |_: *mut NSError| done(()));
            unsafe {
                store.removeContentRuleListForIdentifier_completionHandler(Some(name), Some(&done))
            };
        });
    }
}

/// Runs the main loop until `start` gets its answer. Not for when the app is already running.
pub fn wait<T: 'static>(start: impl FnOnce(Box<dyn Fn(T)>)) -> T {
    let answer = Rc::new(Cell::new(None));
    let slot = Rc::clone(&answer);
    start(Box::new(move |value| slot.set(Some(value))));
    loop {
        if let Some(value) = answer.take() {
            return value;
        }
        let (mode, end) = (unsafe { NSDefaultRunLoopMode }, NSDate::distantFuture());
        NSRunLoop::mainRunLoop().runMode_beforeDate(mode, &end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_without_a_usable_rule_are_not_accepted() {
        for text in ["[Adblock Plus]", "[Adblock Plus]\n##.banner", "@@||a.test^"] {
            assert!(require_rules(filters::convert(vec![text.into()], 10)).is_err());
        }
        let rules = filters::convert(vec!["||a.test^".into()], 10);
        assert!(require_rules(rules).is_ok());
    }
}
