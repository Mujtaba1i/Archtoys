// What Tesseract prints (v1.3.3): its version line, and the words with their boxes (TSV) that
// become the text, read as they come.
#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../src/ocr/engine.rs"]
#[allow(dead_code)]
mod engine;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else { return };
    if let Some(version) = engine::parse_version(text) {
        engine::version_ok(version);
    }
    let words = engine::parse_tsv(text);
    engine::text_from_words(&words, false);
    // with the lines kept, every word is in the text (joined, "exam-" and "ple" become "example")
    let read = engine::text_from_words(&words, true);
    for word in &words {
        assert!(read.contains(&word.text), "{:?} left out of {read:?}", word.text);
    }
});
