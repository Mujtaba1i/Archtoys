//! QRunner: reads QR codes and barcodes on the screen, and makes QR codes (v1.3.0 mockups).
//! Nothing of it runs at start: its history is read when its page opens or a scan finds a code,
//! and ha.mr is asked only when a code is made.
pub mod frozen;
pub mod hamr;
pub mod history;
pub mod qr;
pub mod scan;

use crate::{AppWindow, QRunner, QrEntry};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

const WEEK: u64 = 7 * 24 * 3600;
/// ha.mr didn't answer: a normal QR, and the next code asks again, not sooner than this
const RETRY: u64 = 60;

/// What the config keeps for QRunner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Color Picker, Text Extractor and Screen Ruler show the codes in their frozen screen
    pub frozen: bool,
    pub hamr: bool,
    pub https: bool,
    pub emoji: bool,
    /// the least error correction, 0 L to 3 H
    pub level: i32,
    pub keep_scanned: bool,
    pub keep_created: bool,
    /// when ha.mr last answered (seconds): trusted for a week, across restarts
    pub hamr_ok_at: u64,
    /// Home's New tag: when this version first ran, and whether QRunner was used
    pub first_seen: u64,
    pub used: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            frozen: true,
            hamr: true,
            https: true,
            emoji: false,
            level: 1,
            keep_scanned: true,
            keep_created: true,
            hamr_ok_at: 0,
            first_seen: 0,
            used: false,
        }
    }
}

/// The code on the Create tab.
struct Current {
    code: qr::Code,
    made: history::Made,
    short: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Check {
    Idle,
    Running,
    FailedAt(u64),
}

thread_local! {
    static SETTINGS: RefCell<Settings> = RefCell::new(Settings::default());
    static UI: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
    static PERSIST: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    static HISTORY: RefCell<Option<history::History>> = const { RefCell::new(None) };
    static CURRENT: RefCell<Option<Current>> = const { RefCell::new(None) };
    static CHECK: Cell<Check> = const { Cell::new(Check::Idle) };
    /// the history rows shown (after the search): their places in the list
    static SHOWN: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static THUMBS: RefCell<HashMap<String, Image>> = RefCell::new(HashMap::new());
}

pub fn settings() -> Settings {
    SETTINGS.with(|s| s.borrow().clone())
}

pub fn set_settings(mut s: Settings) {
    s.level = s.level.clamp(0, 3);
    if s.first_seen == 0 {
        s.first_seen = now();
    }
    SETTINGS.with(|c| *c.borrow_mut() = s);
}

fn now() -> u64 {
    crate::ocr::history::now()
}

fn persist() {
    PERSIST.with(|p| {
        if let Some(save) = p.borrow().as_ref() {
            save();
        }
    });
}

fn app() -> Option<AppWindow> {
    UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade()))
}

fn with_history<R>(f: impl FnOnce(&mut history::History) -> R) -> R {
    HISTORY.with(|h| f(h.borrow_mut().get_or_insert_with(history::load)))
}

/// The first use ends Home's New tag.
fn used() {
    if !settings().used {
        SETTINGS.with(|s| s.borrow_mut().used = true);
        if let Some(ui) = app() {
            ui.global::<QRunner>().set_is_new(false);
        }
        persist();
    }
}

