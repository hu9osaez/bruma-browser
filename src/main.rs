mod address;
mod address_field;
mod automation;
mod browser;
mod command;
mod dialogs;
mod error_page;
mod menu;
mod strip;
mod tabs;

use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;

use address::Address;
use browser::Browser;

/// `bruma [--automation] [address...]`
fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let automated = args.first().is_some_and(|arg| arg == "--automation");
    if automated {
        args.remove(0);
    }
    let addresses = args.iter().filter_map(|arg| Address::from_typed(arg));

    let mtm = MainThreadMarker::new().expect("main runs on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    let browser = Browser::open(&app, addresses, automated);
    if automated {
        automation::start(browser.clone());
    }
    app.run();
}
