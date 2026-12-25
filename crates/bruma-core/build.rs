//! The texts are read while the crate is compiled, and Cargo does not know those files.

fn main() {
    println!("cargo:rerun-if-changed=locales");
}
