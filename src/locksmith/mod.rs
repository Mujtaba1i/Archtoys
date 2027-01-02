//! File Locksmith (v1.3.5), a Micro-toy: which of your programs use the files and folders
//! picked in the file manager (`archtoys --locksmith FILES`, which a running copy gets over
//! D-Bus), and End task. Nothing to install: Turn on adds the menus.

pub mod menus;
pub mod scan;

use crate::{AppWindow, LockRow, Locksmith, LocksmithWindow};
use scan::{Holder, Use};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// What the config keeps for File Locksmith.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub on: bool,
    /// Home's New tag: when this version first ran (seconds), and whether it was used
    pub first_seen: u64,
    pub used: bool,
}

struct Win {
    window: LocksmithWindow,
    targets: Vec<PathBuf>,
    holders: Vec<Holder>,
    /// End task was asked (PIDs), and the ones that didn't close
    ending: HashSet<i32>,
    stuck: HashSet<i32>,
    /// Done's 5 seconds, when nothing uses it
    done: Option<slint::Timer>,
    /// each second: a listed program that closed by itself leaves the list without Refresh
    watch: Option<slint::Timer>,
}

thread_local! {
    static UI: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
    static PERSIST: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
    static STATE: RefCell<Option<Settings>> = const { RefCell::new(None) };
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
}

/// Which look is the newest: an older one that ends later is dropped.
static LOOK: AtomicU64 = AtomicU64::new(0);
const WEEK: u64 = 7 * 24 * 3600;
/// How long End task waits before offering Force end, and how long Done fills.
const GRACE: Duration = Duration::from_secs(5);
const DONE: Duration = Duration::from_secs(5);
/// A program's lines: the rest is "and 12 more".
const SHOWN: usize = 5;

fn main_ui() -> Option<AppWindow> {
    UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade()))
}

fn persist() {
    if let Some(p) = PERSIST.with(|p| p.borrow().clone()) {
        p();
    }
}

fn with_state<R>(f: impl FnOnce(&mut Settings) -> R) -> R {
    STATE.with(|s| f(s.borrow_mut().get_or_insert_with(Settings::default)))
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The config's copy: the switch from the main window, the rest from here.
pub fn snapshot(ui: &AppWindow) -> Settings {
    let on = ui.global::<Locksmith>().get_on();
    with_state(|s| Settings { on, ..s.clone() })
}

pub fn apply(ui: &AppWindow, cfg: &Settings) {
    let mut cfg = cfg.clone();
    if cfg.first_seen == 0 {
        cfg.first_seen = now();
    }
    let g = ui.global::<Locksmith>();
    g.set_on(cfg.on);
    g.set_is_new(!cfg.used && now().saturating_sub(cfg.first_seen) < WEEK);
    STATE.with(|s| *s.borrow_mut() = Some(cfg));
}

pub fn install(ui: &AppWindow, persist_fn: impl Fn() + 'static) {
    UI.with(|u| *u.borrow_mut() = Some(ui.as_weak()));
    PERSIST.with(|p| *p.borrow_mut() = Some(Rc::new(persist_fn)));
    ui.global::<Locksmith>().on_toggled(toggled);
}

/// After the config is read: when it's on, write the menus again (the
/// program's path may have changed with an update or a move).
pub fn refresh_menus() {
    if main_ui().is_some_and(|ui| ui.global::<Locksmith>().get_on()) {
        std::thread::spawn(|| {
            if let Err(err) = menus::install() {
                eprintln!("file locksmith: couldn't update the file manager menus: {err}");
            }
        });
    }
}

fn toggled(on: bool) {
    let Some(ui) = main_ui() else { return };
    let g = ui.global::<Locksmith>();
    if on && crate::sandbox::flatpak_id().is_some() {
        // the sandbox has its own list of programs: yours can't be seen from in here
        crate::portal::notify(
            "File Locksmith",
            "It can't see your programs from inside the Flatpak. It works in the other ways to install Archtoys.",
        );
        g.set_on(false);
        return;
    }
    if on {
        if let Err(err) = menus::install() {
            eprintln!("file locksmith: couldn't add the right-click menu: {err}");
            crate::portal::notify("File Locksmith", &format!("It couldn't be added to the right-click menu: {err}"));
            g.set_on(false);
            return;
        }
    } else {
        menus::remove();
    }
    g.set_on(on);
    persist();
}

// ---- The window ----

/// Gives a window the main window's theme and colors (each window has its own `Skin`).
fn skin(w: &LocksmithWindow) {
    if let Some(ui) = main_ui() {
        let from = ui.global::<crate::Skin>();
        let to = w.global::<crate::Skin>();
        to.set_theme(from.get_theme());
        to.set_dark_t(from.get_dark_t());
        to.set_still(from.get_still());
        to.set_aurora(from.get_aurora());
        to.set_real_shadows(!crate::cpu_drawn());
        let weak = w.as_weak();
        crate::follow_still(move |on| weak.upgrade().map(|w| w.global::<crate::Skin>().set_still(on)).is_some());
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string_lossy().to_string())
}

/// "KINGSTON" for /run/media/sam/KINGSTON/... or /media/sam/KINGSTON/...: a drive to eject.
pub fn drive(path: &Path) -> Option<String> {
    let parts: Vec<String> = path.components().skip(1).map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    match parts.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["run", "media", _, label, ..] | ["media", _, label, ..] => Some(label.to_string()),
        _ => None,
    }
}

