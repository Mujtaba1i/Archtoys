// PowerRename's S.P.R (v1.3.3): what the selected names share, from names anyone could have
// chosen. A pattern it offers is in at least one of them.
#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../src/rename/spr.rs"]
#[allow(dead_code)]
mod spr;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else { return };
    // one name a line, a folder when it ends in /
    let names: Vec<(String, bool)> =
        text.lines().take(200).map(|l| (l.trim_end_matches('/').to_string(), l.ends_with('/'))).collect();
    for found in spr::find(&names) {
        assert!(found.count >= 1 && found.count <= names.len(), "{found:?} for {} names", names.len());
    }
});
