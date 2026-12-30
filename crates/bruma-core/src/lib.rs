//! What Bruma knows and decides, without a window or a page. Nothing here may use AppKit or WebKit.

#[macro_use]
pub mod language;

rust_i18n::i18n!("locales", fallback = "en");
test_in_spanish!();

pub mod address;
pub mod article;
pub mod bookmarks;
pub mod disk;
pub mod downloads;
pub mod file_name;
pub mod gesture;
pub mod history;
pub mod lasting;
pub mod newtab;
pub mod pins;
pub mod receive;
pub mod search;
pub mod session;
pub mod settings;
pub mod sites;
pub mod tabs;
pub mod theme;

/// A place for the files of a test, with nothing there.
#[cfg(test)]
fn clean_folder(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("bruma-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}