/// What the selection is called: "Holiday 2026", "these 3 items".
pub fn what_text(targets: &[PathBuf]) -> String {
    match targets {
        [one] => name_of(one),
        _ => format!("these {} items", targets.len()),
    }
}

/// The line under the heading: "A folder on KINGSTON, /run/media/sam/KINGSTON/Holiday 2026".
pub fn line_text(targets: &[PathBuf]) -> String {
    let on = |p: &Path| drive(p).map(|d| format!(" on {d}")).unwrap_or_default();
    match targets {
        [one] => {
            let kind = if one.is_dir() { "A folder" } else { "A file" };
            format!("{kind}{}, {}", on(one), one.display())
        }
        [first, ..] => match first.parent() {
            Some(dir) if targets.iter().all(|t| t.parent() == Some(dir)) => format!("In {}{}", dir.display(), on(first)),
            _ => String::new(),
        },
        [] => String::new(),
    }
}

/// "3 programs are using Holiday 2026"
pub fn heading_text(count: usize, targets: &[PathBuf]) -> String {
    let what = what_text(targets);
    match count {
        // only your own programs can be seen: one of the system's may still use it
        0 => format!("None of your programs are using {what}"),
        1 => format!("1 program is using {what}"),
        n => format!("{n} programs are using {what}"),
    }
}

/// Under "None of your programs are using it": what can be done now.
pub fn free_text(targets: &[PathBuf]) -> String {
    let it = if targets.len() == 1 { "it" } else { "them" };
    match targets.first().and_then(|t| drive(t)) {
        // Linux lets you move or delete what's in use, but not eject a drive the system still uses
        Some(d) => format!("You can move or delete {it}. {d} ejects now unless the system is using it."),
        None => format!("You can move or delete {it} now."),
    }
}

/// None of them is there (deleted since, or a name that isn't UTF-8): "nothing uses it" would be a guess.
fn gone(targets: &[PathBuf]) -> bool {
    targets.iter().all(|t| std::fs::symlink_metadata(t).is_err())
}

/// The heading and line when none of them is there.
fn gone_texts(targets: &[PathBuf]) -> (String, String) {
    (format!("Archtoys can't find {}", what_text(targets)), "It was moved or deleted, or its name has letters Archtoys can't read.".into())
}

