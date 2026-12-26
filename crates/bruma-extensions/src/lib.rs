//! What an extension is before WebKit runs it: its package, and the folder with the installed ones.

rust_i18n::i18n!("locales", fallback = "en");
bruma_core::test_in_spanish!();

mod crx;
pub mod library;
pub mod package;
mod sha256;
mod signature;
pub mod store;
