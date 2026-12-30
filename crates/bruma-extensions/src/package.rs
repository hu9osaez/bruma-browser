use std::borrow::Cow;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use bruma_core::many;
use objc2::AnyThread;
use objc2_foundation::{NSData, NSDataBase64DecodingOptions, NSString};
use rust_i18n::t;
use serde_json::{Value, json};

use crate::crx;
use crate::sha256::sha256;
use crate::store::LONGEST_HEADER;

/// The error is the name of a text for the person who installs. `why` says it.
pub type Result<T> = std::result::Result<T, &'static str>;

pub fn why(refused: &'static str) -> Cow<'static, str> {
    t!(refused)
}

const MANIFEST: &str = "manifest.json";
const NOT_A_PACKAGE: &str = "refused.not_a_package";
pub(crate) const UNREADABLE: &str = "refused.unreadable";
const NO_ROOM: &str = "refused.no_room";
const TOO_LARGE: &str = "refused.too_large";
/// What an unpacked package can have. A small file can unpack to more than what fits on the disk.
const MOST_BYTES: u64 = 512 << 20;
const MOST_FILES: usize = 50_000;
const LONGEST_WAIT: Duration = Duration::from_secs(120);
/// The largest file with data that Bruma reads whole, in bytes. The lists of rules have a few megabytes.
const LONGEST_JSON: u64 = 64 << 20;
/// A name longer than this would fill the window.
const LONGEST_NAME: usize = 75;
/// Chrome does not take a longer one.
const LONGEST_DESCRIPTION: usize = 132;
const MOST_SITES: usize = 6;
/// How much a question shows of what the package wrote, so that it cannot push away what Bruma says.
const LONGEST_SITE: usize = 60;
const LONGEST_PERMISSION: usize = 40;
const MOST_UNKNOWN: usize = 10;

/// As Chrome writes it: 32 letters from `a` to `p`, one for each hexadecimal digit.
#[derive(Clone, Debug, PartialEq)]
pub struct Id(String);

impl Id {
    pub fn parse(text: &str) -> Option<Self> {
        let valid = text.len() == 32 && text.bytes().all(|b| (b'a'..=b'p').contains(&b));
        valid.then(|| Self(text.into()))
    }

    pub(crate) fn from_bytes(bytes: [u8; 16]) -> Self {
        let digits = bytes.iter().flat_map(|byte| [byte >> 4, byte & 15]);
        Self(digits.map(|digit| char::from(b'a' + digit)).collect())
    }

    pub(crate) fn from_hash_of(data: &[u8]) -> Self {
        let hash = sha256(data);
        Self::from_bytes(hash[..16].try_into().expect("half a hash"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Files that pages of the web can open, where `*` stands for any text.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub file: String,
    /// Match patterns of the sites that can open it. `None` for all of them.
    pub sites: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub id: Id,
    /// Whether the signature of a .crx proves its identity. Any other package only says it.
    pub is_signed: bool,
    pub name: String,
    pub version: String,
    /// What it cannot work without.
    pub permissions: Vec<String>,
    /// Match patterns of the sites it reads and changes.
    pub sites: Vec<String>,
    /// Path of a file in the package.
    pub icon: Option<String>,
    pub offered: Vec<Offer>,
}

impl Package {
    /// Whether a page of the web can open the file `path`. `is_from` says whether that page fits a match pattern.
    pub fn offers(&self, path: &str, is_from: impl Fn(&str) -> bool) -> bool {
        let path = path.trim_start_matches('/');
        let mut files = self.offered.iter().filter(|offer| fits(path, &offer.file));
        // `offered/../secret.html` fits `offered/*`.
        is_inside(path)
            && files.any(|offer| {
                let sites = offer.sites.as_ref();
                sites.is_none_or(|sites| sites.iter().any(|site| is_from(site)))
            })
    }

    /// Leaves in the new folder `into` a copy of `source` (a folder, a .zip or a .crx) that WebKit can run.
    /// `languages` are the ones of the person, best first. A failure can leave something in `into`.
    pub fn unpack(source: &Path, into: &Path, languages: &[String]) -> Result<Self> {
        let kind = fs::metadata(source).map_err(|_| "refused.gone")?;
        fs::create_dir_all(into).map_err(|_| NO_ROOM)?;
        let mut signed_id = None;
        if kind.is_dir() {
            // Whatever else was chosen, like a home folder, is not worth copying.
            if !source.join(MANIFEST).is_file() {
                return Err("refused.no_manifest");
            }
            copy_folder(source, into)?;
        } else {
            signed_id = extract(source, into)?;
            check_folder(into)?;
        }
        let mut manifest = read_json(&into.join(MANIFEST)).ok_or("refused.bad_manifest")?;
        allow_redirects(&mut manifest);
        let package = Self::read(&manifest, signed_id, into, languages)?;
        adapt_rules(&manifest, into).map_err(|_| NO_ROOM)?;
        adapt_worker(&mut manifest, into).map_err(|_| NO_ROOM)?;
        fs::write(into.join(MANIFEST), manifest.to_string()).map_err(|_| NO_ROOM)?;
        Ok(package)
    }

    fn read(
        manifest: &Value,
        signed_id: Option<Id>,
        folder: &Path,
        languages: &[String],
    ) -> Result<Self> {
        let text = |key: &str| {
            let text = manifest[key].as_str().map(str::trim);
            text.filter(|text| !text.is_empty())
        };
        if !matches!(manifest["manifest_version"].as_u64(), Some(2 | 3)) {
            return Err("refused.strange_version");
        }
        let (Some(name), Some(version)) = (text("name"), text("version")) else {
            return Err("refused.no_name");
        };
        let default_locale = text("default_locale").unwrap_or_default();
        let default_name = translate(name, folder, default_locale).unwrap_or(name.into());
        let shown_name = translate_for(languages, name, folder);
        let shown_name = shown_name.unwrap_or_else(|| default_name.clone());

        let from_key = || Some(Id::from_hash_of(&decode_base64(text("key")?)?));
        let is_signed = signed_id.is_some();
        let id = signed_id
            .or_else(from_key)
            .unwrap_or_else(|| Id::from_hash_of(default_name.as_bytes()));

        let is_site = |text: &String| text.contains("://") || text == "<all_urls>";
        let (mut sites, permissions): (Vec<_>, Vec<_>) =
            strings(&manifest["permissions"]).partition(is_site);
        sites.extend(strings(&manifest["host_permissions"]));
        let scripts = manifest["content_scripts"].as_array().into_iter().flatten();
        sites.extend(scripts.flat_map(|script| strings(&script["matches"])));
        sites.sort();
        sites.dedup();
        // Version 2 has a list of files, and version 3 has lists of files with their sites.
        let offers = &manifest["web_accessible_resources"];
        let offer = |file: String, sites| Offer {
            file: file.trim_start_matches('/').into(),
            sites,
        };
        let lists = offers.as_array().into_iter().flatten();
        let some = lists.flat_map(|list| {
            let sites: Vec<_> = strings(&list["matches"]).collect();
            strings(&list["resources"]).map(move |file| offer(file, Some(sites.clone())))
        });
        let offered = strings(offers).map(|file| offer(file, None)).chain(some);
        let offered = offered.collect();
        Ok(Self {
            id,
            is_signed,
            name: one_line(&shown_name, LONGEST_NAME),
            version: one_line(version, LONGEST_NAME),
            permissions,
            sites,
            icon: icon(&manifest["icons"]),
            offered,
        })
    }
}

fn fits(text: &str, pattern: &str) -> bool {
    let Some((start, rest)) = pattern.split_once('*') else {
        return text == pattern;
    };
    let (middle, end) = rest.rsplit_once('*').unwrap_or(("", rest));
    let between = text
        .strip_prefix(start)
        .and_then(|text| text.strip_suffix(end));
    let Some(mut left) = between else {
        return false;
    };
    middle.split('*').all(|piece| {
        let found = left.split_once(piece);
        left = found.map_or("", |(_, after)| after);
        found.is_some()
    })
}

/// The smallest one that looks good at 32 points, or else the largest.
fn icon(icons: &Value) -> Option<String> {
    let sizes = icons.as_object()?.iter();
    let sizes = sizes.filter_map(|(size, file)| Some((size.parse::<u32>().ok()?, file.as_str()?)));
    let (_, file) = sizes.min_by_key(|(size, _)| (*size < 64, size.abs_diff(64)))?;
    let file = file.trim_start_matches('/');
    is_inside(file).then(|| file.into())
}

/// Whether a path from a manifest stays in its package.
pub fn is_inside(path: &str) -> bool {
    let mut parts = Path::new(path).components();
    parts.all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}

fn strings(list: &Value) -> impl Iterator<Item = String> {
    let list = list.as_array().into_iter().flatten();
    list.filter_map(|text| text.as_str().map(String::from))
}

/// The end of a host says whose it is.
fn with_end(host: &str, longest: usize) -> String {
    match host.char_indices().rev().nth(longest) {
        Some(_) => {
            let (start, _) = host.char_indices().rev().nth(longest - 2).expect("shorter");
            format!("…{}", &host[start..])
        }
        None => host.into(),
    }
}

fn one_line(text: &str, longest: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.chars().take(longest).collect()
}

/// Files that Windows editors made start with a byte order mark.
fn read_json(file: &Path) -> Option<Value> {
    let mut text = Vec::new();
    let file = File::open(file).ok()?;
    file.take(LONGEST_JSON + 1).read_to_end(&mut text).ok()?;
    if text.len() as u64 > LONGEST_JSON {
        return None;
    }
    serde_json::from_slice(text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&text)).ok()
}

fn is_locale(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn translate(text: &str, folder: &Path, locale: &str) -> Option<String> {
    let name = text.strip_prefix("__MSG_")?.strip_suffix("__")?;
    let locale = Some(locale).filter(|locale| is_locale(locale))?;
    let messages = read_json(&folder.join("_locales").join(locale).join("messages.json"))?;
    let (_, message) = messages
        .as_object()?
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))?;
    message["message"].as_str().map(String::from)
}

/// In the best of `languages` that has it. `es-CL` can be in the folder `es_CL` or in `es`.
fn translate_for(languages: &[String], text: &str, folder: &Path) -> Option<String> {
    let mut wanted = languages.iter().flat_map(|language| {
        let whole = language.replace('-', "_");
        let short = whole.split('_').next().unwrap_or_default().to_string();
        [whole, short]
    });
    wanted.find_map(|locale| translate(text, folder, &locale))
}

/// What the extension of that folder says about itself, in one line.
pub fn description(folder: &Path, languages: &[String]) -> Option<String> {
    let manifest = read_json(&folder.join(MANIFEST))?;
    let text = manifest["description"].as_str()?;
    let shown = translate_for(languages, text, folder)
        .or_else(|| translate(text, folder, manifest["default_locale"].as_str()?))
        .or_else(|| (!text.starts_with("__MSG_")).then(|| text.into()))?;
    let line = one_line(&shown, LONGEST_DESCRIPTION);
    (!line.is_empty()).then_some(line)
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let data = NSData::initWithBase64EncodedString_options(
        NSData::alloc(),
        &NSString::from_str(text),
        NSDataBase64DecodingOptions::IgnoreUnknownCharacters,
    );
    data.map(|data| data.to_vec())
}

/// Returns the identity that a .crx proves. One that does not is refused.
fn extract(file: &Path, into: &Path) -> Result<Option<Id>> {
    let mut package = File::open(file).map_err(|_| UNREADABLE)?;
    let mut start = [0; crx::START];
    let read = package.read_exact(&mut start).ok();
    let Some((version, length)) = read.and_then(|()| crx::read_start(&start)) else {
        return extract_zip(file, into).map(|()| None);
    };
    if version != crx::VERSION {
        return Err("refused.old_crx");
    }
    let mut header = Vec::new();
    if length > LONGEST_HEADER {
        return Err(NOT_A_PACKAGE);
    }
    let read = package.by_ref().take(length).read_to_end(&mut header);
    read.map_err(|_| UNREADABLE)?;

    // It has to be a file: read from a pipe, a .zip does not say which of its entries are links.
    let zip = into.with_extension("zip");
    let extracted = package
        .seek(SeekFrom::Start(crx::START as u64 + length))
        .and_then(|_| io::copy(&mut package, &mut File::create(&zip)?))
        // The copy, because the file can change in the meantime.
        .and_then(|_| crx::proven_id(&header, File::open(&zip)?))
        .map_err(|_| NO_ROOM)
        .and_then(|id| id.ok_or("refused.bad_signature"))
        .and_then(|id| extract_zip(&zip, into).map(|()| Some(id)));
    let _ = fs::remove_file(&zip);
    extracted
}

/// `tar` refuses on its own absolute paths, `..`, and going through links.
fn extract_zip(zip: &Path, into: &Path) -> Result<()> {
    let mut tar = Command::new("/usr/bin/tar")
        .args([OsStr::new("-xf"), zip.as_os_str()])
        .args([OsStr::new("-C"), into.as_os_str()])
        // Without a language it fails with any name that is not plain ASCII.
        .env("LC_ALL", "en_US.UTF-8")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| NOT_A_PACKAGE)?;
    let extracted = watch(&mut tar, into);
    if extracted.is_err() {
        // It has ended already when nothing was too large.
        let _ = tar.kill();
        let _ = tar.wait();
    }
    extracted
}

/// Waits for `tar`, and fails as soon as what it left in `into` is too large: what an archive says of its sizes can be false.
fn watch(tar: &mut Child, into: &Path) -> Result<()> {
    let start = Instant::now();
    let mut pause = Duration::from_millis(5);
    loop {
        let ended = tar.try_wait().map_err(|_| NOT_A_PACKAGE)?;
        let mut left = (MOST_BYTES, MOST_FILES);
        if !fits_in(into, &mut left) || start.elapsed() > LONGEST_WAIT {
            return Err(TOO_LARGE);
        }
        match ended {
            Some(status) if status.success() => return Ok(()),
            Some(_) => return Err(NOT_A_PACKAGE),
            None => thread::sleep(pause),
        }
        pause = (pause * 2).min(Duration::from_millis(100));
    }
}

/// Takes from `left` the bytes and the files of a folder. Something that goes away meanwhile does not count.
fn fits_in(folder: &Path, left: &mut (u64, usize)) -> bool {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .all(|entry| {
            let Ok(about) = entry.metadata() else {
                return true;
            };
            let bytes = left
                .0
                .checked_sub(if about.is_dir() { 0 } else { about.len() });
            let (Some(bytes), Some(files)) = (bytes, left.1.checked_sub(1)) else {
                return false;
            };
            *left = (bytes, files);
            !about.is_dir() || fits_in(&entry.path(), left)
        })
}

const NOT_PLAIN: &str = "refused.not_plain";

fn copy_folder(from: &Path, into: &Path) -> Result<()> {
    for (entry, is_folder) in entries(from)? {
        let to = into.join(entry.file_name().expect("an entry has a name"));
        if is_folder {
            fs::create_dir(&to).map_err(|_| NO_ROOM)?;
            copy_folder(&entry, &to)?;
        } else {
            fs::copy(&entry, &to).map_err(|_| NO_ROOM)?;
        }
    }
    Ok(())
}

fn check_folder(folder: &Path) -> Result<()> {
    for (entry, is_folder) in entries(folder)? {
        if is_folder {
            check_folder(&entry)?;
        }
    }
    Ok(())
}

/// What is in a folder, and whether each thing is a folder too. Fails when there is something that is neither that nor a file.
fn entries(folder: &Path) -> Result<Vec<(PathBuf, bool)>> {
    let unreadable = |_| "refused.part_unreadable";
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let kind = entry.file_type().map_err(unreadable)?;
        if !kind.is_file() && !kind.is_dir() {
            return Err(NOT_PLAIN);
        }
        found.push((entry.path(), kind.is_dir()));
    }
    Ok(found)
}

