#[macro_use]
extern crate bruma_core;
#[macro_use]
extern crate rust_i18n;

/// The text of a name as AppKit takes it. The places of the text go after the name, as in `t!`.
macro_rules! say {
    ($($text:tt)+) => {
        objc2_foundation::NSString::from_str(&t!($($text)+))
    };
}

mod ask;
mod automation;
mod bookmarks;
mod browser;
mod downloads;
mod extensions;
mod history;
mod inner;
mod language;
mod page;
mod private;
mod reader;
mod settings;
mod sites;
mod start;
mod strip;
mod ui;
mod usage;
mod welcome;
mod window;

rust_i18n::i18n!("locales", fallback = "en");
test_in_spanish!();

use std::path::Path;
use std::process::ExitCode;

use automation::Config;
use browser::Browser;
use objc2::MainThreadMarker;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSApplication, NSApplicationActivationOptions, NSRunningApplication};
use objc2_foundation::ns_string;

use bruma_blocking::update;
use bruma_core::address::Address;
use bruma_core::session;

const USAGE: &str = "bruma [--automation <json>] [address...], bruma --update-lists <folder> <url>... [--scriptlets <url>...] or bruma --version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mtm = MainThreadMarker::new().expect("main runs on the main thread");
    let (config, addresses) = match args.as_slice() {
        ["--update-lists", folder, urls @ ..] => {
            return match update::run(Path::new(folder), urls, mtm) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            };
        }
        ["--automation", json, addresses @ ..] => match Config::parse(json) {
            Some(config) => (Some(config), addresses),
            None => {
                eprintln!(
                    "--automation takes {{ proxy?: port, blocking?: {{ store, lists, scriptlets? }}, memory?: {{ idle_ms }}, suspends_s?: seconds, extensions?: folder, profile?: folder, keeps_data?: bool, front?: bool, answers?: port, welcome?: bool, downloads?: {{ stays_ms?, shows_ms? }}, store?: {{ publisher, origin }}, clipboard?: bool, place?: [x, y], language?: \"es\"|\"en\" }}, and extensions need CFFIXED_USER_HOME"
                );
                return ExitCode::FAILURE;
            }
        },
        ["--version"] => {
            println!("Bruma {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        // As an address it would open Bruma with what the person has there.
        [option, ..] if option.starts_with("--") => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
        addresses => (None, addresses),
    };
    let addresses = addresses
        .iter()
        .filter_map(|text| Address::from_typed(text));

    let hidden = config.as_ref().is_some_and(|config| !config.front);
    let claim = browser::profile(config.as_ref()).map(|folder| session::claim(&folder));
    if matches!(claim, Some(None)) {
        if !hidden {
            show_the_other_run();
        }
        return ExitCode::SUCCESS;
    }

    let automated = config.is_some();
    if hidden {
        automation::leave_the_keyboard();
    }
    let app = NSApplication::sharedApplication(mtm);
    if hidden {
        automation::hide_windows(&app);
    }
    // The pool of `run` never sees what is made here, and the first tabs would keep their processes until the end.
    let browser = autoreleasepool(|_| Browser::open(&app, addresses, config));
    if automated {
        automation::start(browser);
    }
    app.run();
    ExitCode::SUCCESS
}

fn show_the_other_run() {
    let own = std::process::id() as i32;
    let all = NSRunningApplication::runningApplicationsWithBundleIdentifier(ns_string!(
        "app.bruma.Bruma"
    ));
    if let Some(other) = all.iter().find(|app| app.processIdentifier() != own) {
        other.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    }
}
