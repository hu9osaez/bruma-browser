//! What an extension is before WebKit sees it: Bruma's own copy of the package, who it is and what it asks for.

use std::ffi::{OsStr, c_uchar, c_uint, c_void};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use objc2::AnyThread;
use objc2_foundation::{NSData, NSDataBase64DecodingOptions, NSString};
use serde_json::{Value, json};

/// The text is for the person who installs.
pub type Result<T> = std::result::Result<T, &'static str>;

const MANIFEST: &str = "manifest.json";
const NOT_A_PACKAGE: &str = "El archivo no es una extensión de Chrome o está dañado.";
const NO_ROOM: &str = "No se pudo guardar la extensión en el disco.";
/// A name longer than this would fill the window.
const LONGEST_NAME: usize = 75;
/// Chrome does not take a longer one.
const LONGEST_DESCRIPTION: usize = 132;
const MOST_SITES: usize = 6;

/// As Chrome writes it: 32 letters from `a` to `p`, one for each hexadecimal digit.
#[derive(Clone, Debug, PartialEq)]
pub struct Id(String);

impl Id {
    pub fn parse(text: &str) -> Option<Self> {
        let valid = text.len() == 32 && text.bytes().all(|b| (b'a'..=b'p').contains(&b));
        valid.then(|| Self(text.into()))
    }

    fn from_bytes(bytes: [u8; 16]) -> Self {
        let digits = bytes.iter().flat_map(|byte| [byte >> 4, byte & 15]);
        Self(digits.map(|digit| char::from(b'a' + digit)).collect())
    }

