//! The Color Picker's search box: any text, nothing panics, every hit is a real color name.
#![no_main]

#[allow(dead_code)]
#[path = "../../src/color.rs"]
mod color;
#[allow(dead_code)]
#[path = "../../src/name_index.rs"]
mod name_index;
#[allow(dead_code)]
#[path = "../../src/search.rs"]
mod search;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else { return };
    for hit in search::search(text).hits {
        let _ = search::entry(hit);
    }
});
