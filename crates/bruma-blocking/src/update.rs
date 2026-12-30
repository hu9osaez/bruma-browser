//! `bruma --update-lists <folder> <url>... [--scriptlets <url>...]`: downloads the filter lists and compiles them for WebKit.
//!
//! A process of its own, because converting and compiling leave over 150 MB behind in the one that does it.
//! The manifest names the set in use. It changes in one step, so a failure at any point leaves the previous set.

use std::cell::Cell;
use std::error::Error;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
/// In seconds, for all the lists together. Without a limit, a server that never finishes would block every later update.
const DOWNLOAD_LIMIT: f64 = 600.0;
/// How long nothing at all can come before the first set goes on without the lists that are left. A slow list is not one of
/// those: it gets something all the time.
const PATIENCE: Duration = Duration::from_secs(15);
/// What EasyList and EasyPrivacy declare.
const EXPIRY: Duration = Duration::from_secs(4 * 24 * 60 * 60);
/// For the first set in a row that lacks a list. Each one after it lasts twice as long. Bruma looks every ten minutes, and
/// with the same time here the clock would decide whether that look finds it old or only the next one.
const PARTIAL_EXPIRY: Duration = Duration::from_secs(9 * 60);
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
    /// Those of `urls` that the set lacks.
    missing: Vec<String>,
    /// How many sets in a row lacked something, this one included.
    partial: u32,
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
            missing: texts(&manifest["missing"]).unwrap_or_default(),
            partial: manifest["partial"]
                .as_u64()
                .and_then(|partial| partial.try_into().ok())
                .unwrap_or_default(),
        })
    }

    /// Whether this Bruma would make the same set from the same lists.
    pub fn is_made_from(&self, urls: &[String]) -> bool {
        self.version == filters::VERSION && self.urls == urls
    }

    /// A time in the future is a clock that was wrong, so it counts as old.
    pub fn is_old(&self) -> bool {
        now().abs_diff(self.time) > self.expiry()
    }

    fn expiry(&self) -> Duration {
        match self.partial {
            0 => EXPIRY,
            partial => EXPIRY.min(PARTIAL_EXPIRY * 2_u32.saturating_pow(partial - 1)),
        }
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
                "missing": self.missing,
                "partial": self.partial,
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
    let had = Manifest::read(folder);
    let configuration = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    configuration.setTimeoutIntervalForResource(DOWNLOAD_LIMIT);
    let session = NSURLSession::sessionWithConfiguration(&configuration);
    let (block, page) = (
        Downloads::start(&session, block)?,
        Downloads::start(&session, page)?,
    );
    let (texts, missing) = block.finish(had.is_none().then_some(PATIENCE));
    if texts.is_empty() || !is_enough(&missing, had.as_ref()) {
        return Err("the lists did not come".into());
    }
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
    let write = |scriptlets: &[String], missing_too: &[String]| {
        let missing = [&missing[..], missing_too].concat();
        let before = had.as_ref().map_or(0, |had| had.partial);
        Manifest {
            time,
            lists: lists.clone(),
            scriptlets: scriptlets.into(),
            urls: urls.iter().map(|&url| url.into()).collect(),
            version: filters::VERSION,
            partial: if missing.is_empty() {
                0
            } else {
                before.saturating_add(1)
            },
            missing,
        }
        .write(folder)
    };
    let (kept, lacked) = match &had {
        Some(had) => (had.scriptlets.clone(), page.among(&had.missing)),
        None => (Vec::new(), page.urls.clone()),
    };
    if !page.have_ended() {
        write(&kept, &lacked)?;
        // Whoever started this can use the rules already.
        let _ = writeln!(io::stdout());
    }
    let (texts, missing) = page.finish(None);
    if is_enough(&missing, had.as_ref()) {
        write(&scriptlets::choose(&texts), &missing)?;
    } else {
        write(&kept, &lacked)?;
    }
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

/// Whether a set without `missing` has all that the one in place has. For a whole one it is all or nothing.
fn is_enough(missing: &[String], had: Option<&Manifest>) -> bool {
    had.is_none_or(|had| missing.iter().all(|url| had.missing.contains(url)))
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

/// Lists that are on their way, all at once.
struct Downloads {
    urls: Vec<String>,
    tasks: Vec<Retained<NSURLSessionDataTask>>,
    /// The place of each one in `urls`, and its text or why there is none.
    answers: mpsc::Receiver<(usize, std::result::Result<String, String>)>,
}

impl Downloads {
    fn start(session: &NSURLSession, urls: &[&str]) -> Result<Self> {
        let (send, answers) = mpsc::channel();
        let mut tasks = Vec::new();
        for (index, url) in urls.iter().enumerate() {
            let address = NSURL::URLWithString(&NSString::from_str(url)).ok_or("not a URL")?;
            let send = send.clone();
            tasks.push(receive::get(session, &address, LONGEST_LIST, move |got| {
                let list = got.and_then(|data| filter_list(data).ok_or("not a filter list".into()));
                let _ = send.send((index, list));
            }));
        }
        Ok(Self {
            urls: urls.iter().map(|&url| url.into()).collect(),
            tasks,
            answers,
        })
    }

    fn have_ended(&self) -> bool {
        let mut tasks = self.tasks.iter();
        tasks.all(|task| task.state() == NSURLSessionTaskState::Completed)
    }

    /// Those of its URLs that are in `urls` too.
    fn among(&self, urls: &[String]) -> Vec<String> {
        let own = self.urls.iter().filter(|url| urls.contains(url));
        own.cloned().collect()
    }

    /// The texts that came, and the URLs of the others. With `patience` it ends without the ones that are left when one came
    /// and nothing more did for that long.
    fn finish(self, patience: Option<Duration>) -> (Vec<String>, Vec<String>) {
        let mut texts = vec![None; self.urls.len()];
        let mut left = self.urls.len();
        let (mut bytes, mut last) = (0, Instant::now());
        while left > 0 {
            if let Ok((index, answer)) = self.answers.recv_timeout(Duration::from_secs(1)) {
                left -= 1;
                texts[index] = answer
                    .map_err(|error| eprintln!("{}: {error}", self.urls[index]))
                    .ok();
            }
            let now = self.tasks.iter().map(|task| task.countOfBytesReceived());
            let now: i64 = now.sum();
            if now != bytes {
                (bytes, last) = (now, Instant::now());
            }
            if patience.is_some_and(|patience| last.elapsed() > patience)
                && texts.iter().any(Option::is_some)
            {
                break;
            }
        }
        let missing = self.urls.into_iter().zip(&texts);
        let missing = missing.filter(|(_, text)| text.is_none());
        let missing = missing.map(|(url, _)| url).collect();
        (texts.into_iter().flatten().collect(), missing)
    }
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

    fn set(missing: &[&str], partial: u32) -> Manifest {
        Manifest {
            time: now(),
            lists: vec!["1-0".into()],
            scriptlets: Vec::new(),
            urls: Vec::new(),
            version: filters::VERSION,
            missing: missing.iter().map(|&url| url.into()).collect(),
            partial,
        }
    }

    #[test]
    fn a_partial_set_lasts_longer_each_time() {
        let minutes = |partial| set(&["b"], partial).expiry().as_secs() / 60;
        let waits = [1, 2, 3, 10, 11, 40].map(minutes);
        assert_eq!(waits, [9, 18, 36, 4608, 5760, 5760]);
        assert_eq!(minutes(0), 5760);
    }

    #[test]
    fn a_set_gives_way_only_to_one_that_lacks_nothing_more() {
        let is_enough = |missing: &[&str], had: Option<&Manifest>| {
            super::is_enough(&set(missing, 0).missing, had)
        };
        let (whole, partial) = (set(&[], 0), set(&["b"], 1));
        assert!(is_enough(&["a", "b"], None));
        assert!(is_enough(&[], Some(&whole)) && !is_enough(&["b"], Some(&whole)));
        assert!(is_enough(&["b"], Some(&partial)) && !is_enough(&["a"], Some(&partial)));
    }
}
