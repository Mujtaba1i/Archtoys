//! The pictures of Text Extractor's entries (v1.0.0): the selection of every
//! capture is kept, so Find the font can run on any entry later, encrypted
//! like the history (vault.rs) in `pictures/NAME.atv`.
//!
//! Limits: a picture goes when its entry goes, pictures older than 30 days
//! are deleted (the entry stays as text), and past 100 MB the oldest go
//! first. Without a key they're kept in memory only, for this run.
//!
//! Before v1.0.0 only font entries kept a picture, as a plain PNG in
//! `font-pictures/`: one of those is sealed and moved the first time it's read.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// Pictures are deleted this long after their capture.
pub(crate) const MAX_AGE_SECS: u64 = 30 * 24 * 60 * 60;
/// All of them together stay under this; the oldest go first.
pub(crate) const MAX_BYTES: u64 = 100 * 1024 * 1024;

/// Without a key: the pictures of this run, by name (PNG bytes).
static MEMORY: Mutex<Option<HashMap<String, Vec<u8>>>> = Mutex::new(None);

fn dir() -> PathBuf {
    super::lang::app_data_dir().join("pictures")
}

/// Where font entries' plain pictures were before v1.0.0.
pub(crate) fn legacy_dir() -> PathBuf {
    super::lang::app_data_dir().join("font-pictures")
}

fn file(name: &str) -> PathBuf {
    dir().join(format!("{name}.atv"))
}

fn memory<R>(f: impl FnOnce(&mut HashMap<String, Vec<u8>>) -> R) -> R {
    let mut m = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
    f(m.get_or_insert_with(HashMap::new))
}

/// Keeps a selection (RGBA). Its name, for the entry, or None if it couldn't be kept.
pub(crate) fn save(rgba: &[u8], width: u32, height: u32, time: u64) -> Option<String> {
    let mut png = Vec::new();
    image::write_buffer_with_format(
        &mut std::io::Cursor::new(&mut png),
        rgba,
        width,
        height,
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|e| eprintln!("pictures: {e}"))
    .ok()?;
    let name = format!("{time}.png");
    if crate::vault::key().is_some() {
        crate::vault::write(&file(&name), &png).map_err(|e| eprintln!("pictures: couldn't keep it: {e}")).ok()?;
    } else {
        memory(|m| m.insert(name.clone(), png));
    }
    Some(name)
}

/// A kept picture, as RGBA. None when it's gone (deleted, too old, or kept in memory by an earlier run).
pub(crate) fn load(name: &str) -> Option<image::RgbaImage> {
    if name.is_empty() {
        return None;
    }
    let png = memory(|m| m.get(name).cloned()).or_else(|| crate::vault::read(&file(name)).ok()).or_else(|| migrate(name))?;
    image::load_from_memory(&png).ok().map(|i| i.into_rgba8())
}

/// A font entry's plain picture from before v1.0.0: sealed and moved (with
/// a key), or just read (without one).
fn migrate(name: &str) -> Option<Vec<u8>> {
    let old = legacy_dir().join(name);
    let png = std::fs::read(&old).ok()?;
    if crate::vault::key().is_some() && crate::vault::write(&file(name), &png).is_ok() {
        let _ = std::fs::remove_file(&old);
    }
    Some(png)
}

pub(crate) fn remove(name: &str) {
    if name.is_empty() {
        return;
    }
    memory(|m| m.remove(name));
    let _ = std::fs::remove_file(file(name));
    let _ = std::fs::remove_file(legacy_dir().join(name));
}

/// Settings: Saved pictures, deleted (the entries keep their text and fonts).
pub(crate) fn clear() {
    memory(HashMap::clear);
    let _ = std::fs::remove_dir_all(dir());
    let _ = std::fs::remove_dir_all(legacy_dir());
}

/// How much the kept pictures take, in bytes.
pub(crate) fn total_bytes() -> u64 {
    let on_disk: u64 = [dir(), legacy_dir()]
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .filter_map(|e| e.ok()?.metadata().ok())
        .map(|m| m.len())
        .sum();
    on_disk + memory(|m| m.values().map(|v| v.len() as u64).sum::<u64>())
}

/// Which pictures go, given the ones the entries use (name, the entry's time,
/// bytes), newest first: those over 30 days old, then the oldest until the
/// rest fit in 100 MB.
pub(crate) fn to_drop(used: &[(String, u64, u64)], now: u64) -> Vec<String> {
    let mut drop = Vec::new();
    let mut total = 0u64;
    for (name, time, bytes) in used {
        if now.saturating_sub(*time) > MAX_AGE_SECS || total + bytes > MAX_BYTES {
            drop.push(name.clone());
        } else {
            total += bytes;
        }
    }
    drop
}

/// The bytes a picture takes on disk (or in memory).
pub(crate) fn size(name: &str) -> u64 {
    memory(|m| m.get(name).map(|v| v.len() as u64))
        .or_else(|| std::fs::metadata(file(name)).ok().map(|m| m.len()))
        .or_else(|| std::fs::metadata(legacy_dir().join(name)).ok().map(|m| m.len()))
        .unwrap_or(0)
}

/// Files no entry uses any more (left from an entry deleted while the
/// history couldn't be saved, or a crash): gone too.
pub(crate) fn drop_unused(used: &[String]) {
    for d in [dir(), legacy_dir()] {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let file_name = entry.file_name().to_string_lossy().to_string();
            let name = file_name.strip_suffix(".atv").unwrap_or(&file_name);
            if !used.iter().any(|u| u == name) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_pictures_go_and_the_rest_fit_in_100_mb() {
        let now = 100 * 24 * 60 * 60;
        let day = 24 * 60 * 60;
        let mb = 1024 * 1024;
        // newest first: today 60 MB, yesterday 30 MB, 2 days 20 MB (over 100 MB with it), 40 days old 1 MB
        let used = vec![
            ("a.png".to_string(), now, 60 * mb),
            ("b.png".to_string(), now - day, 30 * mb),
            ("c.png".to_string(), now - 2 * day, 20 * mb),
            ("d.png".to_string(), now - 40 * day, mb),
        ];
        assert_eq!(to_drop(&used, now), ["c.png", "d.png"]);
        assert!(to_drop(&used[..2], now).is_empty());
        assert!(to_drop(&[], now).is_empty());
    }
}
