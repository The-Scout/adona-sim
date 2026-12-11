//! The tests of the game's own scenario. They live with that scenario in
//! the gitignored `setting/` folder; when it is absent this file is empty.

#![cfg(adona_setting)]

include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../setting/headless_tests.rs"
));
