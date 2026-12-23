//! Each Text Extractor entry's capture, kept encrypted in `pictures/NAME.atv` so
//! Find the font can run later. Without a vault key they live in memory for this run only.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

pub(crate) const MAX_AGE_SECS: u64 = 30 * 24 * 60 * 60;
pub(crate) const MAX_BYTES: u64 = 100 * 1024 * 1024;

/// Without a vault key: this run's pictures, by name (PNG bytes).
static MEMORY: Mutex<Option<HashMap<String, Vec<u8>>>> = Mutex::new(None);

fn dir() -> PathBuf {
    super::lang::app_data_dir().join("pictures")
}

/// Before v1.0.0 font entries kept plain PNGs here.
pub(crate) fn legacy_dir() -> PathBuf {
    super::lang::app_data_dir().join("font-pictures")
}

/// Never a path, whatever a damaged history says (a name of "/home/me/notes.txt" once deleted that file).
fn plain(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && name != "." && name != ".."
}

fn file(name: &str) -> PathBuf {
    dir().join(format!("{name}.atv"))
}

fn memory<R>(f: impl FnOnce(&mut HashMap<String, Vec<u8>>) -> R) -> R {
    let mut m = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
    f(m.get_or_insert_with(HashMap::new))
}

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

/// None when it's gone (deleted, too old, or kept in memory by an earlier run).
pub(crate) fn load(name: &str) -> Option<image::RgbaImage> {
    if !plain(name) {
        return None;
    }
    let png = memory(|m| m.get(name).cloned()).or_else(|| crate::vault::read(&file(name)).ok()).or_else(|| migrate(name))?;
    image::load_from_memory(&png).ok().map(|i| i.into_rgba8())
}

/// A pre-v1.0.0 plain picture: sealed and moved with a key, just read without one.
fn migrate(name: &str) -> Option<Vec<u8>> {
    let old = legacy_dir().join(name);
    let png = std::fs::read(&old).ok()?;
    if crate::vault::key().is_some() && crate::vault::write(&file(name), &png).is_ok() {
        let _ = std::fs::remove_file(&old);
    }
    Some(png)
}

pub(crate) fn remove(name: &str) {
    if !plain(name) {
        return;
    }
    memory(|m| m.remove(name));
    let _ = std::fs::remove_file(file(name));
    let _ = std::fs::remove_file(legacy_dir().join(name));
}

pub(crate) fn clear() {
    memory(HashMap::clear);
    let _ = std::fs::remove_dir_all(dir());
    let _ = std::fs::remove_dir_all(legacy_dir());
}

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

/// `used` is (name, entry time, bytes), newest first. Drops the too-old, then the oldest past MAX_BYTES.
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

pub(crate) fn size(name: &str) -> u64 {
    if !plain(name) {
        return 0;
    }
    memory(|m| m.get(name).map(|v| v.len() as u64))
        .or_else(|| std::fs::metadata(file(name)).ok().map(|m| m.len()))
        .or_else(|| std::fs::metadata(legacy_dir().join(name)).ok().map(|m| m.len()))
        .unwrap_or(0)
}

/// Left behind by a crash or an entry deleted while the history couldn't be saved.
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
        // c tips the total over 100 MB, d is over 30 days old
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

    #[test]
    fn a_picture_name_that_is_a_path_no_longer_deletes_that_file() {
        let victim = std::env::temp_dir().join(format!("archtoys-not-a-picture-{}", std::process::id()));
        std::fs::write(&victim, "the user's own file").unwrap();
        let name = victim.to_string_lossy().to_string();
        remove(&name);
        assert!(load(&name).is_none());
        assert_eq!(size(&name), 0);
        for name in ["..", ".", "", "../text-history.atv"] {
            remove(name);
            assert!(load(name).is_none());
        }
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "the user's own file");
        std::fs::remove_file(&victim).ok();
    }
}