    fn from_hash_of(data: &[u8]) -> Self {
        let mut hash = [0; 32];
        // SAFETY: the function reads `data` and writes 32 bytes.
        unsafe {
            CC_SHA256(
                data.as_ptr().cast(),
                data.len() as c_uint,
                hash.as_mut_ptr(),
            )
        };
        Self::from_bytes(hash[..16].try_into().expect("half a hash"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

unsafe extern "C" {
    fn CC_SHA256(data: *const c_void, length: c_uint, hash: *mut c_uchar) -> *mut c_uchar;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub id: Id,
    pub name: String,
    pub version: String,
    /// What it cannot work without.
    pub permissions: Vec<String>,
    /// Match patterns of the sites it reads and changes.
    pub sites: Vec<String>,
    /// Path of a file in the package.
    pub icon: Option<String>,
    /// Files that a page of the web can open, where `*` stands for any text.
    pub offered: Vec<String>,
}

impl Package {
    /// Whether a page of the web can open the file `path`. The package can also say which sites, and that is not read:
    /// a file that it offers to one site is offered to all.
    pub fn offers(&self, path: &str) -> bool {
        let path = path.trim_start_matches('/');
        // `offered/../secret.html` fits `offered/*`.
        is_inside(path) && self.offered.iter().any(|pattern| fits(path, pattern))
    }

    /// Leaves in the new folder `into` a copy of `source` (a folder, a .zip or a .crx) that WebKit can run.
    /// `languages` are the ones of the person, best first. A failure can leave something in `into`.
    pub fn unpack(source: &Path, into: &Path, languages: &[String]) -> Result<Self> {
        let kind = fs::metadata(source).map_err(|_| "El archivo ya no está o no se puede leer.")?;
        fs::create_dir_all(into).map_err(|_| NO_ROOM)?;
        let mut signed_id = None;
        if kind.is_dir() {
            // Whatever else was chosen, like a home folder, is not worth copying.
            if !source.join(MANIFEST).is_file() {
                return Err("La carpeta no tiene un manifest.json.");
            }
            copy_folder(source, into)?;
        } else {
            signed_id = extract(source, into)?;
            check_folder(into)?;
        }
        let mut manifest = read_json(&into.join(MANIFEST))
            .ok_or("El archivo no tiene un manifest.json que se pueda leer.")?;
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
            return Err("La extensión usa una versión de manifiesto que Bruma no conoce.");
        }
        let (Some(name), Some(version)) = (text("name"), text("version")) else {
            return Err("La extensión no dice su nombre o su versión.");
        };
        let default_locale = text("default_locale").unwrap_or_default();
        let default_name = translate(name, folder, default_locale).unwrap_or(name.into());
        let shown_name = translate_for(languages, name, folder);
        let shown_name = shown_name.unwrap_or_else(|| default_name.clone());

        let from_key = || Some(Id::from_hash_of(&decode_base64(text("key")?)?));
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
        let lists = offers.as_array().into_iter().flatten();
        let files = lists.flat_map(|list| strings(&list["resources"]));
        let offered = strings(offers).chain(files);
        Ok(Self {
            id,
            name: one_line(&shown_name, LONGEST_NAME),
            version: one_line(version, LONGEST_NAME),
            permissions,
            sites,
            icon: icon(&manifest["icons"]),
            offered: offered
                .map(|file| file.trim_start_matches('/').into())
                .collect(),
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

fn one_line(text: &str, longest: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.chars().take(longest).collect()
}

/// Files that Windows editors made start with a byte order mark.
fn read_json(file: &Path) -> Option<Value> {
    let text = fs::read(file).ok()?;
    serde_json::from_slice(text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&text)).ok()
}

fn is_locale(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `None` when `text` is not a `__MSG_name__` or that locale does not have it.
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

/// Returns the identity that a .crx carries.
fn extract(file: &Path, into: &Path) -> Result<Option<Id>> {
    let mut package = File::open(file).map_err(|_| "No se pudo leer el archivo.")?;
    let mut start = [0; 12];
    let is_crx = package.read_exact(&mut start).is_ok() && start.starts_with(b"Cr24");
    if !is_crx {
        return extract_zip(file, into).map(|()| None);
    }
    let number = |at: usize| u32::from_le_bytes(start[at..at + 4].try_into().expect("four bytes"));
    let (version, length) = (number(4), u64::from(number(8)));
    if version != 3 {
        return Err("El archivo .crx usa un formato antiguo que Bruma no conoce.");
    }
    let mut header = Vec::new();
    let read = package.by_ref().take(length).read_to_end(&mut header);
    let id = read.ok().and_then(|_| signed_id(&header));
    let id = id.ok_or(NOT_A_PACKAGE)?;

    // It has to be a file: read from a pipe, a .zip does not say which of its entries are links.
    let zip = into.with_extension("zip");
    let extracted = package
        .seek(SeekFrom::Start(12 + length))
        .and_then(|_| io::copy(&mut package, &mut File::create(&zip)?))
        .map_err(|_| NO_ROOM)
        .and_then(|_| extract_zip(&zip, into));
    let _ = fs::remove_file(&zip);
    extracted.map(|()| Some(id))
}

/// `tar` refuses on its own absolute paths, `..`, and going through links.
fn extract_zip(zip: &Path, into: &Path) -> Result<()> {
    let status = Command::new("/usr/bin/tar")
        .args([OsStr::new("-xf"), zip.as_os_str()])
        .args([OsStr::new("-C"), into.as_os_str()])
        // Without a language it fails with any name that is not plain ASCII.
        .env("LC_ALL", "en_US.UTF-8")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match status {
        Ok(status) if status.success() => Ok(()),
        _ => Err(NOT_A_PACKAGE),
    }
}

/// Field 1 of `signed_header_data`, which is field 10000 of the header.
fn signed_id(header: &[u8]) -> Option<Id> {
    let id = protobuf_field(protobuf_field(header, 10_000)?, 1)?;
    Some(Id::from_bytes(id.try_into().ok()?))
}

/// The first field with that number, which has to hold bytes. Everything in this header does.
fn protobuf_field(mut message: &[u8], wanted: u64) -> Option<&[u8]> {
    fn number(message: &mut &[u8]) -> Option<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let (byte, rest) = message.split_first()?;
            *message = rest;
            value |= u64::from(byte & 127) << shift;
            if byte & 128 == 0 {
                return Some(value);
            }
        }
        None
    }
    loop {
        let tag = number(&mut message)?;
        let length = number(&mut message)?.try_into().ok()?;
        if tag & 7 != 2 {
            return None;
        }
        let (field, rest) = message.split_at_checked(length)?;
        if tag >> 3 == wanted {
            return Some(field);
        }
        message = rest;
    }
}

const NOT_PLAIN: &str = "La extensión contiene enlaces u otros archivos que no son normales.";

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
    let unreadable = |_| "Hay una parte de la extensión que no se puede leer.";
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
    fs::write(folder_of_worker.join(&shim), SHIMS)?;
    fs::write(
        folder_of_worker.join(&wrapper),
        wrap(&shim, original, is_module),
    )?;
    background["service_worker"] = json!(format!("{place}{wrapper}"));
    Ok(())
}

/// What a page of an extension gets before its own code.
pub const SHIMS_FOR_PAGES: &str = concat!(include_str!("compat.js"), include_str!("bridge.js"));

/// The same for its worker, which also needs what replaces its first file.
const SHIMS: &str = concat!(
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
    let mut names = old.split('"').skip(1).step_by(2);
    let mut name = || names.next()?.strip_prefix("./");
    let (shim, original) = (name()?, name()?);
    let is_ours = |name: &str| name.starts_with("bruma-") && !name.contains('/');
    if !is_ours(shim) || !is_ours(wrapper.file_name()?.to_str()?) {
        return None;
    }
    let source = wrap(shim, original, background["type"] == "module");
    for (file, text) in [(wrapper.with_file_name(shim), SHIMS), (wrapper, &source)] {
        if fs::read(&file).ok()? != text.as_bytes() {
            fs::write(file, text).ok()?;
        }
    }
    Some(())
}

/// What a permission means for a person.
enum Meaning {
    Can(&'static str),
    /// Not worth a line: alone it lets the extension do nothing that a person would notice.
    Nothing,
    /// Bruma or WebKit do not have it.
    Missing(&'static str),
}
use Meaning::{Can, Missing, Nothing};

const MEANINGS: &[(&str, Meaning)] = &[
    ("tabs", Can("Ver el título y la dirección de tus pestañas")),
    ("webNavigation", Can("Ver por qué páginas navegas")),
    ("webRequest", Can("Ver lo que piden las páginas a la red")),
    ("cookies", Can("Leer y cambiar las cookies de esos sitios")),
    (
        "activeTab",
        Can("Leer y cambiar la página que ves cuando uses su botón"),
    ),
    (
        "declarativeNetRequest",
        Can("Bloquear o desviar lo que piden las páginas"),
    ),
    (
        "declarativeNetRequestWithHostAccess",
        Can("Bloquear o desviar lo que piden las páginas"),
    ),
    (
        "declarativeNetRequestFeedback",
        Can("Ver qué bloqueó en cada página"),
    ),
    ("storage", Can("Guardar datos en este equipo")),
    ("clipboardWrite", Can("Escribir en el portapapeles")),
    ("contextMenus", Can("Agregar opciones al menú contextual")),
    ("menus", Can("Agregar opciones al menú contextual")),
    ("scripting", Nothing),
    ("alarms", Nothing),
    ("unlimitedStorage", Nothing),
    ("notifications", Can("Mostrarte notificaciones")),
    ("nativeMessaging", Missing("hablar con otras apps")),
    ("clipboardRead", Missing("leer el portapapeles")),
    ("sidePanel", Missing("panel lateral")),
    ("offscreen", Nothing),
    ("userScripts", Missing("scripts del usuario")),
    ("fontSettings", Missing("lista de tipos de letra")),
    ("idle", Missing("saber si estás usando el equipo")),
    ("privacy", Missing("ajustes de privacidad")),
    ("history", Missing("historial")),
    ("bookmarks", Missing("marcadores")),
    ("downloads", Missing("descargas")),
    ("identity", Missing("cuentas del navegador")),
    ("management", Missing("ver otras extensiones")),
    ("proxy", Missing("ajustes de proxy")),
    (
        "webRequestBlocking",
        Missing("decidir sobre cada petición de una página"),
    ),
    (
        "webRequestAuthProvider",
        Missing("responder a sitios que piden contraseña"),
    ),
];

/// What these permissions and sites will let an extension do, in plain Spanish.
pub fn explain(permissions: &[String], sites: &[String]) -> String {
    tell("Podrá", permissions, sites)
}

/// The same for one that has them.
pub fn explain_granted(permissions: &[String], sites: &[String]) -> String {
    tell("Puede", permissions, sites)
}

fn tell(verb: &str, permissions: &[String], sites: &[String]) -> String {
    let sites = name_sites(sites).map(|sites| format!("Leer y cambiar lo que ves en {sites}"));
    let (mut can, mut missing) = (Vec::from_iter(sites), Vec::new());
    for permission in permissions {
        let known = MEANINGS.iter().find(|(name, _)| name == permission);
        match known.map(|(_, meaning)| meaning) {
            Some(Can(words)) if !can.iter().any(|said| said == words) => {
                can.push(words.to_string())
            }
            Some(Can(_) | Nothing) => {}
            Some(Missing(words)) => missing.push(*words),
            None => missing.push(permission),
        }
    }
    let mut text = if can.is_empty() {
        "No pide acceso a tus páginas ni a tus datos.".into()
    } else {
        format!("{verb}:\n• {}", can.join("\n• "))
    };
    if !missing.is_empty() {
        text += "\n\nTambién pide algo que Bruma todavía no ofrece: ";
        text += &missing.join(", ");
        text += ".";
    }
    text
}

fn name_sites(patterns: &[String]) -> Option<String> {
    let mut names = Vec::new();
    for pattern in patterns {
        let (scheme, rest) = pattern.split_once("://").unwrap_or(("*", "*"));
        let host = rest.split('/').next().unwrap_or_default();
        let name = match (scheme, host.trim_start_matches("*.")) {
            ("file", _) => "los archivos de este equipo",
            (_, "*" | "") => return Some("todos los sitios".into()),
            (_, host) => host,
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
        0 => Some(shown),
        1 => Some(format!("{shown} y 1 sitio más")),
        _ => Some(format!("{shown} y {more} sitios más")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn the_header_of_a_crx_has_an_identity() {
        let id: Vec<u8> = (0..16).map(|n| n * 17).collect();
        let field = |tag: &[u8], data: &[u8]| [tag, &[data.len() as u8], data].concat();
        let signed = field(&[0x82, 0xf1, 0x04], &field(&[0x0a], &id));
        let header = [field(&[0x12], b"a signature"), signed].concat();
        let found = signed_id(&header).unwrap();
        assert_eq!(found.as_str(), "aabbccddeeffgghhiijjkkllmmnnoopp");
        assert_eq!(signed_id(&header[..header.len() - 1]), None);
        assert_eq!(signed_id(b""), None);
        assert_eq!(signed_id(&[0xff; 20]), None);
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
            r#"[{ "resources": ["page.html"], "matches": ["*://a.com/*"] }, { "resources": ["/ui/*.html", "*a*b*"] }]"#,
        ] {
            let manifest = format!(
                r#"{{ "manifest_version": 3, "name": "a", "version": "1", "web_accessible_resources": {offers} }}"#
            );
            let package = Folder::new("offers", &[("manifest.json", &manifest)]).unpack(&[]);
            let package = package.unwrap();
            for path in [
                "/page.html",
                "/ui/x.html",
                "/ui/deep/.html",
                "/1a2b3",
                "/ab",
            ] {
                assert!(package.offers(path), "{path}");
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
                assert!(!package.offers(path), "{path}");
            }
        }
        let silent = r#"{ "manifest_version": 3, "name": "a", "version": "1" }"#;
        let package = Folder::new("silent", &[("manifest.json", silent)]).unpack(&[]);
        assert!(!package.unwrap().offers("/manifest.json"));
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
            assert_eq!(folder.read(shim), SHIMS);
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
        for manifest in [
            "",
            "[]",
            r#"{ "manifest_version": 3, "name": " ", "version": "1" }"#,
            r#"{ "manifest_version": 3, "name": "a" }"#,
            r#"{ "manifest_version": 1, "name": "a", "version": "1" }"#,
            r#"{ "name": "a", "version": "1" }"#,
        ] {
            let folder = Folder::new("bad", &[("manifest.json", manifest)]);
            assert!(folder.unpack(&[]).is_err(), "{manifest}");
        }
        assert!(
            Folder::new("bad", &[("readme.txt", "")])
                .unpack(&[])
                .is_err()
        );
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
                name_sites(&list(&["*://a.com/*", all])).unwrap(),
                "todos los sitios"
            );
        }
        let many: Vec<_> = (0..8).map(|n| format!("*://{n}.com/*")).collect();
        let named = name_sites(&many).unwrap();
        assert_eq!(
            named,
            "0.com, 1.com, 2.com, 3.com, 4.com, 5.com y 2 sitios más"
        );
        assert_eq!(name_sites(&[]), None);
    }
}
