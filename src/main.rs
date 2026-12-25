mod address;
mod address_field;
mod article;
mod automation;
mod bar;
mod blocker;
mod bookmark_automation;
mod bookmark_bar;
mod bookmark_editor;
mod bookmark_file;
mod bookmark_menu;
mod bookmark_star;
mod bookmark_window;
mod bookmarking;
mod bookmarks;
mod bridge;
mod browser;
mod certificate;
mod clean_address;
mod column;
mod command;
mod dialogs;
mod disk;
mod dock;
mod download_list;
mod downloading;
mod downloads;
mod error_page;
mod extensions;
mod file_name;
mod filters;
mod find;
mod floating;
mod gesture;
mod gpui_port;
mod group_editor;
mod held;
mod history;
mod history_window;
mod inspector;
mod lasting;
mod layout;
mod library;
mod manager;
mod memory;
mod menu;
mod notices;
mod offscreen;
mod open_tabs;
mod package;
mod page_actions;
mod palette;
mod pixels;
mod popup_notice;
mod popups;
mod print;
mod private;
mod private_notice;
mod quirks;
mod reader;
mod reader_panel;
mod reopen;
mod rows;
mod scriptlets;
mod session;
mod settings;
mod settings_window;
mod sign_in;
mod site_data;
mod site_icon;
mod site_panel;
mod site_rules;
mod sites;
mod sleep;
mod strip;
mod strip_automation;
mod strip_cell;
mod strip_drag;
mod strip_menu;
mod strip_picture;
mod suggestions;
mod switcher;
mod tab;
mod tabs;
mod update;
mod usage;
mod usage_window;
mod user_agent;
mod visits;
mod web_tab;
mod zooms;

use std::path::Path;
use std::process::ExitCode;

use objc2::MainThreadMarker;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSApplication, NSApplicationActivationOptions, NSRunningApplication};
use objc2_foundation::ns_string;

use address::Address;
use automation::Config;
use browser::Browser;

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
                    "--automation takes {{ proxy?: port, blocking?: {{ store, lists, scriptlets? }}, memory?: {{ idle_ms }}, extensions?: folder, profile?: folder, keeps_data?: bool, in_sight?: bool }}, and extensions need CFFIXED_USER_HOME"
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

    let claim = browser::profile(config.as_ref()).map(|folder| session::claim(&folder));
    if matches!(claim, Some(None)) {
        show_the_other_run();
        return ExitCode::SUCCESS;
    }

    let app = NSApplication::sharedApplication(mtm);
    let automated = config.is_some();
    // The pool of `run` never sees what is made here, and the first tabs would keep their processes until the end.
    let browser = autoreleasepool(|_| Browser::open(&app, addresses, config));
    if automated {
        automation::start(browser);
    }
    app.run();
    ExitCode::SUCCESS
}

/// The one that already has the tabs of the person.
fn show_the_other_run() {
    let own = std::process::id() as i32;
    let all = NSRunningApplication::runningApplicationsWithBundleIdentifier(ns_string!(
        "app.bruma.Bruma"
    ));
    if let Some(other) = all.iter().find(|app| app.processIdentifier() != own) {
        other.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    }
}
