//! Takes out the ads that a site mixes with its content, where no rule by address can stop them.
//!
//! The filter lists choose among what `scriptlets.js` does, and say where. All of it takes something away from what the
//! site sends, or puts a plain value in its place, so that no list can bring code or text of its own.

use std::cell::RefCell;

use adblock::filters::cosmetic::{CosmeticFilter, CosmeticFilterMask, CosmeticFilterOperator};
use adblock::resources::PermissionMask;
use bruma_core::sites::covers;
use objc2::rc::Retained;
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_foundation::*;
use objc2_web_kit::{
    WKContentWorld, WKUserContentController, WKUserScript, WKUserScriptInjectionTime,
};
use serde_json::{Value, json};

use crate::cost;

/// The only sites with scriptlets. A page of any other never sees them, and a list cannot add one.
const SITES: [&str; 3] = ["youtube.com", "youtube-nocookie.com", "youtubekids.com"];
/// How many names a list can chain. Each one doubles the work when an object of the page holds itself.
const LONGEST: usize = 8;
/// How long a line of a list can be, and how many of them Bruma follows. The ones of today are 24, of up to 338 letters.
const LONGEST_LINE: usize = 2000;
const LINES: usize = 200;
/// The ones that work without any list.
const SHIPPED: &str = include_str!("scriptlets.txt");

/// The script of the pages, and the one before it while some page still has it.
pub struct Scriptlets {
    script: RefCell<Option<Retained<WKUserScript>>>,
    old: RefCell<Option<Retained<WKUserScript>>>,
}

impl Scriptlets {
    /// `lines` is what `choose` found in the lists.
    pub fn new(lines: &[String], mtm: MainThreadMarker) -> Self {
        Self {
            script: RefCell::new(script(&rules(lines), mtm)),
            old: RefCell::default(),
        }
    }

    pub fn renew(&self, lines: &[String], mtm: MainThreadMarker) {
        self.old
            .replace(self.script.replace(script(&rules(lines), mtm)));
    }

    /// Decides whether the next documents under `controller` get the script.
    pub fn apply(&self, controller: &WKUserContentController, on: bool) {
        let (script, old) = (self.script.borrow(), self.old.borrow());
        for script in script.iter().chain(old.iter()) {
            // The public method would also take away the scripts of the extensions.
            // SAFETY: the method takes a script and returns nothing, and `script` made sure that it is there.
            let _: () = unsafe { msg_send![controller, _removeUserScript: &**script] };
        }
        if let Some(script) = script.as_ref().filter(|_| on) {
            unsafe { controller.addUserScript(script) };
        }
    }
}

/// `None` where WebKit cannot choose the frames of a script or take one away: then the ads stay, and nothing else changes.
fn script(rules: &[Value], mtm: MainThreadMarker) -> Option<Retained<WKUserScript>> {
    let make = sel!(_initWithSource:injectionTime:forMainFrameOnly:includeMatchPatternStrings:excludeMatchPatternStrings:associatedURL:contentWorld:);
    let take_away = sel!(_removeUserScript:);
    if WKUserScript::class().instance_method(make).is_none()
        || WKUserContentController::class()
            .instance_method(take_away)
            .is_none()
    {
        return None;
    }
    let source = format!("{}({});", include_str!("scriptlets.js"), json!(rules));
    let sites: Retained<NSArray<NSString>> = SITES
        .iter()
        .map(|site| NSString::from_str(&format!("*://*.{site}/*")))
        .collect();
    // SAFETY: the method takes these types, and a script does not need an address.
    unsafe {
        msg_send![
            WKUserScript::alloc(mtm),
            _initWithSource: &*NSString::from_str(&source),
            injectionTime: WKUserScriptInjectionTime::AtDocumentStart,
            forMainFrameOnly: false,
            includeMatchPatternStrings: &*sites,
            excludeMatchPatternStrings: &*NSArray::<NSString>::new(),
            associatedURL: None::<&NSURL>,
            contentWorld: &*WKContentWorld::pageWorld(mtm),
        ]
    }
}

/// The lines of the lists that Bruma can follow.
pub fn choose(texts: &[String]) -> Vec<String> {
    let lines = texts.iter().flat_map(|text| lines_for_webkit(text));
    lines
        // The ones that ask a site for something are not for a list.
        .filter(|line| !line.contains("bruma-"))
        .filter(|line| line.contains("+js(") && SITES.iter().any(|site| line.contains(site)))
        .filter(|line| line.len() <= LONGEST_LINE && Filter::parse(line).is_some())
        .take(LINES)
        .map(String::from)
        .collect()
}

