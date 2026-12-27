//! QRunner's two histories, the last 500 made and the last 500 scanned codes, sealed like Text
//! Extractor's (src/vault.rs). No keyring: they stay in memory, as Text Extractor's does.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAX: usize = 500;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Made {
    /// what was typed
    pub text: String,
    /// what the code holds: the ha.mr link, or the text itself
    pub inside: String,
    pub hamr: bool,
    pub at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    pub text: String,
    /// "QR code", "Barcode, EAN-13"
    pub kind: String,
    /// the toy whose frozen screen found it
    pub from: String,
    pub at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub made: Vec<Made>,
    pub seen: Vec<Seen>,
}

fn path() -> PathBuf {
    crate::ocr::lang::app_data_dir().join("qrunner-history.atv")
}

/// False when a sealed history exists that this run can't open: it's left as it is, as Text
/// Extractor's (src/ocr/history.rs), not written over with an empty one.
static WRITABLE: AtomicBool = AtomicBool::new(true);

pub fn load() -> History {
    let (history, writable) = load_from(&path());
    WRITABLE.store(writable, Ordering::Relaxed);
    history
}

/// The history in `path`, and whether it may be written over (not when it's there but doesn't open).
fn load_from(path: &std::path::Path) -> (History, bool) {
    match crate::vault::read(path) {
        Ok(d) => (serde_json::from_slice(&d).unwrap_or_default(), true),
        Err(err) => {
            let there = path.exists();
            if there {
                eprintln!("qrunner: the saved history doesn't open now ({err}), so it's left as it is");
            }
            (History::default(), !there)
        }
    }
}

/// Written whole, sealed. Without a key it isn't written at all.
pub fn save(h: &History) {
    if crate::vault::key().is_none() || !WRITABLE.load(Ordering::Relaxed) {
        return;
    }
    let Ok(data) = serde_json::to_vec(h) else { return };
    if let Err(err) = crate::vault::write(&path(), &data) {
        eprintln!("qrunner: couldn't keep the history: {err}");
    }
}

impl History {
    /// Newest first. The same code again moves to the top instead of showing twice.
    pub fn add_made(&mut self, m: Made) {
        self.made.retain(|o| o.inside != m.inside || o.text != m.text);
        self.made.insert(0, m);
        self.made.truncate(MAX);
    }

    pub fn add_seen(&mut self, s: Seen) {
        self.seen.retain(|o| o.text != s.text || o.kind != s.kind);
        self.seen.insert(0, s);
        self.seen.truncate(MAX);
    }
}

/// The rows a search shows: their places in the list, newest first. Ignores case.
pub fn matching<'a>(texts: impl Iterator<Item = &'a str>, search: &str) -> Vec<usize> {
    let search = search.trim().to_lowercase();
    texts.enumerate().filter(|(_, t)| search.is_empty() || t.to_lowercase().contains(&search)).map(|(i, _)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_first_no_twins_at_most_500() {
        let mut h = History::default();
        for i in 0..600 {
            h.add_made(Made { text: format!("t{i}"), inside: format!("t{i}"), hamr: false, at: i });
        }
        assert_eq!(h.made.len(), MAX);
        assert_eq!(h.made[0].text, "t599");
        h.add_made(Made { text: "t300".into(), inside: "t300".into(), hamr: false, at: 700 });
        assert_eq!(h.made.len(), MAX);
        assert_eq!((h.made[0].text.as_str(), h.made[0].at), ("t300", 700));
        assert_eq!(h.made.iter().filter(|m| m.text == "t300").count(), 1);
        for i in 0..3 {
            h.add_seen(Seen { text: "A".into(), kind: "QR code".into(), from: "Color Picker".into(), at: i });
        }
        assert_eq!(h.seen.len(), 1);
    }

    #[test]
    fn a_history_that_does_not_open_is_never_written_over() {
        let dir = std::env::temp_dir().join(format!("archtoys-qr-history-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("qrunner-history.atv");
        // none yet: an empty one, written when there's something
        let (h, writable) = load_from(&file);
        assert!(h.made.is_empty() && writable);
        // there but not one this run opens (damaged, or sealed with another key): kept
        std::fs::write(&file, b"ATV1 not a history this key opens").unwrap();
        let (h, writable) = load_from(&file);
        assert!(h.made.is_empty() && !writable);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn search_ignores_case() {
        let texts = ["https://GitHub.com", "Locker 14", "github pages"];
        assert_eq!(matching(texts.iter().copied(), "github"), vec![0, 2]);
        assert_eq!(matching(texts.iter().copied(), "  "), vec![0, 1, 2]);
        assert!(matching(texts.iter().copied(), "nothing").is_empty());
    }

    #[test]
    fn old_or_broken_files_read_as_empty() {
        let h: History = serde_json::from_str(r#"{"made": [{"text": "x"}], "extra": 1}"#).unwrap();
        assert_eq!(h.made[0].text, "x");
        assert!(h.seen.is_empty());
    }
}