pub(crate) fn install(ui: &AppWindow, persist: impl Fn() + 'static) {
    UI.with(|u| *u.borrow_mut() = Some(ui.as_weak()));
    PERSIST.with(|p| *p.borrow_mut() = Some(Box::new(persist)));
    let s = settings();
    let g = ui.global::<QRunner>();
    g.set_is_new(!s.used && now().saturating_sub(s.first_seen) < WEEK);
    show_settings(&g, &s);

    g.on_edited(|_| make_code());
    g.on_remove_tracking(|| {
        let Some(ui) = app() else { return };
        let g = ui.global::<QRunner>();
        let text = g.get_text().trim().to_string();
        if let Ok(url) = hamr::check(&hamr::expand(&text).unwrap_or(text)) {
            g.set_text(hamr::without_query(&url).into());
            make_code();
        }
    });
    g.on_set_https(|on| change(|s| s.https = on));
    g.on_set_emoji(|on| change(|s| s.emoji = on));
    g.on_set_level(|l| change(|s| s.level = l));
    g.on_settings_changed(|| {
        let Some(ui) = app() else { return };
        let g = ui.global::<QRunner>();
        change(|s| {
            s.frozen = g.get_frozen();
            s.hamr = g.get_hamr_on();
            s.https = g.get_https();
            s.keep_scanned = g.get_keep_scanned();
            s.keep_created = g.get_keep_created();
        });
    });
    g.on_copy_image(|| {
        with_current(|c| {
            let (rgba, size) = c.code.rgba(10, qr::BORDER);
            crate::ui_state::copy_image_async(rgba, size as u32, size as u32);
        });
        remember_current();
    });
    g.on_copy_short(|| {
        with_current(|c| {
            if let Some(link) = &c.short {
                crate::ui_state::copy_text_async(link.clone());
            }
        });
        remember_current();
    });
    g.on_save_png(|| {
        let Some(data) = with_current(|c| c.code.png().ok()).flatten() else { return };
        save_as("qr-code.png", data);
        remember_current();
    });
    g.on_save_svg(|| {
        let Some(svg) = with_current(|c| c.code.svg()) else { return };
        save_as("qr-code.svg", svg.into_bytes());
        remember_current();
    });
    g.on_scan(|| {
        used();
        if let Some(ui) = app() {
            frozen::start(&ui);
        }
    });

    g.on_copy_leads_to(|| {
        if let Some(ui) = app() {
            crate::ui_state::copy_text_async(ui.global::<QRunner>().get_leads_to().to_string());
        }
    });
    g.on_open_leads_to(|| {
        if let Some(ui) = app() {
            open(&ui.global::<QRunner>().get_leads_to());
        }
    });
    g.on_searched(|_| show_history());
    g.on_show(|i| {
        let Some(text) = row(i, |m| Some(m.text.clone()), |s| (!s.kind.starts_with("Barcode")).then(|| s.text.clone())) else { return };
        // a ha.mr code goes back in as the link it leads to
        let text = hamr::expand(&text).unwrap_or(text);
        let Some(ui) = app() else { return };
        let g = ui.global::<QRunner>();
        g.set_text(text.into());
        g.set_tab(0);
        make_code();
    });
    g.on_open(|i| {
        if let Some(text) = row(i, |m| Some(m.text.clone()), |s| Some(full(&s.text))) {
            open(&text);
        }
    });
    g.on_copy(|i| {
        if let Some(text) = row(i, |m| Some(m.text.clone()), |s| Some(full(&s.text))) {
            crate::ui_state::copy_text_async(text);
        }
    });
    g.on_save(|i| {
        let Some(inside) = row(i, |m| Some(m.inside.clone()), |s| Some(s.text.clone())) else { return };
        if let Ok(png) = qr::make(&inside, settings().level as usize).and_then(|c| c.png()) {
            save_as("qr-code.png", png);
        }
    });
    g.on_delete(|i| {
        let Some(at) = SHOWN.with(|s| s.borrow().get(i as usize).copied()) else { return };
        let scanned = app().is_some_and(|ui| ui.global::<QRunner>().get_list() == 1);
        with_history(|h| {
            if scanned && at < h.seen.len() {
                h.seen.remove(at);
            } else if !scanned && at < h.made.len() {
                h.made.remove(at);
            }
            history::save(h);
        });
        show_history();
    });
    g.on_clear(|| {
        let scanned = app().is_some_and(|ui| ui.global::<QRunner>().get_list() == 1);
        with_history(|h| {
            if scanned {
                h.seen.clear();
            } else {
                h.made.clear();
            }
            history::save(h);
        });
        show_history();
    });
}

fn show_settings(g: &QRunner, s: &Settings) {
    g.set_https(s.https);
    g.set_emoji(s.emoji);
    g.set_level(s.level);
    g.set_frozen(s.frozen);
    g.set_hamr_on(s.hamr);
    g.set_keep_scanned(s.keep_scanned);
    g.set_keep_created(s.keep_created);
}