/// A list has parts for each browser, and adblock-rust would take them all.
fn lines_for_webkit(text: &str) -> Vec<&str> {
    let is_true = |condition: &str| match condition.trim().strip_prefix('!') {
        Some(name) => !matches!(name, "env_safari" | "cap_user_stylesheet"),
        None => matches!(condition.trim(), "env_safari" | "cap_user_stylesheet"),
    };
    let mut open: Vec<bool> = Vec::new();
    let mut lines = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(condition) = line.strip_prefix("!#if ") {
            open.push(is_true(condition));
        } else if line.starts_with("!#else") {
            if let Some(last) = open.last_mut() {
                *last = !*last;
            }
        } else if line.starts_with("!#endif") {
            open.pop();
        } else if !line.starts_with('!') && open.iter().all(|&open| open) {
            lines.push(line);
        }
    }
    lines
}

/// What `scriptlets.js` takes: the rules of Bruma and the ones in `lines`, without what an exception undoes.
fn rules(lines: &[String]) -> Vec<Value> {
    let lines = lines_for_webkit(SHIPPED)
        .into_iter()
        .chain(lines.iter().map(String::as_str));
    let (undone, filters): (Vec<_>, Vec<_>) = lines
        .filter_map(Filter::parse)
        .partition(|filter| filter.is_exception);
    let mut rules: Vec<Value> = Vec::new();
    // The ones of Bruma come first, so a list only spends what they leave.
    let mut left = cost::MOST;
    for Filter {
        on,
        mut off,
        action,
        ..
    } in filters
    {
        for undone in &undone {
            if undone.action.is_none() || undone.action == action {
                off.extend(undone.on.iter().cloned());
            }
        }
        let price = action.as_ref().and_then(cost::of);
        let (Some(price), Some(Value::Object(mut rule))) = (price, action) else {
            continue;
        };
        rule.insert("on".into(), json!(on));
        rule.insert("off".into(), json!(off));
        let rule = Value::Object(rule);
        if !rules.contains(&rule) && price <= left {
            left -= price;
            rules.push(rule);
        }
    }
    rules
}

struct Filter {
    is_exception: bool,
    on: Vec<String>,
    off: Vec<String>,
    /// `None` in an exception for every scriptlet of its sites.
    action: Option<Value>,
}

impl Filter {
    /// `None` for what Bruma does not do, and for what is only for other sites.
    fn parse(line: &str) -> Option<Self> {
        let filter = CosmeticFilter::parse(line, false, PermissionMask::default()).ok()?;
        if !filter.mask.contains(CosmeticFilterMask::SCRIPT_INJECT) {
            return None;
        }
        let is_exception = filter.mask.contains(CosmeticFilterMask::UNHIDE);
        let [CosmeticFilterOperator::CssSelector(text)] = filter.selector.as_slice() else {
            return None;
        };
        let arguments = arguments(text)?;
        let action = action(&arguments);
        if !is_exception {
            cost::of(action.as_ref()?)?;
        }
        if action.is_none() && !(is_exception && arguments.is_empty()) {
            return None;
        }
        let is_known = |host: &String| SITES.iter().any(|site| covers(site, host));
        let on: Vec<String> = filter.hostnames?.into_iter().filter(is_known).collect();
        (!on.is_empty()).then(|| Self {
            is_exception,
            on,
            off: filter.not_hostnames.unwrap_or_default(),
            action,
        })
    }
}

/// What is between the commas. A comma of an argument comes after a `\`, or in an argument between quotes.
fn arguments(text: &str) -> Option<Vec<String>> {
    let mut arguments = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let quote = rest
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\'' | '`'));
        let end = quote.unwrap_or(',');
        let body = &rest[quote.map_or(0, char::len_utf8)..];
        let mut argument = String::new();
        let mut chars = body.char_indices().peekable();
        let mut closed = None;
        while let Some((at, c)) = chars.next() {
            match c {
                '\\' if chars.next_if(|(_, next)| *next == end).is_some() => argument.push(end),
                '\\' => {
                    argument.push(c);
                    argument.extend(chars.next().map(|(_, next)| next));
                }
                _ if c == end => {
                    closed = Some(at + 1);
                    break;
                }
                _ => argument.push(c),
            }
        }
        rest = closed.map_or("", |at| body[at..].trim_start());
        if quote.is_some() {
            closed?;
            rest = match rest.strip_prefix(',') {
                Some(rest) => rest.trim_start(),
                None if rest.is_empty() => rest,
                None => return None,
            };
            arguments.push(argument);
        } else {
            arguments.push(argument.trim_end().into());
        }
    }
    Some(arguments)
}