/// What was checked, when nothing uses it.
pub fn checked_text(targets: &[PathBuf], programs: usize) -> String {
    let what = match targets {
        [one] if one.is_dir() => "The folder and everything in it".to_string(),
        [one] => name_of(one),
        _ => format!("The {} selected items and everything in them", targets.len()),
    };
    format!("{what}, against all {programs} of your programs: their open files, working folders and loaded files.")
}

/// "Has 2 files open, and its working folder is in here"
pub fn uses_text(uses: &[(PathBuf, Use)]) -> String {
    let count = |u: Use| uses.iter().filter(|(_, x)| *x == u).count();
    let files = |n: usize| if n == 1 { "1 file".to_string() } else { format!("{n} files") };
    let mut parts = Vec::new();
    match count(Use::Open) {
        0 => {}
        n => parts.push(format!("has {} open", files(n))),
    }
    if count(Use::Folder) > 0 {
        parts.push("its working folder is in here".into());
    }
    if count(Use::Runs) > 0 {
        parts.push("it runs from here".into());
    }
    match count(Use::Loaded) {
        0 => {}
        n => parts.push(format!("loaded {} from here", files(n))),
    }
    let text = match parts.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    };
    let mut c = text.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Its lines: each path from the selected item's own name down, five at most.
pub fn files_text(uses: &[(PathBuf, Use)], targets: &[PathBuf]) -> String {
    let shown = |p: &Path| {
        targets
            .iter()
            .filter(|t| p.starts_with(t))
            .max_by_key(|t| t.as_os_str().len())
            .map(|t| match p.strip_prefix(t) {
                Ok(rest) if rest.as_os_str().is_empty() => name_of(t),
                Ok(rest) => rest.display().to_string(),
                Err(_) => p.display().to_string(),
            })
            .unwrap_or_else(|| p.display().to_string())
    };
    // a name may hold a line break: shown like ls does, so one file is one line
    let mut lines: Vec<String> = uses.iter().take(SHOWN).map(|(p, _)| shown(p).replace(char::is_control, "?")).collect();
    if uses.len() > SHOWN {
        lines.push(format!("and {} more", uses.len() - SHOWN));
    }
    lines.join("\n")
}

fn letter(name: &str) -> String {
    name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default()
}

/// `archtoys --locksmith FILES` (here or from a later launch).
pub fn start(files: Vec<String>) {
    let targets: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
    if targets.is_empty() {
        return;
    }
    with_state(|s| s.used = true);
    if let Some(ui) = main_ui() {
        ui.global::<Locksmith>().set_is_new(false);
    }
    persist();
    close();
    let Ok(w) = LocksmithWindow::new() else { return };
    skin(&w);
    w.set_busy(true);
    w.set_heading(format!("Looking at your programs for {}…", what_text(&targets)).into());
    w.set_line(line_text(&targets).into());
    w.on_dismiss(close);
    w.window().on_close_requested(|| {
        close();
        slint::CloseRequestResponse::HideWindow
    });
    w.on_refresh(look);
    w.on_end(|i| end(i as usize, false));
    w.on_force(|i| end(i as usize, true));
    let _ = w.show();
    WIN.with(|x| {
        *x.borrow_mut() =
            Some(Win { window: w, targets, holders: Vec::new(), ending: HashSet::new(), stuck: HashSet::new(), done: None, watch: None })
    });
    look();
}

fn close() {
    if let Some(win) = WIN.with(|x| x.borrow_mut().take()) {
        let _ = win.window.hide();
    }
}

/// Looks through the programs again, off the window's thread.
fn look() {
    let Some(targets) = WIN.with(|x| x.borrow().as_ref().map(|w| w.targets.clone())) else { return };
    let run = LOOK.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        let targets = scan::real(&targets);
        let found = scan::scan(&targets, std::process::id() as i32, &scan::Names::load());
        let _ = slint::invoke_from_event_loop(move || {
            if LOOK.load(Ordering::SeqCst) == run {
                show(found);
            }
        });
    });
}

