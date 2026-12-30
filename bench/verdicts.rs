//! verdicts <requests.json> <pages> <list>...: what Brave's engine decides on a sample of recorded pages, one page per line.
use adblock::{Engine, FilterSet, lists::ParseOptions, request::Request};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs};

/// The corpus uses Chrome's names. These are the kinds a page can be made to request again.
fn kind(name: &str) -> Option<&'static str> {
    Some(match name {
        "script" => "script",
        "image" => "image",
        "stylesheet" => "stylesheet",
        "xhr" | "fetch" => "xmlhttprequest",
        _ => return None,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut filters = FilterSet::new(false);
    for list in &args[2..] {
        filters.add_filter_list(fs::read_to_string(list).unwrap(), ParseOptions::default());
    }
    let engine = Engine::new_with_filter_set(filters);
    // Plain http, so that a local proxy can see and answer every request.
    let plain = |url: &str| {
        let url = url.split('#').next().unwrap();
        url.strip_prefix("https://")
            .map_or_else(|| url.to_string(), |rest| format!("http://{rest}"))
    };
    let mut pages: BTreeMap<String, BTreeMap<String, &str>> = BTreeMap::new();
    for line in fs::read_to_string(&args[0]).unwrap().lines() {
        let request: Value = serde_json::from_str(line).unwrap();
        let text = |key| request[key].as_str().unwrap_or("");
        let (page, url) = (text("frameUrl"), text("url"));
        if let Some(kind) = kind(text("cpt"))
            && page.starts_with("http")
            && url.starts_with("http")
            && url.len() < 1500
        {
            pages
                .entry(plain(page))
                .or_default()
                .insert(plain(url), kind);
        }
    }
    let pages: Vec<_> = pages
        .into_iter()
        .filter(|(_, requests)| (10..=80).contains(&requests.len()))
        .collect();
    let wanted: usize = args[1].parse().unwrap();
    for (page, requests) in pages
        .iter()
        .step_by((pages.len() / wanted).max(1))
        .take(wanted)
    {
        let requests: Vec<_> = requests
            .iter()
            .filter_map(|(url, kind)| {
                let request = Request::new(url, page, kind, "GET").ok()?;
                Some(json!({ "url": url, "type": kind, "block": engine.check_network_request(&request).should_block() }))
            })
            .collect();
        println!("{}", json!({ "page": page, "requests": requests }));
    }
}
