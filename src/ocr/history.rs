//! Text Extractor's history of the last 500 extractions, encrypted in `text-history.atv` (vault.rs).
//! Without a key it stays in memory, and a sealed history this run can't open is never written over.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub(crate) const MAX: usize = 500;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub(crate) struct Entry {
    pub text: String,
    /// "English"
    pub language: String,
    /// Tesseract's confidence, 0-100
    pub sure: u8,
    /// the text's height on screen, in pixels
    pub size: u32,
    pub words: u32,
    /// Unix seconds
    pub time: u64,
    pub font: Option<FontFind>,
    /// pictures.rs name, "" once it's gone
    pub picture: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub(crate) struct FontFind {
    pub picture: String,
    /// kept so Search again can compare the words again
    pub boxes: Vec<(f32, f32, f32, f32)>,
    pub words: Vec<String>,
    /// surest first; empty while it searches or when nothing matched
    pub guesses: Vec<FontGuess>,
    pub done: bool,
    pub text_color: [u8; 3],
    pub background: [u8; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub(crate) struct FontGuess {
    pub family: String,
    pub bold: bool,
    pub sure: u8,
    /// kept to draw the name and the sample again
    pub file: String,
    pub local: bool,
    pub designer: String,
    /// 0 OFL, 1 Apache, 2 UFL (Google Fonts)
    pub licence: u8,
    /// 0 sans serif, 1 serif, 2 display, 3 handwriting, 4 monospace, 9 unknown (a local font)
    pub category: u8,
}

fn plain_path() -> PathBuf {
    super::lang::app_data_dir().join("text-history.json")
}

fn sealed_path() -> PathBuf {
    super::lang::app_data_dir().join("text-history.atv")
}

/// False when a sealed history exists that this run can't open.
static WRITABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub(crate) fn load() -> Vec<Entry> {
    let (entries, writable) = load_from(&sealed_path(), &plain_path(), crate::vault::key());
    WRITABLE.store(writable, std::sync::atomic::Ordering::Relaxed);
    entries
}

fn load_from(sealed: &std::path::Path, plain: &std::path::Path, key: Option<&[u8; 32]>) -> (Vec<Entry>, bool) {
    let parse = |data: &[u8]| {
        let mut entries: Vec<Entry> = serde_json::from_slice(data).unwrap_or_default();
        entries.truncate(MAX);
        entries
    };
    if sealed.exists() {
        let opened = key.ok_or("no key".to_string()).and_then(|k| {
            let data = std::fs::read(sealed).map_err(|e| e.to_string())?;
            crate::vault::open(k, &data)
        });
        match opened {
            Ok(data) => (parse(&data), true),
            Err(err) => {
                eprintln!("text history: the saved history doesn't open now ({err}), so it's left as it is");
                (vec![], false)
            }
        }
    } else {
        (std::fs::read(plain).map(|d| parse(&d)).unwrap_or_default(), true)
    }
}

pub(crate) fn save(entries: &[Entry]) {
    if !WRITABLE.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Some(key) = crate::vault::key() else { return };
    if let Err(err) = save_to(&sealed_path(), &plain_path(), key, entries) {
        eprintln!("text history: couldn't save it: {err}");
    }
}

fn save_to(sealed: &std::path::Path, plain: &std::path::Path, key: &[u8; 32], entries: &[Entry]) -> Result<(), String> {
    let data = serde_json::to_vec(entries).map_err(|e| e.to_string())?;
    crate::vault::write_with(key, sealed, &data)?;
    match std::fs::remove_file(plain) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("the old plain history stays: {e}")),
        _ => Ok(()),
    }
}

pub(crate) fn push(entries: &mut Vec<Entry>, entry: Entry) {
    entries.insert(0, entry);
    entries.truncate(MAX);
}

static TWELVE_HOURS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The locale's time format (KDE's Region settings), or GNOME's own clock setting.
/// Call it first thing in main: setlocale isn't safe once threads run.
pub(crate) fn init_clock() {
    #[cfg(target_env = "gnu")]
    {
        extern "C" {
            fn setlocale(category: i32, locale: *const std::ffi::c_char) -> *mut std::ffi::c_char;
            fn nl_langinfo(item: i32) -> *const std::ffi::c_char;
        }
        const LC_TIME: i32 = 2;
        const T_FMT: i32 = 0x2002A;
        // SAFETY: called before any other thread exists; the strings are glibc's own, read at once.
        let format = unsafe {
            setlocale(LC_TIME, c"".as_ptr());
            let p = nl_langinfo(T_FMT);
            if p.is_null() {
                String::new()
            } else {
                std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        };
        TWELVE_HOURS.store(twelve_hour_format(&format), std::sync::atomic::Ordering::Relaxed);
    }
    if std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_uppercase().contains("GNOME")) {
        std::thread::spawn(|| {
            let out = std::process::Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "clock-format"]).output();
            if let Some(out) = out.ok().filter(|o| o.status.success()) {
                let value = String::from_utf8_lossy(&out.stdout);
                TWELVE_HOURS.store(value.contains("12h"), std::sync::atomic::Ordering::Relaxed);
            }
        });
    }
}