fn show(found: scan::Scan) {
    WIN.with(|x| {
        let mut x = x.borrow_mut();
        let Some(win) = x.as_mut() else { return };
        let alive: HashSet<i32> = found.holders.iter().map(|h| h.pid).collect();
        win.ending.retain(|p| alive.contains(p));
        win.stuck.retain(|p| alive.contains(p));
        win.holders = found.holders;
        let w = &win.window;
        w.set_busy(false);
        let empty = win.holders.is_empty();
        let missing = empty && gone(&win.targets);
        w.set_missing(missing);
        let (heading, line) = if missing {
            gone_texts(&win.targets)
        } else {
            (heading_text(win.holders.len(), &win.targets), if empty { free_text(&win.targets) } else { line_text(&win.targets) })
        };
        w.set_heading(heading.into());
        w.set_line(line.into());
        w.set_checked(checked_text(&win.targets, found.checked).into());
        w.set_empty(empty);
        draw_rows(win);
        if empty {
            // Done fills for 5 seconds, then the window closes (mockup 03)
            if win.done.is_none() {
                w.set_counting(false);
                w.set_seconds_left(DONE.as_secs() as i32);
                let weak = w.as_weak();
                slint::Timer::single_shot(Duration::from_millis(30), move || {
                    if let Some(w) = weak.upgrade() {
                        w.set_counting(true);
                    }
                });
                // "Closes after 5s", 4s, 3s... and at 0 the window closes
                let weak = w.as_weak();
                let timer = slint::Timer::default();
                timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
                    let Some(w) = weak.upgrade() else { return };
                    let left = w.get_seconds_left() - 1;
                    if left <= 0 {
                        close();
                    } else {
                        w.set_seconds_left(left);
                    }
                });
                win.done = Some(timer);
            }
            win.watch = None;
        } else {
            win.done = None;
            w.set_counting(false);
            if win.watch.is_none() {
                let watch = slint::Timer::default();
                watch.start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
                    let gone =
                        WIN.with(|x| x.borrow().as_ref().is_some_and(|w| w.holders.iter().any(|h| !scan::running(h.pid, h.started))));
                    if gone {
                        look();
                    }
                });
                win.watch = Some(watch);
            }
        }
    });
}

fn draw_rows(win: &Win) {
    // the found paths are real ones (through symlinks), so they're shortened by those
    let real = scan::real(&win.targets);
    let rows: Vec<LockRow> = win
        .holders
        .iter()
        .map(|h| {
            let stuck = win.stuck.contains(&h.pid);
            LockRow {
                letter: letter(&h.name).into(),
                name: h.name.clone().into(),
                pid: h.pid,
                what: if stuck {
                    format!("It didn’t close in {} seconds. Force end stops it at once, unsaved work is lost.", GRACE.as_secs())
                } else {
                    uses_text(&h.uses)
                }
                .into(),
                files: files_text(&h.uses, &real).into(),
                ending: win.ending.contains(&h.pid),
                kept: h.kept,
                stuck,
            }
        })
        .collect();
    win.window.set_rows(ModelRc::new(VecModel::from(rows)));
    for h in win.holders.iter().filter(|h| h.kept) {
        crate::ci_note(&format!("file locksmith: {} listed, no End task", h.name));
    }
}