/// A setting changed: keep it, show it, and make the code again.
fn change(f: impl FnOnce(&mut Settings)) {
    SETTINGS.with(|s| f(&mut s.borrow_mut()));
    if let Some(ui) = app() {
        show_settings(&ui.global::<QRunner>(), &settings());
    }
    persist();
    make_code();
}

/// QRunner's page opened: its history is read now, not at start.
pub(crate) fn page_shown() {
    used();
    show_history();
}

fn with_current<R>(f: impl FnOnce(&Current) -> R) -> Option<R> {
    CURRENT.with(|c| c.borrow().as_ref().map(f))
}

/// A code copied or saved goes in Created.
fn remember_current() {
    used();
    if !settings().keep_created {
        return;
    }
    let Some(made) = with_current(|c| c.made.clone()) else { return };
    with_history(|h| {
        h.add_made(history::Made { at: now(), ..made });
        history::save(h);
    });
    show_history();
}

/// Text with a scheme, or a bare "example.com/x": a link. "hello" alone isn't one.
fn as_link(text: &str) -> Option<url::Url> {
    if text.chars().any(char::is_whitespace) {
        return None;
    }
    let url = hamr::check(text).ok()?;
    let lower = text.to_lowercase();
    let schemed = lower.starts_with("http://") || lower.starts_with("https://");
    let dotted = url.host_str().is_some_and(|h| {
        h.rsplit('.').next().is_some_and(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphabetic())) && h.contains('.')
    });
    (schemed || dotted).then_some(url)
}

/// Makes the Create tab's code from its text and the settings.
fn make_code() {
    let Some(ui) = app() else { return };
    let g = ui.global::<QRunner>();
    let text = g.get_text().trim().to_string();
    let s = settings();
    let level = s.level as usize;
    // a ha.mr link (HA.MR or ha.mr) is shortened from the link it leads to, never shortened
    // again: one that doesn't decode makes a normal QR as it is
    let expanded = hamr::expand(&text);
    let undecoded = expanded.is_none() && hamr::check(&text).is_ok_and(|u| u.host_str().is_some_and(|h| h == "ha.mr" || h == "www.ha.mr"));
    g.set_leads_to(expanded.clone().unwrap_or_default().into());
    let source = expanded.unwrap_or_else(|| text.clone());
    let link = if undecoded { None } else { as_link(&source) };
    g.set_tracking(link.as_ref().is_some_and(hamr::tracking));

    let mut short = None;
    let mut status = String::new();
    if let (Some(_), true) = (&link, s.hamr) {
        if now().saturating_sub(s.hamr_ok_at) < WEEK {
            match hamr::shorten(&source, s.https, s.emoji) {
                Ok(sh) => short = Some(sh),
                Err(_) => status = "ha.mr can't shorten this link, made a normal QR".into(),
            }
        } else {
            match CHECK.get() {
                Check::FailedAt(at) if now().saturating_sub(at) < RETRY => status = "ha.mr isn't reachable, made a normal QR".into(),
                Check::Running => status = "Asking ha.mr".into(),
                _ => {
                    check_hamr();
                    status = "Asking ha.mr".into();
                }
            }
        }
    }

    let normal = (!text.is_empty()).then(|| qr::make(&text, level));
    let made = match (&short, normal) {
        (_, None) => None,
        (Some(sh), Some(normal)) => match qr::make(&sh.qr, level) {
            Ok(code) => {
                status = match normal {
                    Ok(n) if n.width > code.width => format!("Shortened with ha.mr: {} squares wide instead of {}", code.width, n.width),
                    _ => format!("Shortened with ha.mr, {} squares wide", code.width),
                };
                Some((code, sh.qr.clone(), true))
            }
            // even shortened it doesn't fit
            Err(_) => {
                status = "Too long for a QR code".into();
                None
            }
        },
        (None, Some(Ok(code))) => {
            if status.is_empty() {
                status = if link.is_some() {
                    format!("A normal QR, {} squares wide", code.width)
                } else {
                    format!("{} squares wide", code.width)
                };
            }
            let inside = text.clone();
            Some((code, inside, false))
        }
        (None, Some(Err(_))) => {
            status = "Too long for a QR code".into();
            None
        }
    };

    g.set_status(status.into());
    g.set_shortened(made.as_ref().is_some_and(|m| m.2));
    match &short {
        Some(sh) if made.is_some() => {
            g.set_short_link(sh.link.clone().into());
            g.set_saved(if sh.percent > 0 { format!("{}% shorter than the link", sh.percent) } else { String::new() }.into());
        }
        _ => {
            g.set_short_link("".into());
            g.set_saved("".into());
        }
    }
    match made {
        Some((code, inside, hamr)) => {
            g.set_code(picture(&code, 10, 0));
            g.set_has_code(true);
            let link = short.as_ref().map(|sh| sh.link.clone());
            CURRENT.with(|c| *c.borrow_mut() = Some(Current { code, made: history::Made { text, inside, hamr, at: 0 }, short: link }));
        }
        None => {
            g.set_has_code(false);
            CURRENT.with(|c| *c.borrow_mut() = None);
        }
    }
}

