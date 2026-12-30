// What the system tells Text Extractor's installer (v1.3.3): /etc/os-release, and the lines
// pacman, apt, dnf, zypper and rpm-ostree print while downloading Tesseract.
#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../src/ocr/install.rs"]
#[allow(dead_code)]
mod install;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else { return };
    let _ = install::detect_from(text, false);
    let _ = install::detect_from(text, true);
    for manager in ["pacman", "apt", "dnf", "zypper", "rpm-ostree"] {
        let mut parser = install::Parser::new(manager);
        for (i, line) in text.lines().enumerate() {
            if let Some(progress) = parser.feed(line, i as f64 * 0.25) {
                if let Some(f) = progress.fraction {
                    assert!((0.0..=1.0).contains(&f), "{manager}: fraction {f} after {line:?}");
                }
            }
        }
    }
});
