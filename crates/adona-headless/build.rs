//! Turns on the tests of the game's own scenario when it is present.
//!
//! That scenario is kept outside the repository, in the gitignored
//! `setting/` folder at the workspace root, with the tests that check it.
//! Without it, `tests/setting.rs` is empty and everything else still runs.

// Cargo notices the folder by its files' modified times, so a file copied
// in with an old time needs a `touch` before the next build sees it.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let setting = manifest.join("../../setting");
    let scenario = setting.join("adona.json");
    let tests = setting.join("headless_tests.rs");
    println!("cargo::rerun-if-changed={}", scenario.display());
    println!("cargo::rerun-if-changed={}", tests.display());
    println!("cargo::rustc-check-cfg=cfg(adona_setting)");
    if scenario.is_file() && tests.is_file() {
        println!("cargo::rustc-cfg=adona_setting");
    }
}