/// End task (SIGTERM, as a Quit), or Force end (SIGKILL). Only the program that was
/// found: a PID that a new program got meanwhile is left alone.
fn end(i: usize, force: bool) {
    let Some(h) = WIN.with(|x| x.borrow().as_ref().and_then(|w| w.holders.get(i).cloned())) else { return };
    // the window has no End task for these, this is the second lock
    if h.kept {
        return;
    }
    if !scan::running(h.pid, h.started) {
        look();
        return;
    }
    // SAFETY: kill only sends a signal to a process of this user, checked just above
    let sent = unsafe { libc::kill(h.pid, if force { libc::SIGKILL } else { libc::SIGTERM }) } == 0;
    if !sent {
        eprintln!("file locksmith: couldn't end {} ({}): {}", h.name, h.pid, std::io::Error::last_os_error());
        look();
        return;
    }
    WIN.with(|x| {
        if let Some(win) = x.borrow_mut().as_mut() {
            win.stuck.remove(&h.pid);
            win.ending.insert(h.pid);
            draw_rows(win);
        }
    });
    let (pid, started) = (h.pid, h.started);
    std::thread::spawn(move || {
        let until = Instant::now() + GRACE;
        while scan::running(pid, started) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
        }
        let closed = !scan::running(pid, started);
        let _ = slint::invoke_from_event_loop(move || {
            WIN.with(|x| {
                if let Some(win) = x.borrow_mut().as_mut() {
                    win.ending.remove(&pid);
                    if !closed {
                        win.stuck.insert(pid);
                    }
                    draw_rows(win);
                }
            });
            look();
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn the_texts_say_what_and_where() {
        let usb = paths(&["/run/media/sam/KINGSTON/Holiday 2026"]);
        assert_eq!(drive(&usb[0]).as_deref(), Some("KINGSTON"));
        assert_eq!(drive(Path::new("/media/sam/USB/a.txt")).as_deref(), Some("USB"));
        let odd = paths(&["/d/line\nbreak.txt"]);
        assert_eq!(files_text(&[(odd[0].clone(), Use::Open)], &paths(&["/d"])), "line?break.txt");
        assert_eq!(drive(Path::new("/home/sam/a.txt")), None);
        assert_eq!(heading_text(3, &usb), "3 programs are using Holiday 2026");
        assert_eq!(heading_text(1, &usb), "1 program is using Holiday 2026");
        assert_eq!(heading_text(0, &usb), "None of your programs are using Holiday 2026");
        assert!(gone(&usb) && !gone(&[usb[0].clone(), std::env::temp_dir()]));
        assert_eq!(gone_texts(&usb).0, "Archtoys can't find Holiday 2026");
        assert_eq!(free_text(&usb), "You can move or delete it. KINGSTON ejects now unless the system is using it.");
        let two = paths(&["/home/sam/a.txt", "/home/sam/b.txt"]);
        assert_eq!(heading_text(2, &two), "2 programs are using these 2 items");
        assert_eq!(line_text(&two), "In /home/sam");
        assert_eq!(free_text(&two), "You can move or delete them now.");
        assert_eq!(checked_text(&two, 186), "The 2 selected items and everything in them, against all 186 of your programs: their open files, working folders and loaded files.");
        assert_eq!(letter("VLC media player"), "V");
        assert_eq!(letter("(sd-pam)"), "S");
    }

    #[test]
    fn a_program_line_says_how_it_uses_the_selection() {
        let t = paths(&["/m/Holiday 2026"]);
        let uses = vec![
            (PathBuf::from("/m/Holiday 2026/beach.mp4"), Use::Open),
            (PathBuf::from("/m/Holiday 2026/sunset drone.mp4"), Use::Open),
            (PathBuf::from("/m/Holiday 2026"), Use::Folder),
        ];
        assert_eq!(uses_text(&uses), "Has 2 files open, and its working folder is in here");
        assert_eq!(files_text(&uses, &t), "beach.mp4\nsunset drone.mp4\nHoliday 2026");
        assert_eq!(uses_text(&uses[2..]), "Its working folder is in here");
        assert_eq!(uses_text(&[(PathBuf::from("/m/x.so"), Use::Loaded)]), "Loaded 1 file from here");
        let many: Vec<(PathBuf, Use)> = (0..8).map(|i| (PathBuf::from(format!("/m/Holiday 2026/{i}.jpg")), Use::Open)).collect();
        assert_eq!(files_text(&many, &t).lines().last(), Some("and 3 more"));
        assert!(!uses_text(&many).contains(';'));
    }
}