/// One HEAD request to ha.mr. Also `archtoys --check-hamr`, for the CI network test (issue #98).
pub(crate) fn hamr_answers() -> bool {
    std::process::Command::new("curl")
        .args(["-sS", "-o", "/dev/null", "-I", "--max-time", "6", "https://ha.mr"])
        .status()
        .is_ok_and(|s| s.success())
}

/// Is ha.mr there? One HEAD request, on its own thread. Its answer remakes the code.
fn check_hamr() {
    CHECK.set(Check::Running);
    let weak = UI.with(|u| u.borrow().clone());
    std::thread::spawn(move || {
        let ok = hamr_answers();
        if let Some(weak) = weak {
            let _ = weak.upgrade_in_event_loop(move |_| {
                if ok {
                    CHECK.set(Check::Idle);
                    SETTINGS.with(|s| s.borrow_mut().hamr_ok_at = now());
                    persist();
                } else {
                    eprintln!("qrunner: ha.mr didn't answer, the code is a normal QR");
                    CHECK.set(Check::FailedAt(now()));
                }
                make_code();
            });
        }
    });
}

/// A QR code as a picture, `scale` pixels a square.
fn picture(code: &qr::Code, scale: usize, border: usize) -> Image {
    let (rgba, size) = code.rgba(scale, border);
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(size as u32, size as u32);
    buffer.make_mut_bytes().copy_from_slice(&rgba);
    Image::from_rgba8(buffer)
}

/// Only http and https: a code can hold any text, and "Open" must never run a program.
pub(crate) fn open(text: &str) {
    if !scan::is_link(text) {
        return;
    }
    let mut command = crate::launch::outside_command("xdg-open");
    command.arg(opened(text));
    if let Err(err) = crate::launch::spawn_and_reap(command) {
        eprintln!("qrunner: couldn't open the link: {err}");
    }
}

/// What `open` hands the browser: ha.mr's codes say "HTTPS://HA.MR/…", the parsed link has its
/// scheme and site in lower case, which every desktop's handler matches (the path is kept as it is).
fn opened(text: &str) -> String {
    url::Url::parse(text.trim()).map_or_else(|_| text.trim().to_string(), String::from)
}

/// A scanned code's text as shown, opened and copied: a ha.mr link becomes the link it leads to
/// (v1.3.2), what can't be read back stays as it is.
fn full(text: &str) -> String {
    hamr::expand(text).unwrap_or_else(|| text.to_string())
}

/// The history row `i` as shown: `made` on Created, `seen` on Scanned.
fn row<R>(i: i32, made: impl FnOnce(&history::Made) -> Option<R>, seen: impl FnOnce(&history::Seen) -> Option<R>) -> Option<R> {
    let at = SHOWN.with(|s| s.borrow().get(i as usize).copied())?;
    let scanned = app()?.global::<QRunner>().get_list() == 1;
    with_history(|h| if scanned { h.seen.get(at).and_then(seen) } else { h.made.get(at).and_then(made) })
}