/// In Chrome the rules of an extension can redirect on the sites that it has access to. WebKit wants a second permission.
fn allow_redirects(manifest: &mut Value) {
    const REDIRECTS: &str = "declarativeNetRequestWithHostAccess";
    let permissions = manifest.get_mut("permissions");
    if let Some(permissions) = permissions.and_then(Value::as_array_mut)
        && permissions.contains(&json!("declarativeNetRequest"))
        && !permissions.contains(&json!(REDIRECTS))
    {
        permissions.push(json!(REDIRECTS));
    }
}

fn adapt_rules(manifest: &Value, folder: &Path) -> io::Result<()> {
    let lists = manifest["declarative_net_request"]["rule_resources"].as_array();
    let files = lists.into_iter().flatten().filter_map(|list| {
        let file = list["path"].as_str()?.trim_start_matches('/');
        is_inside(file).then(|| folder.join(file))
    });
    for file in files {
        // Some lists have megabytes, and very few have such a rule.
        let text = fs::read_to_string(&file).unwrap_or_default();
        if !text.contains("\"regexFilter\"") || !text.contains("\"requestDomains\"") {
            continue;
        }
        if let Some(Value::Array(rules)) = read_json(&file) {
            let rules: Vec<_> = rules.into_iter().filter_map(fit_rule).collect();
            fs::write(&file, Value::Array(rules).to_string())?;
        }
    }
    Ok(())
}

