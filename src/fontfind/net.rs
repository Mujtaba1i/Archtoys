//! Font finder downloads (index and font files) with curl, with progress and Stop.
//! A temporary file becomes the real one only when its hash matches (`verify.rs`),
//! so a cut-off, changed or swapped download leaves nothing.

use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(crate) fn text(url: &str) -> Result<String, String> {
    let out =
        Command::new("curl").args(["-fsSL", "--connect-timeout", "10", "--max-time", "20"]).arg(url).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        // -S gives "curl: (22) The requested URL returned error: 403", read by rate_limited
        Err(format!("couldn't download {url} ({})", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// GitHub's API allows 60 calls an hour without an account.
pub(crate) fn rate_limited(err: &str) -> bool {
    err.contains("error: 403") || err.contains("error: 429")
}

fn size(url: &str) -> Option<u64> {
    let out = Command::new("curl").args(["-sIL", "--connect-timeout", "10", "--max-time", "15"]).arg(url).output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse().ok()))
        .next_back()
}

/// `progress` gets (bytes so far, size when known, bytes per second) about every 100 ms.
pub(crate) fn download(
    url: &str,
    dest: &Path,
    expected: &crate::verify::Expected,
    progress: &dyn Fn(u64, Option<u64>, f64),
    stop: &AtomicBool,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = dest.with_extension("part");
    let total = size(url);
    let mut child = Command::new("curl")
        .args(["-fsSL", "--connect-timeout", "10", "--max-time", "600", "-o"])
        .arg(&tmp)
        .arg(url)
        .spawn()
        .map_err(|_| "curl isn't installed".to_string())?;
    let start = Instant::now();
    loop {
        let got = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
        progress(got, total, got as f64 / start.elapsed().as_secs_f64().max(0.05));
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&tmp);
            return Err("stopped".into());
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if !status.success() {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("couldn't download {url}"));
            }
            if !expected.matches(&tmp) {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("{url} failed its check, so it was thrown away"));
            }
            return std::fs::rename(&tmp, dest).map_err(|e| e.to_string());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A github.com/google/fonts path as a download link of its newest version.
pub(crate) fn google_url(path: &str) -> String {
    format!("https://raw.githubusercontent.com/google/fonts/main/{}", path.replace('[', "%5B").replace(']', "%5D").replace(' ', "%20"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn google_font_paths_become_links() {
        assert_eq!(
            super::google_url("ofl/roboto/Roboto[wdth,wght].ttf"),
            "https://raw.githubusercontent.com/google/fonts/main/ofl/roboto/Roboto%5Bwdth,wght%5D.ttf"
        );
    }
}