/// Fills the History tab: the list picked, filtered by the search.
fn show_history() {
    let Some(ui) = app() else { return };
    let g = ui.global::<QRunner>();
    let search = g.get_search().to_string();
    let scanned = g.get_list() == 1;
    let t = now();
    let (rows, shown, made_n, seen_n) = with_history(|h| {
        // scanned ha.mr codes are shown, and searched, as the links they lead to
        let seen: Vec<String> = if scanned { h.seen.iter().map(|s| full(&s.text)).collect() } else { Vec::new() };
        let shown = if scanned {
            history::matching(seen.iter().map(String::as_str), &search)
        } else {
            history::matching(h.made.iter().map(|m| m.text.as_str()), &search)
        };
        let rows: Vec<QrEntry> = shown
            .iter()
            .map(|&i| {
                if scanned {
                    let s = &h.seen[i];
                    let is_qr = !s.kind.starts_with("Barcode");
                    let text = &seen[i];
                    QrEntry {
                        text: text.clone().into(),
                        meta: format!("{}, found in {}, {}", s.kind, s.from, crate::ocr::history::when_with_time(s.at, t)).into(),
                        tag: if *text != s.text { "ha.mr" } else { "" }.into(),
                        picture: if is_qr { thumb(&s.text) } else { Image::default() },
                        is_qr,
                        can_open: scan::is_link(text),
                    }
                } else {
                    let m = &h.made[i];
                    QrEntry {
                        text: m.text.clone().into(),
                        meta: format!("Made {}", crate::ocr::history::when_with_time(m.at, t)).into(),
                        tag: if m.hamr { "ha.mr" } else { "Normal" }.into(),
                        picture: thumb(&m.inside),
                        is_qr: true,
                        can_open: scan::is_link(&m.text),
                    }
                }
            })
            .collect();
        (rows, shown, h.made.len(), h.seen.len())
    });
    SHOWN.with(|s| *s.borrow_mut() = shown);
    g.set_entries(Rc::new(VecModel::from(rows)).into());
    g.set_created_count(made_n as i32);
    g.set_scanned_count(seen_n as i32);
}

/// A row's small code. Kept: making 500 of them again at each search key or scan stalls the UI.
fn thumb(text: &str) -> Image {
    THUMBS.with(|t| {
        let mut t = t.borrow_mut();
        if let Some(image) = t.get(text) {
            return image.clone();
        }
        // the deleted rows' pictures go now and then
        if t.len() > 2 * history::MAX {
            t.clear();
        }
        let image = qr::make(text, 0).map(|c| picture(&c, 2, 0)).unwrap_or_default();
        t.insert(text.to_string(), image.clone());
        image
    })
}

/// The desktop's own save dialog (the FileChooser portal), then the file, on another thread.
fn save_as(name: &'static str, data: Vec<u8>) {
    std::thread::spawn(move || {
        use zbus::zvariant::Value;
        let pick = || -> Result<Option<std::path::PathBuf>, String> {
            let conn = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
            let token = crate::portal::new_token("archtoys_save");
            let mut options = crate::portal::options(&token);
            options.insert("current_name", Value::from(name));
            options.insert("modal", Value::from(true));
            match crate::portal::call(&conn, "org.freedesktop.portal.FileChooser", "SaveFile", &("", "Save the QR code", options), &token)?
            {
                crate::portal::Outcome::Success(results) => {
                    let uris: Vec<String> = results.get("uris").and_then(|v| <Vec<String>>::try_from(v.clone()).ok()).unwrap_or_default();
                    Ok(uris.first().and_then(|u| crate::portal::file_uri_to_path(u)))
                }
                crate::portal::Outcome::Cancelled => Ok(None),
            }
        };
        match pick() {
            Ok(Some(path)) => {
                if let Err(err) = std::fs::write(&path, data) {
                    eprintln!("qrunner: couldn't save {}: {err}", path.display());
                }
            }
            Ok(None) => {}
            Err(err) => eprintln!("qrunner: the save dialog didn't open: {err}"),
        }
    });
}

