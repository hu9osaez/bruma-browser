//! How long the history takes with many pages: `cargo run --release --example history -- <new folder> [pages]`.
//! Each line is a step with its median, fastest and slowest time in milliseconds. The folder keeps the database, and the next time it is not made again.

use std::path::Path;
use std::time::Instant;

use bruma_core::history::{self, By, History};
use bruma_core::lasting::Lasting;

const TIMES: usize = 21;
const SITES: usize = 2_000;
const WORDS: [&str; 16] = [
    "Canción", "bruma", "noticias", "video", "receta", "guía", "precio", "mapa", "rápido", "azul",
    "historia", "código", "música", "viaje", "foro", "clima",
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = args.first().expect("a folder for the database");
    let pages = args
        .get(1)
        .map_or(100_000, |n| n.parse().expect("a number"));
    let folder = Path::new(folder);
    let now = history::now();
    if !folder.join("history.db").exists() {
        fill(folder, pages, now);
    }

    measure("open", || drop(History::open(Some(folder), now)));
    let history = History::open(Some(folder), now);
    measure("first page of the window", || history.find("", None, 200));
    let first = history.find("", None, 200);
    assert!(!first.is_empty(), "the database has no pages");
    measure("next page", || history.find("", first.last(), 200));
    for text in [
        "a",
        "cancion",
        "cancion bruma",
        "site77.test",
        "nothing has this",
    ] {
        measure(&format!("search «{text}»"), || {
            history.find(text, None, 200)
        });
    }
    for text in ["s", "site7", "cancion", "nothing"] {
        measure(&format!("suggestions for «{text}»"), || {
            (history.complete(text, now), history.suggest(text, 6, now))
        });
    }
    measure("sites of the new tab", || history.most_used(10, now));
    measure("visit", || {
        history.visit(
            &Lasting::was_kept("https://new.test/".into()),
            "New",
            By::Person,
            now,
        )
    });
    history.forget_pages(&["https://new.test/".into()]);
    drop(history);

    let copy = std::env::temp_dir().join(format!("bruma-history-copy-{}", std::process::id()));
    std::fs::create_dir(&copy).expect("a new folder for a copy");
    std::fs::copy(folder.join("history.db"), copy.join("history.db")).expect("a copy");
    let history = History::open(Some(&copy), now);
    let started = Instant::now();
    history.forget_since(i64::MIN);
    println!(
        "delete all, once: {:.1}",
        started.elapsed().as_secs_f64() * 1e3
    );
    drop(history);
    std::fs::remove_dir_all(copy).expect("the copy");
}

fn fill(folder: &Path, pages: usize, now: i64) {
    let history = History::open(Some(folder), now);
    // Any order but the one of the time, as in a real life.
    let mut seed = 1_u64;
    let mut random = |below: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % below
    };
    for index in 0..pages {
        let site = random(SITES);
        let words: Vec<_> = (0..6).map(|_| WORDS[random(WORDS.len())]).collect();
        let address = format!(
            "https://www.site{site}.test/{}/{index}?from={}&id={:016x}",
            words[..2].join("-").to_lowercase(),
            words[2],
            random(usize::MAX)
        );
        // 300 days are more milliseconds than `random` reaches.
        let before = (random(300 * 24) * 3_600_000 + random(3_600_000)) as i64;
        history.visit(
            &Lasting::was_kept(address),
            &words.join(" "),
            By::Person,
            now - before,
        );
    }
}

fn measure<T>(name: &str, step: impl Fn() -> T) {
    let mut times: Vec<f64> = (0..TIMES)
        .map(|_| {
            let started = Instant::now();
            let result = step();
            let time = started.elapsed().as_secs_f64() * 1e3;
            drop(result);
            time
        })
        .collect();
    times.sort_by(f64::total_cmp);
    println!(
        "{name}: {:.2} ({:.2} to {:.2})",
        times[TIMES / 2],
        times[0],
        times[TIMES - 1]
    );
}