/// WebKit ignores `requestDomains` next to `regexFilter`, and the rule would act on every site. Without the rule an
/// advertisement can pass, but no site breaks. `compat.js` does the same for the rules that an extension adds later.
fn fit_rule(mut rule: Value) -> Option<Value> {
    let condition = rule.get_mut("condition").and_then(Value::as_object_mut);
    let Some(condition) = condition.filter(|condition| condition.contains_key("regexFilter"))
    else {
        return Some(rule);
    };
    let Some(domains) = condition.remove("requestDomains") else {
        return Some(rule);
    };
    let only_pages = condition.get("resourceTypes") == Some(&json!(["main_frame"]));
    // For WebKit a page that loads is the one that asks for itself.
    let before = condition.insert("initiatorDomains".into(), domains);
    (only_pages && before.is_none()).then_some(rule)
}

/// Puts a worker before the one of the extension, so that `compat.js` and `worker.js` run first.
fn adapt_worker(manifest: &mut Value, folder: &Path) -> io::Result<()> {
    let background = &mut manifest["background"];
    let Some(worker) = background["service_worker"].as_str() else {
        return Ok(());
    };
    // Next to the original, because it finds the rest of its scripts from there.
    let worker = worker.trim_start_matches('/').to_string();
    let (place, original) = match worker.rfind('/') {
        Some(end) => worker.split_at(end + 1),
        None => ("", worker.as_str()),
    };
    if original.is_empty() || !is_inside(place) {
        return Ok(());
    }
    let mut names = (0..).map(|n| format!("bruma-{n}.js"));
    let mut free = || {
        let is_free = |name: &String| !folder.join(place).join(name).exists();
        names.find(is_free).expect("a free name")
    };
    let (shim, wrapper) = (free(), free());
    let is_module = background["type"] == "module";
    let folder_of_worker = folder.join(place);
    fs::write(folder_of_worker.join(&shim), SHIMS_FOR_WORKER)?;
    fs::write(
        folder_of_worker.join(&wrapper),
        wrap(&shim, original, is_module),
    )?;
    background["service_worker"] = json!(format!("{place}{wrapper}"));
    Ok(())
}