/// A frozen screen found codes: they go in Scanned (if kept).
pub(crate) fn remember_scanned(found: &[scan::Found], from: &str) {
    if found.is_empty() || !settings().keep_scanned {
        return;
    }
    let t = now();
    with_history(|h| {
        for f in found.iter().rev() {
            h.add_seen(history::Seen { text: f.text.clone(), kind: f.kind.clone(), from: from.to_string(), at: t });
        }
        history::save(h);
    });
    show_history();
}

/// `archtoys --qr-speed` (bench.sh): making codes, and reading a 1920 x 1080 screen with codes
/// and without (every frozen screen is read, so a screen without codes matters most).
pub fn speed_report() -> Vec<(String, f64)> {
    use std::time::Instant;
    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1e3;
    let mut lines = Vec::new();
    let link = "https://www.example.com/blog/2026/12/a-long-article-about-qr-codes?ref=home";
    let start = Instant::now();
    std::hint::black_box(hamr::shorten(link, true, false).ok());
    lines.push(("the first ha.mr link (reads its data)".into(), ms(start)));
    let start = Instant::now();
    for i in 0..100 {
        let short = hamr::shorten(&format!("{link}&n={i}"), true, false).map(|s| s.qr).unwrap_or_default();
        std::hint::black_box(qr::make(&short, 1).ok());
    }
    lines.push(("a code from a link with ha.mr (average of 100)".into(), ms(start) / 100.0));
    let (w, h) = (1920usize, 1080usize);
    // a light page with 6 codes, 5 pixels a module
    let mut rgba = vec![235u8; w * h * 4];
    for i in 0..6 {
        let Ok(code) = qr::make(&format!("https://example.com/page/{i}"), 1) else { continue };
        let (x0, y0, s) = (100 + (i % 3) * 600, 150 + (i / 3) * 450, 5);
        for (k, dark) in code.dark.iter().enumerate() {
            let (cx, cy) = (x0 + (k % code.width) * s, y0 + (k / code.width) * s);
            for y in cy..cy + s {
                rgba[(y * w + cx) * 4..(y * w + cx + s) * 4].fill(if *dark { 20 } else { 255 });
            }
        }
    }
    let start = Instant::now();
    let found = scan::scan_screen(&rgba, w as u32, h as u32).len();
    lines.push((format!("reading a 1920 x 1080 screen with 6 codes ({found} found)"), ms(start)));
    // no codes: text-like strokes in a few colors
    let plain: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            let ink = y % 24 < 12 && (x * 7 + y / 24 * 13) % 29 < 11;
            if ink {
                [40, 40 + (x % 3 * 40) as u8, 90, 255]
            } else {
                [250, 250, 250, 255]
            }
        })
        .collect();
    let start = Instant::now();
    std::hint::black_box(scan::scan_screen(&plain, w as u32, h as u32));
    lines.push(("reading a 1920 x 1080 screen without codes".into(), ms(start)));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_open_in_lower_case_with_their_path_kept() {
        assert_eq!(opened(" HTTPS://HA.MR/9KK/TR/NJ82/S4$ "), "https://ha.mr/9KK/TR/NJ82/S4$");
        assert_eq!(opened("https://example.com/A?b=C"), "https://example.com/A?b=C");
    }

    #[test]
    fn what_counts_as_a_link() {
        assert!(as_link("https://example.com").is_some());
        assert!(as_link("example.com/menu").is_some());
        assert!(as_link("HTTP://EXAMPLE.COM").is_some());
        assert!(as_link("hello").is_none());
        assert!(as_link("Locker 14, the code is 2580").is_none());
        assert!(as_link("1.5").is_none());
        assert!(as_link("ftp://example.com").is_none());
        assert!(as_link("https://me:pw@example.com").is_none());
    }

    #[test]
    fn old_configs_get_the_defaults() {
        let s: Settings = serde_json::from_str(r#"{"hamr": false}"#).unwrap();
        assert!(!s.hamr && s.frozen && s.https && !s.emoji && s.keep_scanned && s.keep_created);
        assert_eq!(s.level, 1);
        set_settings(Settings { level: 9, ..s });
        assert_eq!(settings().level, 3);
        assert!(settings().first_seen > 0);
    }
}