/// What a scriptlet of a list is for `scriptlets.js`. Only with the arguments that Bruma understands: the rest would do something else.
fn action(arguments: &[String]) -> Option<Value> {
    let (name, arguments) = arguments.split_first()?;
    let argument = |index: usize| arguments.get(index).map_or("", String::as_str);
    let is_short = |most: usize| {
        arguments[most.min(arguments.len())..]
            .iter()
            .all(String::is_empty)
    };
    let paths = |text: &str| -> Vec<Vec<String>> {
        let path = |path: &str| path.split('.').map(String::from).collect();
        text.split_whitespace().map(path).collect()
    };
    let name = name.strip_prefix("trusted-").unwrap_or(name);
    let name = name.strip_suffix(".js").unwrap_or(name);
    match name {
        "set" | "set-constant" if is_short(2) => {
            let chain: Vec<_> = argument(0).split('.').collect();
            let mut rule = json!({ "do": "set", "chain": chain });
            // Without a value it is `undefined`, which JSON does not have.
            match argument(1) {
                "undefined" => {}
                "null" => rule["value"] = Value::Null,
                "true" => rule["value"] = json!(true),
                "false" => rule["value"] = json!(false),
                number => rule["value"] = json!(number.parse::<i32>().ok()?),
            }
            (chain.len() <= LONGEST && !chain.contains(&"")).then_some(rule)
        }
        "json-prune" if is_short(2) && !argument(0).is_empty() => Some(json!({
            "do": "prune", "paths": paths(argument(0)), "needs": paths(argument(1)),
        })),
        "json-prune-fetch-response" | "json-prune-xhr-response"
            if is_short(4) && !argument(0).is_empty() && argument(2) == "propsToMatch" =>
        {
            Some(json!({
                "do": "prune", "by": asker(name), "url": address(argument(3))?,
                "paths": paths(argument(0)), "needs": paths(argument(1)),
            }))
        }
        "replace-fetch-response" | "rpfr" | "replace-xhr-response" if is_short(3) => {
            let (by, url) = (asker(name), address(argument(2))?);
            if let (Some(key), Some(_)) = (key(argument(0)), key(argument(1))) {
                return Some(json!({ "do": "key", "by": by, "url": url, "key": key }));
            }
            let (pattern, flags) = argument(0).strip_prefix('/')?.rsplit_once('/')?;
            let keep = matches!(argument(1), "" | "$1").then(|| argument(1))?;
            Some(json!({
                "do": "pattern", "by": by, "url": url, "pattern": pattern, "flags": flags, "keep": keep,
            }))
        }
        "bruma-ask-again" if is_short(3) => Some(json!({
            "do": "again", "sign": argument(0), "params": argument(1), "url": address(argument(2))?,
        })),
        _ => None,
    }
}

fn asker(name: &str) -> &'static str {
    if name.contains("xhr") { "xhr" } else { "fetch" }
}

/// The name in `"name"`, as a key is in JSON.
fn key(text: &str) -> Option<&str> {
    let name = text.strip_prefix('"')?.strip_suffix('"')?;
    let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (!name.is_empty() && name.chars().all(is_plain)).then_some(name)
}

