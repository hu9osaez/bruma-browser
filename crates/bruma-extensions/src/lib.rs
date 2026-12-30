rust_i18n::i18n!("locales", fallback = "en");
bruma_core::test_in_spanish!();

mod crx;
pub mod library;
pub mod package;
mod sha256;
mod signature;
pub mod store;