fn twelve_hour_format(format: &str) -> bool {
    ["%r", "%I", "%l", "%p", "%P"].iter().any(|f| format.contains(f))
}

fn clock(hh: u32, mm: u32) -> String {
    clock_as(hh, mm, TWELVE_HOURS.load(std::sync::atomic::Ordering::Relaxed))
}

fn clock_as(hh: u32, mm: u32, twelve: bool) -> String {
    if twelve {
        let h = if hh.is_multiple_of(12) { 12 } else { hh % 12 };
        format!("{h}:{mm:02} {}", if hh < 12 { "AM" } else { "PM" })
    } else {
        format!("{hh}:{mm:02}")
    }
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// (year, month 1-12, day, hour, minute) in local time.
fn local_parts(unix: u64) -> (i64, u32, u32, u32, u32) {
    #[cfg(target_env = "gnu")]
    {
        // glibc's struct tm on 64-bit Linux
        #[repr(C)]
        struct Tm {
            sec: i32,
            min: i32,
            hour: i32,
            mday: i32,
            mon: i32,
            year: i32,
            wday: i32,
            yday: i32,
            isdst: i32,
            gmtoff: i64,
            zone: *const std::ffi::c_char,
        }
        extern "C" {
            fn localtime_r(time: *const i64, result: *mut Tm) -> *mut Tm;
        }
        let t = unix as i64;
        let mut tm =
            Tm { sec: 0, min: 0, hour: 0, mday: 0, mon: 0, year: 0, wday: 0, yday: 0, isdst: 0, gmtoff: 0, zone: std::ptr::null() };
        // SAFETY: both pointers are valid for the call; localtime_r only writes `tm`.
        if !unsafe { localtime_r(&t, &mut tm) }.is_null() {
            return (tm.year as i64 + 1900, tm.mon as u32 + 1, tm.mday as u32, tm.hour as u32, tm.min as u32);
        }
    }
    utc_parts(unix)
}

/// Howard Hinnant's days-to-civil.
fn utc_parts(unix: u64) -> (i64, u32, u32, u32, u32) {
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, (secs / 3600) as u32, ((secs % 3600) / 60) as u32)
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// QRunner's (v1.3.0 mockup 02), always with the time: "Today, 9:41", "Yesterday, 19:48",
/// "Mon 22 Dec, 17:15", or "Mon 22 Dec 2025, 17:15" in another year.
pub(crate) fn when_with_time(time: u64, now: u64) -> String {
    with_time_from(local_parts(time), local_parts(now), local_parts(now.saturating_sub(86_400)))
}

fn with_time_from(t: (i64, u32, u32, u32, u32), today: (i64, u32, u32, u32, u32), yesterday: (i64, u32, u32, u32, u32)) -> String {
    let (y, m, d, hh, mm) = t;
    let day = if (y, m, d) == (today.0, today.1, today.2) {
        "Today".to_string()
    } else if (y, m, d) == (yesterday.0, yesterday.1, yesterday.2) {
        "Yesterday".to_string()
    } else {
        // the weekday from the days since 1970-01-01, a Thursday (Howard Hinnant's days_from_civil)
        let (yy, mo) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
        let era = yy.div_euclid(400);
        let doe = yy - era * 400;
        let days = era * 146_097 + doe * 365 + doe / 4 - doe / 100 + i64::from((153 * mo + 2) / 5 + d - 1) - 719_468;
        let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][days.rem_euclid(7) as usize];
        let month = MONTHS[(m - 1) as usize];
        if y == today.0 {
            format!("{weekday} {d} {month}")
        } else {
            format!("{weekday} {d} {month} {y}")
        }
    };
    format!("{day}, {}", clock(hh, mm))
}

/// "Today 9:41", "Yesterday", "3 Nov", or "3 Nov 2025" in another year.
pub(crate) fn when_label(time: u64, now: u64) -> String {
    label_from(local_parts(time), local_parts(now), local_parts(now.saturating_sub(86_400)))
}

