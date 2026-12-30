// QRunner's scanner on made-up screens (v1.3.3): any picture on the screen goes through the
// barcode reader, and what it finds must lie inside the screen.
#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../src/qrunner/scan.rs"]
#[allow(dead_code)]
mod scan;

fuzz_target!(|data: &[u8]| {
    // the first two bytes give the size (up to 256 x 256, so each try stays fast), the rest the
    // pixels, repeated to fill it: gray, or colored when the fourth byte is odd
    let [w, h, color, rest @ ..] = data else { return };
    if rest.is_empty() {
        return;
    }
    let (width, height) = (21 + *w as u32 % 236, 21 + *h as u32 % 236);
    let n = (width * height) as usize;
    let rgba: Vec<u8> = if color % 2 == 1 {
        (0..n * 4).map(|i| if i % 4 == 3 { 255 } else { rest[i / 4 * 3 % rest.len()].wrapping_add((i % 4) as u8 * 85) }).collect()
    } else {
        (0..n).flat_map(|i| { let v = rest[i % rest.len()]; [v, v, v, 255] }).collect()
    };
    for found in scan::scan_screen(&rgba, width, height) {
        assert!(found.x + found.w <= width && found.y + found.h <= height, "{found:?} outside {width} x {height}");
        assert_eq!(found.link, scan::is_link(&found.text));
    }
});