/// What a page of an extension gets before its own code.
pub const SHIMS_FOR_PAGES: &str = concat!(include_str!("compat.js"), include_str!("bridge.js"));

const SHIMS_FOR_WORKER: &str = concat!(
    include_str!("compat.js"),
    include_str!("bridge.js"),
    include_str!("worker.js")
);

/// The end is for `bridge.js`, which has things to say to the listeners of the original.
fn wrap(shim: &str, original: &str, is_module: bool) -> String {
    let [first, then] = [shim, original].map(|name| json!(format!("./{name}")));
    let start = if is_module {
        format!("import {first};\nimport {then};\n")
    } else {
        format!("importScripts({first}, {then});\n")
    };
    start + "globalThis[Symbol.for('bruma.ready')]?.();\n"
}

/// The strings written as JavaScript literals, with their escapes undone.
fn quoted_strings(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, letter)) = chars.next() {
        if letter != '"' {
            continue;
        }
        let mut escaped = false;
        for (end, next) in chars.by_ref() {
            if escaped {
                escaped = false;
                continue;
            }
            match next {
                '\\' => escaped = true,
                '"' => {
                    if let Ok(one) = serde_json::from_str::<String>(&text[start..=end]) {
                        found.push(one);
                    }
                    break;
                }
                _ => (),
            }
        }
    }
    found
}

/// Gives a package that another version of Bruma installed the scripts of this one.
pub fn refresh(folder: &Path) -> Option<()> {
    let manifest = read_json(&folder.join(MANIFEST))?;
    let background = &manifest["background"];
    let wrapper = background["service_worker"].as_str()?;
    if !is_inside(wrapper) {
        return None;
    }
    let wrapper = folder.join(wrapper);
    let old = fs::read_to_string(&wrapper).ok()?;
    let names = quoted_strings(&old);
    let mut names = names.iter();
    let mut name = || names.next()?.strip_prefix("./").map(String::from);
    let (shim, original) = (name()?, name()?);
    let is_ours = |name: &str| name.starts_with("bruma-") && !name.contains('/');
    if !is_ours(&shim) || !is_ours(wrapper.file_name()?.to_str()?) {
        return None;
    }
    let source = wrap(&shim, &original, background["type"] == "module");
    for (file, text) in [
        (wrapper.with_file_name(&shim), SHIMS_FOR_WORKER),
        (wrapper, &source),
    ] {
        if fs::read(&file).ok()? != text.as_bytes() {
            fs::write(file, text).ok()?;
        }
    }
    Some(())
}

