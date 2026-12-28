//! A scanned code's text, or a pasted one: nothing panics, and what reads back makes the same
//! link again.
#![no_main]

#[allow(dead_code)]
#[path = "../../src/qrunner/hamr.rs"]
mod hamr;

use hamr::Alphabet;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else { return };
    let _ = hamr::expand(text);
    for alphabet in [Alphabet::Ascii, Alphabet::Qr, Alphabet::Emoji] {
        // a payload that reads back, packed again, then stays the same at each round. Not after
        // the first: a made-up payload can say port 0, which ha.mr itself reads as ":0" and packs
        // as no port, and Archtoys does as ha.mr does
        if let Ok(back) = hamr::decompress(text, alphabet) {
            if let Ok(again) = hamr::compress(&back, alphabet) {
                let link = hamr::decompress(&again, alphabet).unwrap_or_else(|e| panic!("{text:?} with {alphabet:?}: {e}"));
                assert_eq!(hamr::compress(&link, alphabet).as_ref(), Ok(&again), "{text:?} with {alphabet:?}");
            }
        }
    }
    // the short link and the code's link lead to the same place
    if let Ok(short) = hamr::shorten(text, true, false) {
        assert_eq!(hamr::expand(&short.link), hamr::expand(&short.qr), "{text:?}");
    }
});
