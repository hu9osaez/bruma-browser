//! adblock-bench <cmd> ...
//!   convert <out-prefix> <list>...              filter lists -> WebKit content rules, split in files of 50,000
//!   native <list>...                            build Brave's engine; report time, memory and speed
//!   judge <requests.json> <n-pages> <list>...   sample real pages; print each request with the engine's verdict
use adblock::{Engine, FilterSet, lists::ParseOptions, request::Request};
use std::{collections::BTreeMap, fs, time::Instant};

fn footprint_mb() -> f64 {
    let o = std::process::Command::new(std::env::var("BIN").unwrap() + "/memtree").arg(std::process::id().to_string()).output().unwrap();
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    v["procs"].as_array().unwrap().iter().find(|p| p["pid"] == std::process::id()).unwrap()["mb"].as_f64().unwrap()
}
fn set(debug: bool, lists: &[String]) -> FilterSet {
    let mut s = FilterSet::new(debug);
    for l in lists { s.add_filter_list(fs::read_to_string(l).unwrap(), ParseOptions::default()); }
    s
}
/// The corpus uses Chrome's names; this is the subset a page can be made to request again.
fn kind(cpt: &str) -> Option<&'static str> {
    Some(match cpt { "script" => "script", "image" => "image", "stylesheet" => "stylesheet", "xhr" | "fetch" => "xmlhttprequest", _ => return None })
}
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a[0].as_str() {
        "convert" => {
            let total: usize = a[2..].iter().map(|l| fs::read_to_string(l).unwrap().lines().filter(|x| !x.is_empty() && !x.starts_with('!') && !x.starts_with('[')).count()).sum();
            let t = Instant::now();
            let (rules, used) = set(true, &a[2..]).into_content_blocking().unwrap();
            let ms = t.elapsed().as_millis();
            for (i, c) in rules.chunks(50_000).enumerate() { fs::write(format!("{}-{i}.json", a[1]), serde_json::to_vec(c).unwrap()).unwrap(); }
            println!("{{\"filters\":{total},\"converted\":{},\"webkit_rules\":{},\"ms\":{ms}}}", used.len(), rules.len());
        }
        "native" => {
            let before = footprint_mb(); let t = Instant::now();
            let e = Engine::new_with_filter_set(set(false, &a[1..]));
            let ms = t.elapsed().as_millis(); let size = e.serialize().len();
            let r = Request::new("http://www.google-analytics.com/analytics.js", "http://example.com/", "script", "GET").unwrap();
            let t = Instant::now(); let mut n = 0; for _ in 0..100_000 { n += e.check_network_request(&r).should_block() as u32 }
            let us = t.elapsed().as_micros();
            println!("{{\"build_ms\":{ms},\"engine_mb\":{:.1},\"serialized_mb\":{:.1},\"us_per_check\":{:.2},\"blocked\":{n}}}", footprint_mb() - before, size as f64 / 1048576.0, us as f64 / 1e5);
        }
        "judge" => {
            let want: usize = a[2].parse().unwrap(); let e = Engine::new_with_filter_set(set(false, &a[3..]));
            let mut pages: BTreeMap<String, BTreeMap<String, &'static str>> = BTreeMap::new();
            for l in fs::read_to_string(&a[1]).unwrap().lines() {
                let v: serde_json::Value = serde_json::from_str(l).unwrap();
                let (f, u) = (v["frameUrl"].as_str().unwrap_or(""), v["url"].as_str().unwrap_or(""));
                // Plain http lets a local proxy see and answer every request. Verdicts are taken on that same URL.
                let h = |s: &str| { let s = s.split('#').next().unwrap(); s.strip_prefix("https://").map_or_else(|| s.to_string(), |rest| format!("http://{rest}")) };
                if let (Some(k), true, true) = (kind(v["cpt"].as_str().unwrap_or("")), f.starts_with("http"), u.starts_with("http") && u.len() < 1500) { pages.entry(h(f)).or_default().insert(h(u), k); }
            }
            let pages: Vec<_> = pages.into_iter().filter(|(_, r)| (10..=80).contains(&r.len())).collect();
            let step = (pages.len() / want).max(1);
            for (f, r) in pages.iter().step_by(step).take(want) {
                let r: Vec<_> = r.iter().filter_map(|(u, k)| Request::new(u, f, k, "GET").ok().map(|q| serde_json::json!({"url": u, "type": k, "block": e.check_network_request(&q).should_block()}))).collect();
                println!("{}", serde_json::json!({"page": f, "requests": r}));
            }
        }
        _ => panic!("unknown command"),
    }
}