enum Meaning {
    Can(&'static str),
    /// Not worth a line: alone it lets the extension do nothing that a person would notice.
    Nothing,
    Missing(&'static str),
}
use Meaning::{Can, Missing, Nothing};

const MEANINGS: &[(&str, Meaning)] = &[
    ("tabs", Can("powers.can.tabs")),
    ("webNavigation", Can("powers.can.navigation")),
    ("webRequest", Can("powers.can.requests")),
    ("cookies", Can("powers.can.cookies")),
    ("activeTab", Can("powers.can.active_tab")),
    ("declarativeNetRequest", Can("powers.can.block")),
    (
        "declarativeNetRequestWithHostAccess",
        Can("powers.can.block"),
    ),
    ("declarativeNetRequestFeedback", Can("powers.can.blocked")),
    ("storage", Can("powers.can.storage")),
    ("clipboardWrite", Can("powers.can.write_clipboard")),
    ("contextMenus", Can("powers.can.menus")),
    ("menus", Can("powers.can.menus")),
    ("scripting", Nothing),
    ("alarms", Nothing),
    ("unlimitedStorage", Nothing),
    ("notifications", Can("powers.can.notices")),
    ("nativeMessaging", Missing("powers.missing.apps")),
    ("clipboardRead", Missing("powers.missing.read_clipboard")),
    ("sidePanel", Missing("powers.missing.side_panel")),
    ("offscreen", Nothing),
    ("userScripts", Missing("powers.missing.user_scripts")),
    ("fontSettings", Missing("powers.missing.fonts")),
    ("idle", Missing("powers.missing.idle")),
    ("privacy", Missing("powers.missing.privacy")),
    ("history", Missing("powers.missing.history")),
    ("bookmarks", Missing("powers.missing.bookmarks")),
    ("downloads", Missing("powers.missing.downloads")),
    ("identity", Missing("powers.missing.identity")),
    ("management", Missing("powers.missing.management")),
    ("proxy", Missing("powers.missing.proxy")),
    ("webRequestBlocking", Missing("powers.missing.decide")),
    ("webRequestAuthProvider", Missing("powers.missing.sign_in")),
];

pub fn explain(permissions: &[String], sites: &[String]) -> String {
    tell("powers.will", permissions, sites)
}

pub fn explain_granted(permissions: &[String], sites: &[String]) -> String {
    tell("powers.has", permissions, sites)
}

fn tell(title: &str, permissions: &[String], sites: &[String]) -> String {
    let mut can = about_sites(sites);
    let (mut missing, mut unknown) = (Vec::new(), 0);
    for permission in permissions {
        let known = MEANINGS.iter().find(|(name, _)| name == permission);
        match known.map(|(_, meaning)| meaning) {
            Some(Can(words)) => {
                let words = t!(*words);
                if !can.contains(&words) {
                    can.push(words);
                }
            }
            Some(Nothing) => {}
            Some(Missing(words)) => missing.push(t!(*words)),
            None if unknown < MOST_UNKNOWN => {
                unknown += 1;
                missing.push(one_line(permission, LONGEST_PERMISSION).into());
            }
            None => {}
        }
    }
    let mut text = if can.is_empty() {
        t!("powers.nothing").into_owned()
    } else {
        t!(title, list = can.join("\n• ")).into_owned()
    };
    if !missing.is_empty() {
        text += "\n\n";
        text += &t!("powers.not_yet", list = missing.join(", "));
    }
    text
}

/// What it can do in the sites of those patterns. The files of the person go apart, because no list of sites may hide them.
fn about_sites(patterns: &[String]) -> Vec<Cow<'static, str>> {
    let is_file = |pattern: &String| pattern.starts_with("file:");
    let files = patterns.iter().any(is_file);
    let files = files.then(|| t!("powers.sites", sites = t!("powers.files")));
    let sites = patterns.iter().filter(|pattern| !is_file(pattern));
    files.into_iter().chain(name_sites(sites)).collect()
}

fn name_sites<'a>(patterns: impl Iterator<Item = &'a String>) -> Option<Cow<'static, str>> {
    let mut names: Vec<String> = Vec::new();
    for pattern in patterns {
        let (_, rest) = pattern.split_once("://").unwrap_or(("*", "*"));
        let host = rest.split('/').next().unwrap_or_default();
        let name = match host.trim_start_matches("*.") {
            "*" | "" => return Some(t!("powers.all_sites")),
            host => with_end(&one_line(host, usize::MAX), LONGEST_SITE),
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let more = names.len().saturating_sub(MOST_SITES);
    names.truncate(MOST_SITES);
    let shown = names.join(", ");
    match more {
        _ if names.is_empty() => None,
        0 => Some(t!("powers.sites", sites = shown)),
        _ => Some(many!("powers.more_sites", more, sites = shown).into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::Made;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let name = format!("bruma-package-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            for (file, text) in files {
                let file = folder.join("in").join(file);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
            Self(folder)
        }

        fn unpack(&self, languages: &[&str]) -> Result<Package> {
            let languages: Vec<_> = languages.iter().map(|l| l.to_string()).collect();
            Package::unpack(&self.0.join("in"), &self.0.join("out"), &languages)
        }

        fn read(&self, file: &str) -> String {
            fs::read_to_string(self.0.join("out").join(file)).unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn list(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| text.to_string()).collect()
    }

    const NAMED: &[(&str, &str)] = &[
        (
            "manifest.json",
            r#"{ "manifest_version": 3, "name": "__MSG_Name__", "version": "1.2", "default_locale": "en" }"#,
        ),
        (
            "_locales/en/messages.json",
            r#"{ "name": { "message": "Control" } }"#,
        ),
        (
            "_locales/es/messages.json",
            "\u{feff}{ \"NAME\": { \"message\": \"El  control\" } }",
        ),
    ];

    #[test]
    fn the_name_changes_with_the_language_and_the_identity_does_not() {
        let folder = Folder::new("names", NAMED);
        let spanish = folder.unpack(&["fr-FR", "es-CL", "en"]).unwrap();
        assert_eq!((&*spanish.name, &*spanish.version), ("El control", "1.2"));
        let folder = Folder::new("names", NAMED);
        let default = folder.unpack(&["fr", "../en"]).unwrap();
        assert_eq!(default.name, "Control");
        assert_eq!(default.id, spanish.id);
        // printf Control | shasum -a 256 | head -c 32 | tr 0-9a-f a-p
        assert_eq!(default.id.as_str(), "dcnhoicaicehjlimlfegbihppakpbboe");
    }

    #[test]
    fn describes_itself_in_the_language_of_the_person() {
        let described = |text: &str, languages: &[&str]| {
            let manifest = format!(r#"{{ "default_locale": "en", "description": "{text}" }}"#);
            let folder = Folder::new(
                "description",
                &[
                    ("manifest.json", &manifest),
                    (
                        "_locales/en/messages.json",
                        r#"{ "what": { "message": "Blocks  ads" } }"#,
                    ),
                    (
                        "_locales/es/messages.json",
                        r#"{ "what": { "message": "Bloquea anuncios" } }"#,
                    ),
                ],
            );
            description(&folder.0.join("in"), &list(languages))
        };
        assert_eq!(
            described("__MSG_what__", &["es-CL"]).as_deref(),
            Some("Bloquea anuncios")
        );
        assert_eq!(
            described("__MSG_what__", &["fr"]).as_deref(),
            Some("Blocks ads")
        );
        assert_eq!(described("Plain", &["es"]).as_deref(), Some("Plain"));
        assert_eq!(described("__MSG_other__", &["es"]), None);
        assert_eq!(described(" ", &["es"]), None);
    }

    #[test]
    fn the_key_of_the_manifest_is_the_identity() {
        let manifest =
            r#"{ "manifest_version": 2, "name": "a", "version": "1", "key": "aG9sYQ==" }"#;
        let package = Folder::new("key", &[("manifest.json", manifest)]).unpack(&[]);
        // printf hola | shasum -a 256 | head -c 32 | tr 0-9a-f a-p
        assert_eq!(
            package.unwrap().id.as_str(),
            "lccbnjnllaidkhpddecinhmckdmdbjik"
        );
    }

    #[test]
    fn an_identity_is_32_letters_from_a_to_p() {
        assert!(Id::parse("abcdefghijklmnopabcdefghijklmnop").is_some());
        for text in [
            "",
            "abc",
            "abcdefghijklmnopabcdefghijklmnoq",
            "../../../../../../../../../../ab",
        ] {
            assert_eq!(Id::parse(text), None, "{text}");
        }
    }

    #[test]
    fn sites_come_from_everywhere_that_gives_access() {
        let manifest = r#"{ "manifest_version": 2, "name": "a", "version": "1",
            "permissions": ["tabs", "http://b.com/*"], "host_permissions": ["*://a.com/*"],
            "content_scripts": [{ "matches": ["*://a.com/*", "<all_urls>"] }] }"#;
        let package = Folder::new("sites", &[("manifest.json", manifest)]).unpack(&[]);
        let package = package.unwrap();
        assert_eq!(package.permissions, ["tabs"]);
        assert_eq!(
            package.sites,
            ["*://a.com/*", "<all_urls>", "http://b.com/*"]
        );
    }

    #[test]
    fn the_web_opens_only_what_is_offered() {
        for offers in [
            r#"["/page.html", "ui/*.html", "*a*b*"]"#,
            r#"[{ "resources": ["page.html"], "matches": ["*://a.com/*"] }, { "resources": ["/ui/*.html", "*a*b*"], "matches": ["*://b.com/*", "*://a.com/*"] }]"#,
        ] {
            let manifest = format!(
                r#"{{ "manifest_version": 3, "name": "a", "version": "1", "web_accessible_resources": {offers} }}"#
            );
            let package = Folder::new("offers", &[("manifest.json", &manifest)]).unpack(&[]);
            let package = package.unwrap();
            let offers = |path: &str| package.offers(path, |site| site == "*://a.com/*");
            for path in [
                "/page.html",
                "/ui/x.html",
                "/ui/deep/.html",
                "/1a2b3",
                "/ab",
            ] {
                assert!(offers(path), "{path}");
            }
            for path in [
                "/",
                "/page.html.js",
                "/other/page.html",
                "/ui/x.js",
                "/ui.html",
                "/ui/../secret.html",
                "/b1a",
            ] {
                assert!(!offers(path), "{path}");
            }
        }
        let some = r#"{ "manifest_version": 3, "name": "a", "version": "1",
            "web_accessible_resources": [{ "resources": ["page.html"], "matches": ["*://a.com/*"] }] }"#;
        let package = Folder::new("some", &[("manifest.json", some)]).unpack(&[]);
        assert!(
            !package
                .unwrap()
                .offers("/page.html", |site| site == "*://b.com/*")
        );
        let silent = r#"{ "manifest_version": 3, "name": "a", "version": "1" }"#;
        let package = Folder::new("silent", &[("manifest.json", silent)]).unpack(&[]);
        assert!(!package.unwrap().offers("/manifest.json", |_| true));
    }

    #[test]
    fn takes_an_icon_that_is_large_enough() {
        for (icons, file) in [
            (
                json!({ "16": "a", "48": "b", "128": "/c.png", "512": "d" }),
                Some("c.png"),
            ),
            (json!({ "16": "a", "48": "b", "x": "c" }), Some("b")),
            (json!({ "64": "../a" }), None),
            (json!(null), None),
        ] {
            assert_eq!(icon(&icons).as_deref(), file, "{icons}");
        }
    }

    #[test]
    fn something_runs_before_the_worker() {
        for (worker, kind, wrapper, source) in [
            (
                "/js/back.js",
                "classic",
                "js/bruma-1.js",
                "importScripts(\"./bruma-0.js\", \"./back.js\");\nglobalThis[Symbol.for('bruma.ready')]?.();\n",
            ),
            (
                "bruma-0.js",
                "module",
                "bruma-2.js",
                "import \"./bruma-1.js\";\nimport \"./bruma-0.js\";\nglobalThis[Symbol.for('bruma.ready')]?.();\n",
            ),
        ] {
            let manifest = json!({ "manifest_version": 3, "name": "a", "version": "1",
                "background": { "service_worker": worker, "type": kind } });
            let files = [
                ("manifest.json", &*manifest.to_string()),
                (worker.trim_start_matches('/'), "1"),
            ];
            let folder = Folder::new("worker", &files);
            folder.unpack(&[]).unwrap();
            let adapted: Value = serde_json::from_str(&folder.read("manifest.json")).unwrap();
            assert_eq!(adapted["background"]["service_worker"], wrapper);
            assert_eq!(folder.read(wrapper), source);

            // One that an old version of Bruma left.
            let out = folder.0.join("out");
            let (imports, _) = source.split_once("globalThis").unwrap();
            let shim = if kind == "module" {
                "bruma-1.js"
            } else {
                "js/bruma-0.js"
            };
            fs::write(out.join(wrapper), imports).unwrap();
            fs::write(out.join(shim), "old").unwrap();
            refresh(&out).unwrap();
            assert_eq!(folder.read(wrapper), source);
            assert_eq!(folder.read(shim), SHIMS_FOR_WORKER);
        }
        for (worker, kind) in [("a\"b.js", "classic"), ("a\\b.js", "module")] {
            let manifest = json!({ "manifest_version": 3, "name": "a", "version": "1",
                "background": { "service_worker": worker, "type": kind } });
            let files = [("manifest.json", &*manifest.to_string()), (worker, "1")];
            let folder = Folder::new("worker-signs", &files);
            folder.unpack(&[]).unwrap();
            let adapted: Value = serde_json::from_str(&folder.read("manifest.json")).unwrap();
            let wrapper = adapted["background"]["service_worker"].as_str().unwrap();
            let source = folder.read(wrapper);
            refresh(&folder.0.join("out")).unwrap();
            assert_eq!(folder.read(wrapper), source);
        }
        let own = [
            (
                "manifest.json",
                r#"{ "background": { "service_worker": "w.js" } }"#,
            ),
            ("w.js", "importScripts(\"./bruma-0.js\", \"./back.js\");"),
            ("bruma-0.js", "its own"),
        ];
        let folder = Folder::new("own", &own);
        assert_eq!(refresh(&folder.0.join("in")), None, "it is not one of ours");
    }

    #[test]
    fn rules_can_redirect_and_stay_on_their_sites() {
        let manifest = r#"{ "manifest_version": 3, "name": "a", "version": "1",
            "permissions": ["declarativeNetRequest"],
            "declarative_net_request": { "rule_resources": [{ "path": "/r.json" }, { "path": "../r.json" }, { "path": "none.json" }] } }"#;
        let rule = |id, condition: Value| json!({ "id": id, "condition": condition });
        let simple = rule(1, json!({ "urlFilter": "a", "requestDomains": ["a.com"] }));
        let pages = ["main_frame"];
        let rules = json!([
            simple,
            rule(
                2,
                json!({ "regexFilter": "a", "requestDomains": ["a.com"], "resourceTypes": pages })
            ),
            rule(
                3,
                json!({ "regexFilter": "a", "requestDomains": ["a.com"], "initiatorDomains": ["b.com"], "resourceTypes": pages })
            ),
            rule(
                4,
                json!({ "regexFilter": "a", "requestDomains": ["a.com"], "resourceTypes": ["script"] })
            ),
            "not a rule",
        ]);
        let files = [("manifest.json", manifest), ("r.json", &rules.to_string())];
        let folder = Folder::new("rules", &files);
        let package = folder.unpack(&[]).unwrap();
        let both = [
            "declarativeNetRequest",
            "declarativeNetRequestWithHostAccess",
        ];
        assert_eq!(package.permissions, both);
        let adapted: Value = serde_json::from_str(&folder.read("manifest.json")).unwrap();
        assert_eq!(adapted["permissions"], json!(both));
        let adapted: Value = serde_json::from_str(&folder.read("r.json")).unwrap();
        let moved =
            json!({ "regexFilter": "a", "initiatorDomains": ["a.com"], "resourceTypes": pages });
        assert_eq!(adapted, json!([simple, rule(2, moved), "not a rule"]));
    }

    #[test]
    fn refuses_what_is_not_an_extension() {
        for (manifest, why) in [
            ("", "refused.bad_manifest"),
            ("[]", "refused.strange_version"),
            (
                r#"{ "manifest_version": 3, "name": " ", "version": "1" }"#,
                "refused.no_name",
            ),
            (
                r#"{ "manifest_version": 3, "name": "a" }"#,
                "refused.no_name",
            ),
            (
                r#"{ "manifest_version": 1, "name": "a", "version": "1" }"#,
                "refused.strange_version",
            ),
            (
                r#"{ "name": "a", "version": "1" }"#,
                "refused.strange_version",
            ),
        ] {
            let folder = Folder::new("bad", &[("manifest.json", manifest)]);
            assert_eq!(folder.unpack(&[]), Err(why), "{manifest}");
        }
        let folder = Folder::new("bad", &[("readme.txt", "")]);
        assert_eq!(folder.unpack(&[]), Err("refused.no_manifest"));
        let folder = Folder::new(
            "bad",
            &[(
                "manifest.json",
                r#"{ "manifest_version": 3, "name": "a", "version": "1" }"#,
            )],
        );
        std::os::unix::fs::symlink("/etc", folder.0.join("in/link")).unwrap();
        assert_eq!(folder.unpack(&[]), Err(NOT_PLAIN));
    }

    #[test]
    fn says_what_an_extension_can_do() {
        let text = explain(
            &list(&[
                "tabs",
                "menus",
                "contextMenus",
                "alarms",
                "notifications",
                "history",
                "dance",
            ]),
            &list(&["*://*.a.com/*", "https://a.com/x", "http://b.com/*"]),
        );
        assert_eq!(
            text,
            "Podrá:\n• Leer y cambiar lo que ves en a.com, b.com\n• Ver el título y la dirección de tus pestañas\n• Agregar opciones al menú contextual\n• Mostrarte notificaciones\n\nTambién pide algo que Bruma todavía no ofrece: historial, dance."
        );
        assert_eq!(
            explain(&[], &[]),
            "No pide acceso a tus páginas ni a tus datos."
        );
        assert_eq!(
            explain_granted(&list(&["tabs"]), &[]),
            "Puede:\n• Ver el título y la dirección de tus pestañas"
        );
    }

    #[test]
    fn names_few_sites() {
        for all in ["<all_urls>", "*://*/*", "https://*/*"] {
            assert_eq!(
                about_sites(&list(&["*://a.com/*", all])),
                ["Leer y cambiar lo que ves en todos los sitios"]
            );
        }
        let many: Vec<_> = (0..8).map(|n| format!("*://{n}.com/*")).collect();
        assert_eq!(
            about_sites(&many),
            [
                "Leer y cambiar lo que ves en 0.com, 1.com, 2.com, 3.com, 4.com, 5.com y 2 sitios más"
            ]
        );
        assert!(about_sites(&[]).is_empty());
    }

    #[test]
    fn no_list_hides_the_files_of_the_person() {
        let files = "Leer y cambiar lo que ves en los archivos de este equipo";
        let mut many: Vec<_> = (0..8).map(|n| format!("*://{n}.com/*")).collect();
        many.push("file:///*".into());
        assert_eq!(about_sites(&many)[0], files);
        let all = about_sites(&list(&["*://*/*", "file:///*"]));
        assert_eq!(
            all,
            [files, "Leer y cambiar lo que ves en todos los sitios"]
        );
    }

    #[test]
    fn a_package_cannot_push_away_what_bruma_says() {
        let long = |end: &str| format!("*://{}.{end}/*", "a".repeat(240));
        let sites: Vec<_> = (0..9).map(|n| long(&format!("{n}.com"))).collect();
        let permissions: Vec<_> = (0..99)
            .map(|n| format!("{n}\n{}", "b".repeat(999)))
            .collect();
        let text = explain(&permissions, &sites);
        assert!(
            text.contains("a.0.com, …a") && text.contains("y 3 sitios más"),
            "{text}"
        );
        assert!(
            text.chars().count() < 1000 && text.lines().count() < 10,
            "{text}"
        );
        assert_eq!(with_end("ñandú.com", 9), "ñandú.com");
        assert_eq!(with_end("ñandú.com", 8), "…ndú.com");
    }

    #[test]
    fn a_crx_needs_the_signature_of_its_identity() {
        let manifest =
            r#"{ "manifest_version": 3, "name": "a", "version": "1", "key": "aG9sYQ==" }"#;
        let folder = Folder::new("crx", &[("manifest.json", manifest)]);
        let status = Command::new("/usr/bin/zip")
            .args(["-qrj", "../a.zip", "."])
            .current_dir(folder.0.join("in"))
            .status();
        assert!(status.unwrap().success());
        let zip = fs::read(folder.0.join("a.zip")).unwrap();
        let mut made = Made::new();
        made.zip = zip;
        let mut crx = made.good().bytes();
        let (file, out) = (folder.0.join("a.crx"), folder.0.join("out"));
        fs::write(&file, &crx).unwrap();
        let package = Package::unpack(&file, &out, &[]).unwrap();
        assert!(package.is_signed);
        let signer = Id::from_bytes(made.developer.id());
        assert_eq!(package.id, signer, "not the one of the manifest");
        assert!(
            !Package::unpack(&folder.0.join("a.zip"), &folder.0.join("zip"), &[])
                .unwrap()
                .is_signed
        );

        let last = crx.len() - 1;
        crx[last] ^= 1;
        fs::write(&file, &crx).unwrap();
        let refused = Package::unpack(&file, &folder.0.join("bad"), &[]);
        assert_eq!(refused, Err("refused.bad_signature"));
        crx[4] = 2;
        fs::write(&file, &crx).unwrap();
        let old = Package::unpack(&file, &folder.0.join("old"), &[]);
        assert_eq!(old, Err("refused.old_crx"));
    }

    #[test]
    fn what_unpacks_has_a_limit() {
        let folder = Folder::new("large", &[("a", "12345"), ("b/c", "123")]);
        let inside = folder.0.join("in");
        assert!(fits_in(&inside, &mut (8, 3)));
        assert!(!fits_in(&inside, &mut (7, 3)));
        assert!(!fits_in(&inside, &mut (8, 2)));
    }
}