fn label_from(t: (i64, u32, u32, u32, u32), today: (i64, u32, u32, u32, u32), yesterday: (i64, u32, u32, u32, u32)) -> String {
    let (y, m, d, hh, mm) = t;
    if (y, m, d) == (today.0, today.1, today.2) {
        format!("Today {}", clock(hh, mm))
    } else if (y, m, d) == (yesterday.0, yesterday.1, yesterday.2) {
        "Yesterday".to_string()
    } else if y == today.0 {
        format!("{d} {}", MONTHS[(m - 1) as usize])
    } else {
        format!("{d} {} {y}", MONTHS[(m - 1) as usize])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qrunner_dates_have_their_weekday_and_time() {
        let today = (2026, 12, 27, 0, 0);
        let yesterday = (2026, 12, 26, 0, 0);
        let at = |t| with_time_from(t, today, yesterday).replace(" PM", "").replace(" AM", "");
        assert!(at((2026, 12, 27, 14, 32)).starts_with("Today, "));
        assert!(at((2026, 12, 26, 19, 48)).starts_with("Yesterday, "));
        assert!(at((2026, 12, 22, 17, 15)).starts_with("Tue 22 Dec, "));
        assert!(at((2026, 3, 1, 9, 5)).starts_with("Sun 1 Mar, "));
        assert!(at((2025, 12, 22, 17, 15)).starts_with("Mon 22 Dec 2025, "));
        assert!(at((1970, 1, 1, 0, 0)).starts_with("Thu 1 Jan 1970, "));
    }

    #[test]
    fn times_follow_the_system_clock() {
        assert_eq!(clock_as(14, 20, false), "14:20");
        assert_eq!(clock_as(14, 20, true), "2:20 PM");
        assert_eq!(clock_as(0, 5, true), "12:05 AM");
        assert_eq!(clock_as(12, 0, true), "12:00 PM");
        // en_US says "%r", en_GB "%T", de_DE "%T", the C locale "%H:%M:%S"
        assert!(twelve_hour_format("%r") && twelve_hour_format("%I:%M:%S %p"));
        assert!(!twelve_hour_format("%T") && !twelve_hour_format("%H:%M:%S"));
    }

    #[test]
    fn the_history_is_sealed_and_the_plain_one_goes() {
        let dir = std::env::temp_dir().join(format!("archtoys-vault-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (sealed, plain) = (dir.join("text-history.atv"), dir.join("text-history.json"));
        let key = crate::vault::random::<32>().unwrap();
        std::fs::write(&plain, r#"[{"text": "from v0.9", "words": 2}]"#).unwrap();
        let (entries, writable) = load_from(&sealed, &plain, Some(&key));
        assert_eq!(entries[0].text, "from v0.9");
        assert!(writable);
        save_to(&sealed, &plain, &key, &entries).unwrap();
        assert!(!plain.exists());
        let bytes = std::fs::read(&sealed).unwrap();
        assert!(!bytes.windows(4).any(|w| w == b"v0.9"));
        assert_eq!(load_from(&sealed, &plain, Some(&key)).0, entries);
        // a locked keyring or a wrong key: nothing shown, never written over
        assert_eq!(load_from(&sealed, &plain, None), (vec![], false));
        assert_eq!(load_from(&sealed, &plain, Some(&crate::vault::random::<32>().unwrap())), (vec![], false));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn keeps_the_last_500_newest_first() {
        let mut entries = Vec::new();
        for i in 0..520 {
            push(&mut entries, Entry { text: format!("text {i}"), ..Default::default() });
        }
        assert_eq!(entries.len(), MAX);
        assert_eq!(entries[0].text, "text 519");
        assert_eq!(entries[MAX - 1].text, "text 20");
    }

    #[test]
    fn old_or_damaged_files_still_load() {
        let partial: Vec<Entry> = serde_json::from_str(r#"[{"text":"hi"}]"#).unwrap();
        assert_eq!(partial[0].text, "hi");
        assert_eq!(partial[0].language, "");
        assert!(serde_json::from_str::<Vec<Entry>>("not json").is_err()); // load() then starts empty
    }

    #[test]
    fn utc_dates_are_right() {
        assert_eq!(utc_parts(0), (1970, 1, 1, 0, 0));
        assert_eq!(utc_parts(1_793_867_000), (2026, 11, 5, 8, 23)); // 2026-11-05 08:23:20 UTC
        assert_eq!(utc_parts(951_782_400), (2000, 2, 29, 0, 0)); // a leap day
    }

    #[test]
    fn labels_read_well() {
        let today = (2026, 11, 5, 12, 0);
        let yesterday = (2026, 11, 4, 12, 0);
        assert_eq!(label_from((2026, 11, 5, 9, 41), today, yesterday), "Today 9:41");
        assert_eq!(label_from((2026, 11, 4, 18, 5), today, yesterday), "Yesterday");
        assert_eq!(label_from((2026, 11, 3, 8, 0), today, yesterday), "3 Nov");
        assert_eq!(label_from((2025, 12, 31, 8, 0), today, yesterday), "31 Dec 2025");
    }
}

#[cfg(test)]
mod hunt_tests {
    #[test]
    fn a_broken_history_file_never_panics() {
        for data in crate::hunt::files() {
            let _ = serde_json::from_slice::<Vec<super::Entry>>(&data);
        }
        for text in crate::hunt::texts() {
            let json = format!("[{{\"text\": {}, \"time\": -1}}]", serde_json::Value::String(text.clone()));
            let _ = serde_json::from_str::<Vec<super::Entry>>(&json);
            let _ = serde_json::from_str::<Vec<super::Entry>>(&text);
        }
        for t in [0, 1, u64::MAX, u64::MAX / 2] {
            let _ = (super::when_label(t, 0), super::when_label(0, t), super::when_label(t, t));
        }
    }
}