/// A part of an address or a pattern for it. `None` for a rule that also asks for something else, like a method.
fn address(text: &str) -> Option<&str> {
    let text = text.strip_prefix("url:").unwrap_or(text);
    let asks_more = |part: &str| {
        part.split_once(':').is_some_and(|(name, _)| {
            !name.is_empty() && name != "https" && name.chars().all(|c| c.is_ascii_lowercase())
        })
    };
    (!text.is_empty() && !text.split_whitespace().any(asks_more)).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rules of Bruma do not matter for a test about a list.
    fn added(list: &str) -> Vec<Value> {
        let (shipped, chosen) = (rules(&[]), choose(&[list.into()]));
        let new = |rule: &Value| !shipped.contains(rule);
        rules(&chosen).into_iter().filter(new).collect()
    }

    #[test]
    fn a_list_chooses_a_scriptlet_with_its_arguments() {
        assert_eq!(
            added("m.youtube.com,~kids.youtube.com##+js(json-prune, a.[-].b c, d)"),
            [json!({
                "do": "prune", "paths": [["a", "[-]", "b"], ["c"]], "needs": [["d"]],
                "on": ["m.youtube.com"], "off": ["kids.youtube.com"],
            })]
        );
        assert_eq!(
            added(r#"www.youtube.com##+js(trusted-rpfr, '"ads"', '"no_ads"', player?)"#),
            [json!({
                "do": "key", "by": "fetch", "key": "ads", "url": "player?",
                "on": ["www.youtube.com"], "off": [],
            })]
        );
        assert_eq!(
            added(
                r#"www.youtube.com##+js(trusted-replace-xhr-response, /"ads".{2\,4}\]/, , /\/player(?:\?.+)?$/)"#
            ),
            [json!({
                "do": "pattern", "by": "xhr", "pattern": r#""ads".{2,4}\]"#, "flags": "", "keep": "",
                "url": r"/\/player(?:\?.+)?$/", "on": ["www.youtube.com"], "off": [],
            })]
        );
    }

    #[test]
    fn a_rule_of_ublock_for_the_next_shorts_is_followed() {
        assert_eq!(
            added(
                "www.youtube.com##+js(json-prune-fetch-response, a.entries.[-].isAd entries.[-].isAd, , propsToMatch, url:/reel_watch_sequence?)"
            ),
            [json!({
                "do": "prune", "by": "fetch", "url": "/reel_watch_sequence?", "needs": [],
                "paths": [["a", "entries", "[-]", "isAd"], ["entries", "[-]", "isAd"]],
                "on": ["www.youtube.com"], "off": [],
            })]
        );
    }

    #[test]
    fn a_list_cannot_bring_code_or_text_or_ask_the_site_for_something() {
        for scriptlet in [
            "trusted-rpfr, '\"ads\"', '\"x\";alert(1)//', player?",
            "trusted-rpfr, /ads/, alert(1), player?",
            "trusted-rpfr, /ads/g, $1alert(1), player?",
            "set, a.b, alert(1)",
            "set, a.b, noopFunc",
            "rpnt, script, /a/, alert(1)",
            "trusted-replace-node-text, script, a, b",
            "json-prune, a, , stack",
            "json-prune-fetch-response, a, , propsToMatch, method:POST",
            "bruma-ask-again, ads, x, player?",
        ] {
            assert_eq!(
                added(&format!("www.youtube.com##+js({scriptlet})")),
                [] as [Value; 0],
                "{scriptlet}"
            );
        }
    }

    #[test]
    fn a_list_cannot_make_a_page_slow() {
        for scriptlet in [
            r#"trusted-rpfr, /"adSlots(?:\w+)+x/, , player?"#,
            r#"trusted-replace-xhr-response, /":.*?x/, , player?"#,
            r#"trusted-rpfr, '"adSlots"', '"none"', /(\w+)+$/"#,
            "json-prune, *.*.*.*.a",
        ] {
            let line = format!("www.youtube.com##+js({scriptlet})");
            assert_eq!(added(&line), [] as [Value; 0], "{scriptlet}");
        }
        let many: Vec<_> = (0..5000)
            .map(|n| {
                format!(
                    "www.youtube.com##+js(json-prune-fetch-response, a{n}, , propsToMatch, player)"
                )
            })
            .collect();
        let all = rules(&choose(&[many.join("\n")]));
        assert_eq!(all[..rules(&[]).len()], rules(&[]));
        assert!(all.iter().filter_map(cost::of).sum::<usize>() <= cost::MOST);
        let long = format!(
            "www.youtube.com,~{}.com##+js(set, a, true)",
            "a".repeat(LONGEST_LINE)
        );
        assert_eq!(choose(&[long]), [] as [&str; 0]);
    }

    #[test]
    fn a_list_cannot_add_a_site() {
        assert_eq!(
            choose(&["bank.test##+js(set, a, true)".into()]),
            [] as [&str; 0]
        );
        assert_eq!(
            choose(&["notyoutube.com##+js(set, a, true)".into()]),
            [] as [&str; 0]
        );
        let mixed = added("bank.test,www.youtube.com##+js(set, a, true)");
        assert_eq!(mixed[0]["on"], json!(["www.youtube.com"]));
    }

    #[test]
    fn a_list_can_undo_a_rule_of_bruma_or_all_of_them() {
        let ads = |lines: &[&str]| {
            let lines: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
            let rules = rules(&choose(&[lines.join("\n")]));
            let find =
                |rule: &&Value| rule["chain"] == json!(["ytInitialPlayerResponse", "adSlots"]);
            let off = rules.iter().find(find).unwrap()["off"].clone();
            (
                off,
                rules.iter().filter(|rule| rule["off"] == json!([])).count(),
            )
        };
        let (off, others) =
            ads(&["www.youtube.com#@#+js(set, ytInitialPlayerResponse.adSlots, undefined)"]);
        assert_eq!(off, json!(["www.youtube.com"]));
        assert!(others > 0);
        assert_eq!(ads(&["youtube.com#@#+js()"]).1, 0);
    }

    #[test]
    fn takes_the_parts_of_a_list_that_are_for_webkit() {
        let list = "a\n!#if env_firefox\nb\n!#if env_safari\nc\n!#endif\n!#else\nd\n!#endif\n!#if !cap_html_filtering\ne\n!#endif\n! f";
        assert_eq!(lines_for_webkit(list), ["a", "d", "e"]);
    }

    #[test]
    fn bruma_can_follow_every_rule_that_it_ships() {
        let lines = lines_for_webkit(SHIPPED);
        let lines = lines.iter().filter(|line| !line.is_empty());
        assert_eq!(rules(&[]).len(), lines.count());
    }
}
