//! A pasted or typed color, in every field: nothing panics, and a color read is shown again as
//! a color that reads back.
#![no_main]

#[allow(dead_code)]
#[path = "../../src/color.rs"]
mod color;

use color::ColorField;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else { return };
    let _ = color::parse_hex_flexible(text);
    for field in ColorField::ALL {
        if let Some(rgb) = color::parse_color(field, text) {
            let shown = color::format_canonical(field, rgb);
            assert!(color::parse_color(field, &shown).is_some(), "{text:?} in {field:?} shown as {shown:?}");
        }
    }
});
