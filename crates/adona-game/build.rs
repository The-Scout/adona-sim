//! Picks the world seed the game is built with.
//!
//! The game's own seed is kept outside the repository, in the gitignored
//! `setting/` folder at the workspace root. When it is there it is used;
//! when it is not, the generic `assets/world_seed.example.json` is, so the
//! public repository builds and tests on its own.

// Cargo notices the folder by its files' modified times, so a file copied
// in with an old time needs a `touch` before the next build sees it.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let own = manifest.join("../../setting/world_seed.json");
    let example = manifest.join("assets/world_seed.example.json");
    println!("cargo::rerun-if-changed={}", own.display());
    println!("cargo::rerun-if-changed={}", example.display());

    let chosen = if own.is_file() { own } else { example };
    let chosen = chosen.canonicalize().unwrap();
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("world_seed.json");
    std::fs::copy(&chosen, &out).unwrap();
    // The viewer reads the seed again at run time, from where it was found,
    // so an edit to it needs no rebuild.
    println!("cargo::rustc-env=ADONA_WORLD_SEED={}", chosen.display());
}
