//! PowerRename (v1.1.0), a Micro-toy: rename many files at once from the
//! file manager's right-click menu (`archtoys --rename FILES`, which a
//! running copy gets over D-Bus). Nothing to install: Turn on adds the menus.

pub mod engine;
pub mod menus;
pub mod meta;
pub mod spr;

use crate::{AppWindow, RenameDone, RenameFailure, RenameFound, RenamePreset, RenameRow, RenameWindow, Renamer};
use engine::{Disk, Item, Letters, Options, Part, Row};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A saved search and its replacement (Save preset in Patterns and variables).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub name: String,
    pub search: String,
    pub replace: String,
}

/// What the config keeps for PowerRename.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub on: bool,
    pub remember: bool,
    pub remember_count: u32,
    pub start_last: bool,
    /// the options of the last rename (without its search and replacement)
    pub last: Options,
    pub presets: Vec<Preset>,
    pub recent_searches: Vec<String>,
    pub recent_replaces: Vec<String>,
    /// Home's New tag: when this version first ran (seconds), and whether it was used
    pub first_seen: u64,
    pub used: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            on: false,
            remember: true,
            remember_count: 10,
            start_last: true,
            last: Options::default(),
            presets: Vec::new(),
            recent_searches: Vec::new(),
            recent_replaces: Vec::new(),
            first_seen: 0,
            used: false,
        }
    }
}

/// The open window: what was selected, the list (with Subfolders, what's in
/// them) and the preview's rows.
struct Win {
    window: RenameWindow,
    selected: Vec<PathBuf>,
    items: Vec<Item>,
    listed_subfolders: bool,
    rows: Vec<Row>,
    facts: Disk,
    /// S.P.R's suggestions, best first
    found: Vec<spr::Found>,
}

thread_local! {
    static UI: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
    static PERSIST: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
    static STATE: RefCell<Option<Settings>> = const { RefCell::new(None) };
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
    static DONE: RefCell<Option<(RenameDone, engine::Done)>> = const { RefCell::new(None) };
}

/// A huge folder with Subfolders on can't freeze the window.
const LIMIT: usize = 5000;
/// Which window S.P.R's answer is for (a newer one may have opened meanwhile).
static SPR_RUN: AtomicU64 = AtomicU64::new(0);
const WEEK: u64 = 7 * 24 * 3600;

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

/// The config's copy: the switches from the main window, the rest from here.
pub fn snapshot(ui: &AppWindow) -> Settings {
    let g = ui.global::<Renamer>();
    with_state(|s| Settings {
        on: g.get_on(),
        remember: g.get_remember(),
        remember_count: g.get_remember_count().clamp(1, 50) as u32,
        start_last: g.get_start_last(),
        ..s.clone()
    })
}

pub fn apply(ui: &AppWindow, cfg: &Settings) {
    let mut cfg = cfg.clone();
    if cfg.first_seen == 0 {
        cfg.first_seen = now();
    }
    let g = ui.global::<Renamer>();
    g.set_on(cfg.on);
    g.set_remember(cfg.remember);
    g.set_remember_count(cfg.remember_count.clamp(1, 50) as i32);
    g.set_start_last(cfg.start_last);
    g.set_is_new(!cfg.used && now().saturating_sub(cfg.first_seen) < WEEK);
    STATE.with(|s| *s.borrow_mut() = Some(cfg));
}

pub fn install(ui: &AppWindow, persist_fn: impl Fn() + 'static) {
    UI.with(|u| *u.borrow_mut() = Some(ui.as_weak()));
    PERSIST.with(|p| *p.borrow_mut() = Some(Rc::new(persist_fn)));
    ui.global::<Renamer>().on_toggled(toggled);
}

/// After the config is read: when it's on, write the menus again (the
/// program's path may have changed with an update or a move).
pub fn refresh_menus() {
    if main_ui().is_some_and(|ui| ui.global::<Renamer>().get_on()) {
        std::thread::spawn(|| {
            if let Err(err) = menus::install() {
                eprintln!("powerrename: couldn't update the file manager menus: {err}");
            }
        });
    }
}

fn toggled(on: bool) {
    let Some(ui) = main_ui() else { return };
    let g = ui.global::<Renamer>();
    if on {
        if let Err(err) = menus::install() {
            eprintln!("powerrename: couldn't add the right-click menu: {err}");
            crate::portal::notify("PowerRename", &format!("It couldn't be added to the right-click menu: {err}"));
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
macro_rules! skin {
    ($w:expr) => {
        if let Some(ui) = main_ui() {
            let from = ui.global::<crate::Skin>();
            let to = $w.global::<crate::Skin>();
            to.set_theme(from.get_theme());
            to.set_dark_t(from.get_dark_t());
            to.set_still(from.get_still());
            to.set_aurora(from.get_aurora());
            to.set_real_shadows(!crate::cpu_drawn());
            let weak = $w.as_weak();
            crate::follow_still(move |on| weak.upgrade().map(|w| w.global::<crate::Skin>().set_still(on)).is_some());
        }
    };
}

fn strings(list: &[String]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(list.iter().map(SharedString::from).collect::<Vec<_>>()))
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string_lossy().to_string())
}

/// "24 files from Lisbon 2026, in Pictures": what was selected and where.
pub fn files_text(selected: &[PathBuf]) -> String {
    let dirs = selected.iter().filter(|p| p.is_dir()).count();
    let files = selected.len() - dirs;
    let plural = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    let what = match (files, dirs) {
        (_, 0) => plural(files, "file", "files"),
        (0, _) => plural(dirs, "folder", "folders"),
        _ => format!("{} and {}", plural(files, "file", "files"), plural(dirs, "folder", "folders")),
    };
    let parent = selected.first().and_then(|p| p.parent());
    let same = parent.is_some_and(|d| selected.iter().all(|p| p.parent() == Some(d)));
    match parent.filter(|_| same) {
        Some(dir) => match dir.parent().filter(|g| g.file_name().is_some()) {
            Some(up) => format!("{what} from {}, in {}", name_of(dir), name_of(up)),
            None => format!("{what} from {}", name_of(dir)),
        },
        None => what,
    }
}

fn opts_from(w: &RenameWindow) -> Options {
    Options {
        search: w.get_search().to_string(),
        replace: w.get_replace().to_string(),
        regex: w.get_use_patterns(),
        all: w.get_match_all(),
        case: w.get_case_sensitive(),
        number: w.get_number_files(),
        part: [Part::Name, Part::Ext, Part::Both][w.get_part().clamp(0, 2) as usize],
        letters: [Letters::AsIs, Letters::Lower, Letters::Upper, Letters::Sentence, Letters::Words][w.get_letters().clamp(0, 4) as usize],
        files: w.get_files(),
        folders: w.get_folders(),
        subfolders: w.get_subfolders(),
    }
}

fn set_opts(w: &RenameWindow, o: &Options) {
    w.set_use_patterns(o.regex);
    w.set_match_all(o.all);
    w.set_case_sensitive(o.case);
    w.set_number_files(o.number);
    w.set_part(o.part as i32);
    w.set_letters(o.letters as i32);
    w.set_files(o.files);
    w.set_folders(o.folders);
    w.set_subfolders(o.subfolders);
}

/// The lists under the arrows (empty when Remember is off).
fn fill_lists(w: &RenameWindow) {
    let remember = main_ui().is_none_or(|ui| ui.global::<Renamer>().get_remember());
    with_state(|s| {
        let presets = |line: fn(&Preset) -> &String| {
            ModelRc::new(VecModel::from(
                s.presets.iter().map(|p| RenamePreset { name: p.name.as_str().into(), line: line(p).as_str().into() }).collect::<Vec<_>>(),
            ))
        };
        w.set_saved_searches(presets(|p| &p.search));
        w.set_saved_replaces(presets(|p| &p.replace));
        let none: Vec<String> = Vec::new();
        w.set_recent_searches(strings(if remember { &s.recent_searches } else { &none }));
        w.set_recent_replaces(strings(if remember { &s.recent_replaces } else { &none }));
    });
}

/// A name as the list shows it: inside a selected folder, with its folder.
fn shown(win: &Win, item: &Item, name: &str) -> String {
    if item.depth == 0 {
        return name.to_string();
    }
    let base = win.selected.first().and_then(|p| p.parent()).unwrap_or(Path::new("/"));
    match item.path.parent().and_then(|d| d.strip_prefix(base).ok()) {
        Some(dir) => format!("{}/{name}", dir.to_string_lossy()),
        None => name.to_string(),
    }
}

/// Works the preview out again and shows it.
fn refresh() {
    WIN.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(win) = guard.as_mut() else { return };
        let w = win.window.clone_strong();
        // S.P.R's text follows Use patterns (a pattern gets it escaped)
        if w.get_spr() {
            w.set_search(spr_search(&w.get_spr_text(), w.get_use_patterns()).into());
        }
        let opts = opts_from(&w);
        if opts.subfolders != win.listed_subfolders {
            win.items = relist(&win.items, &win.selected, &opts);
            win.listed_subfolders = opts.subfolders;
            // what S.P.R looks at changed with it
            spr_start(win.selected.clone(), opts.subfolders);
        }
        w.set_pattern_error(engine::pattern_error(&opts).into());
        win.rows = engine::preview(&win.items, &opts, &mut win.facts);
        let ui_rows: Vec<RenameRow> = win
            .rows
            .iter()
            .map(|r| {
                let item = &win.items[r.item];
                let (keep, changed, tail) = r.parts();
                let prefix = shown(win, item, "");
                RenameRow {
                    index: r.item as i32,
                    old: shown(win, item, &r.old).into(),
                    keep: format!("{prefix}{keep}").into(),
                    changed: changed.into(),
                    tail: tail.into(),
                    checked: item.checked,
                    renamed: r.renamed,
                    problem: r.problem.clone().unwrap_or_default().into(),
                }
            })
            .collect();
        // the Renamed tab: what will change, and what would if it were ticked
        let hits: Vec<bool> = win.rows.iter().map(|r| r.hit).collect();
        let count = ui_rows.iter().filter(|r| r.renamed && r.problem.is_empty()).count();
        let renaming: Vec<RenameRow> =
            ui_rows.iter().zip(&hits).filter(|(r, hit)| **hit && r.problem.is_empty()).map(|(r, _)| r.clone()).collect();
        let problems: Vec<RenameRow> = ui_rows.iter().filter(|r| !r.problem.is_empty()).cloned().collect();
        w.set_total(ui_rows.len() as i32);
        w.set_unchecked(ui_rows.iter().filter(|r| !r.checked).count() as i32);
        w.set_renaming(count as i32);
        w.set_problems(problems.len() as i32);
        w.set_convert_note(engine::convert_note(&win.rows).into());
        // Problems closes up when the last one is fixed
        if problems.is_empty() && w.get_tab() == 2 {
            w.set_tab(1);
        }
        set_rows(&w.get_all_rows(), ui_rows, |m| w.set_all_rows(m));
        set_rows(&w.get_renamed_rows(), renaming, |m| w.set_renamed_rows(m));
        set_rows(&w.get_problem_rows(), problems, |m| w.set_problem_rows(m));
    });
}

/// The list again (Subfolders switched): what was unticked stays unticked.
fn relist(old: &[Item], selected: &[PathBuf], opts: &Options) -> Vec<Item> {
    // a map: 10,000 selected files took a second a click looked up one by one
    let ticked: HashMap<&Path, bool> = old.iter().map(|i| (i.path.as_path(), i.checked)).collect();
    let mut items = engine::list(selected, opts, LIMIT);
    for item in &mut items {
        if let Some(&on) = ticked.get(item.path.as_path()) {
            item.checked = on;
        }
    }
    items
}

/// Updates a list in place (the scroll position stays while typing).
fn set_rows(old: &ModelRc<RenameRow>, rows: Vec<RenameRow>, set: impl FnOnce(ModelRc<RenameRow>)) {
    if let Some(model) = old.as_any().downcast_ref::<VecModel<RenameRow>>() {
        if model.row_count() == rows.len() {
            for (i, row) in rows.into_iter().enumerate() {
                if model.row_data(i).as_ref() != Some(&row) {
                    model.set_row_data(i, row);
                }
            }
        } else {
            model.set_vec(rows);
        }
        return;
    }
    set(ModelRc::new(VecModel::from(rows)));
}

/// Remembers a search and a replacement, the newest first.
fn remember(search: &str, replace: &str) {
    let Some(ui) = main_ui() else { return };
    let g = ui.global::<Renamer>();
    if !g.get_remember() {
        return;
    }
    let keep = g.get_remember_count().clamp(1, 50) as usize;
    let push = |list: &mut Vec<String>, text: &str| {
        if text.is_empty() {
            return;
        }
        list.retain(|t| t != text);
        list.insert(0, text.to_string());
        list.truncate(keep);
    };
    with_state(|s| {
        push(&mut s.recent_searches, search);
        push(&mut s.recent_replaces, replace);
    });
}

fn close() {
    WIN.with(|cell| {
        if let Some(win) = cell.borrow_mut().take() {
            let _ = win.window.hide();
        }
    });
}

/// From the right-click menu: the selected files and folders (full paths).
pub fn start(files: Vec<String>) {
    let selected: Vec<PathBuf> = files.into_iter().map(PathBuf::from).filter(|p| p.file_name().is_some()).collect();
    if selected.is_empty() {
        return;
    }
    close();
    let Ok(w) = RenameWindow::new() else { return };
    skin!(w);
    w.set_files_text(files_text(&selected).into());
    let (start_last, last) = (main_ui().is_none_or(|ui| ui.global::<Renamer>().get_start_last()), with_state(|s| s.last.clone()));
    set_opts(&w, &if start_last { last } else { Options::default() });
    fill_lists(&w);

    w.on_changed(refresh);
    w.on_toggle_row(|i| {
        WIN.with(|cell| {
            if let Some(item) = cell.borrow_mut().as_mut().and_then(|win| win.items.get_mut(i as usize)) {
                item.checked = !item.checked;
            }
        });
        refresh();
    });
    w.on_cancel(close);
    w.window().on_close_requested(|| {
        close();
        slint::CloseRequestResponse::HideWindow
    });
    w.on_pick_saved(|i| {
        let Some(p) = with_state(|s| s.presets.get(i as usize).cloned()) else { return };
        with_win(|w| {
            w.set_search(p.search.into());
            w.set_replace(p.replace.into());
            w.set_spr(false);
        });
        refresh();
    });
    w.on_pick_recent(|menu, text| {
        with_win(|w| {
            if menu == 1 {
                w.set_search(text);
                w.set_spr(false);
            } else {
                w.set_replace(text);
            }
        });
        refresh();
    });
    w.on_pick_found(|i| {
        let Some(found) = WIN.with(|cell| cell.borrow().as_ref().and_then(|win| win.found.get(i as usize).cloned())) else { return };
        with_win(|w| spr_fill(w, &found));
        refresh();
    });
    w.on_save_preset(|name| {
        let Some((search, replace)) = with_win(|w| (w.get_search().to_string(), w.get_replace().to_string())) else { return };
        let name = name.trim().to_string();
        with_state(|s| {
            s.presets.retain(|p| p.name != name);
            s.presets.push(Preset { name: name.clone(), search, replace });
        });
        with_win(|w| {
            fill_lists(w);
            w.set_saved_note(format!("Saved as {name}. It's in the list under the arrow.").into());
        });
        persist();
    });
    w.on_rename_saved(|i, name| {
        with_state(|s| {
            if let Some(p) = s.presets.get_mut(i as usize) {
                p.name = name.to_string();
            }
        });
        persist();
    });
    w.on_delete_saved(|i| {
        with_state(|s| {
            if (i as usize) < s.presets.len() {
                s.presets.remove(i as usize);
            }
        });
        with_win(fill_lists);
        persist();
    });
    w.on_rename(|_anyway| rename_now());

    let _ = w.show();
    let subfolders = w.get_subfolders();
    let items = engine::list(&selected, &opts_from(&w), LIMIT);
    spr_start(selected.clone(), subfolders);
    WIN.with(|cell| {
        *cell.borrow_mut() = Some(Win {
            window: w,
            selected,
            items,
            listed_subfolders: subfolders,
            rows: Vec::new(),
            facts: Disk::default(),
            found: Vec::new(),
        })
    });
    refresh();
}

/// S.P.R looks at the names away from the window: a big folder takes a while.
/// Inside the selected folders only with Subfolders on.
fn spr_start(selected: Vec<PathBuf>, subfolders: bool) {
    let run = SPR_RUN.fetch_add(1, Ordering::Relaxed) + 1;
    std::thread::spawn(move || {
        let found = spr::find(&spr::names(&selected, spr::MAX_NAMES, spr::depth(subfolders)));
        let _ = slint::invoke_from_event_loop(move || spr_found(run, found));
    });
}

/// S.P.R's answer: its suggestions under the arrow, and the best one in
/// Search for when nothing was typed there meanwhile (the preview then opens
/// on Renamed). What it filled in before is swapped for the new best, or
/// taken out when there's none.
fn spr_found(run: u64, found: Vec<spr::Found>) {
    if SPR_RUN.load(Ordering::Relaxed) != run {
        return;
    }
    let filled = with_win(|w| {
        let list: Vec<RenameFound> =
            found.iter().map(|f| RenameFound { text: f.text.as_str().into(), count: format!("{} names", f.count).into() }).collect();
        w.set_found(ModelRc::new(VecModel::from(list)));
        let by_spr = w.get_spr();
        let best = spr_best(&found, &w.get_search(), by_spr);
        if let Some(best) = best {
            spr_fill(w, best);
            w.set_spr_shine(true);
            if !by_spr {
                w.set_tab(1);
            }
        } else if by_spr {
            w.set_search(SharedString::new());
            w.set_spr(false);
        }
        best.is_some() || by_spr
    });
    WIN.with(|cell| {
        if let Some(win) = cell.borrow_mut().as_mut() {
            win.found = found;
        }
    });
    if filled == Some(true) {
        refresh();
    }
    // Search for has what S.P.R found by now (a test waits for this, not for a time)
    crate::ci_note("rename: S.P.R done");
}

/// What S.P.R puts in Search for: its best pattern, unless something was
/// typed there first (what it filled in itself it may swap). With one the
/// preview opens on Renamed, else it stays on All.
fn spr_best<'a>(found: &'a [spr::Found], search: &str, by_spr: bool) -> Option<&'a spr::Found> {
    found.first().filter(|_| search.is_empty() || by_spr)
}

/// One of S.P.R's patterns in Search for, with its stars (a pattern search gets it as plain text).
fn spr_fill(w: &RenameWindow, found: &spr::Found) {
    w.set_search(spr_search(&found.text, w.get_use_patterns()).into());
    w.set_spr(true);
    w.set_spr_text(found.text.as_str().into());
    w.set_spr_why(found.why.as_str().into());
}

fn spr_search(text: &str, patterns: bool) -> String {
    if patterns {
        regex_lite::escape(text)
    } else {
        text.to_string()
    }
}

fn with_win<R>(f: impl FnOnce(&RenameWindow) -> R) -> Option<R> {
    let w = WIN.with(|cell| cell.borrow().as_ref().map(|win| win.window.clone_strong()))?;
    Some(f(&w))
}

/// Rename: the ticked rows without a problem (Shift lets the window ask with problems left).
fn rename_now() {
    let Some((items, rows, opts)) =
        WIN.with(|cell| cell.borrow().as_ref().map(|win| (win.items.clone(), win.rows.clone(), opts_from(&win.window))))
    else {
        return;
    };
    remember(&opts.search, &opts.replace);
    with_state(|s| {
        s.last = Options { search: String::new(), replace: String::new(), ..opts };
        s.used = true;
    });
    if let Some(ui) = main_ui() {
        ui.global::<Renamer>().set_is_new(false);
    }
    persist();
    close();
    // ImageMagick takes a while a picture: the renames run away from the window
    std::thread::spawn(move || {
        let done = engine::apply(&items, &rows);
        let _ = slint::invoke_from_event_loop(move || show_done(done));
    });
}

// ---- Done (mockup 04) ----

fn names_text(renamed: &[(PathBuf, PathBuf, usize)], verb: &str) -> String {
    let n = renamed.len();
    let dirs = renamed.iter().filter(|(_, after, _)| after.is_dir()).count();
    let noun = match (n - dirs, dirs) {
        (1, 0) => "file",
        (_, 0) => "files",
        (0, 1) => "folder",
        (0, _) => "folders",
        _ => "files and folders",
    };
    format!("{verb} {n} {noun}")
}

/// "In Pictures, from IMG_2041.jpg to Lisbon 2026-08-12 001.jpg and on"
pub fn done_line(renamed: &[(PathBuf, PathBuf, usize)]) -> String {
    // the first one at the top (what was selected), not the deepest renamed first
    let Some((before, after, _)) = renamed.iter().min_by_key(|(_, _, depth)| *depth) else { return String::new() };
    let folder = before.parent().map(name_of).unwrap_or_default();
    let more = if renamed.len() > 1 { " and on" } else { "" };
    format!("In {folder}, from {} to {}{more}", name_of(before), name_of(after))
}

fn failures(failed: &[(String, String)]) -> ModelRc<RenameFailure> {
    ModelRc::new(VecModel::from(
        failed.iter().map(|(name, why)| RenameFailure { name: name.as_str().into(), why: why.as_str().into() }).collect::<Vec<_>>(),
    ))
}

/// Closes the Done window: the originals of the pictures made anew go then.
/// shortcut: quitting Archtoys with it open leaves them as hidden files, a
/// cleanup at the next start if people find them.
fn close_done() {
    DONE.with(|d| {
        if let Some((w, done)) = d.borrow_mut().take() {
            let _ = w.hide();
            engine::forget(&done);
        }
    })
}

fn show_done(done: engine::Done) {
    close_done();
    let Ok(w) = RenameDone::new() else { return };
    skin!(w);
    if done.renamed.is_empty() {
        w.set_heading("Nothing was renamed".into());
    } else {
        w.set_heading(names_text(&done.renamed, "Renamed").into());
        w.set_line(done_line(&done.renamed).into());
    }
    w.set_renamed(done.renamed.len() as i32);
    w.set_failures(failures(&done.failed));
    w.on_done(close_done);
    w.window().on_close_requested(|| {
        close_done();
        slint::CloseRequestResponse::HideWindow
    });
    w.on_undo(|| {
        DONE.with(|d| {
            let mut d = d.borrow_mut();
            let Some((w, done)) = d.as_mut().filter(|(w, _)| !w.get_undone()) else { return };
            // from now on Done is about the names put back (Show in Files selects them)
            *done = engine::undo(done);
            w.set_heading(names_text(&done.renamed, "Put back").into());
            w.set_line(String::new().into());
            w.set_failures(failures(&done.failed));
            w.set_undone(true);
        });
    });
    w.on_show(|| {
        let paths = DONE.with(|d| d.borrow().as_ref().map(|(_, done)| to_show(done)).unwrap_or_default());
        std::thread::spawn(move || show_in_files(&paths));
    });
    let _ = w.show();
    DONE.with(|d| *d.borrow_mut() = Some((w, done)));
}

/// What Show in Files selects: the renamed ones nearest the top (the files
/// inside a selected folder when the folder kept its name).
fn to_show(done: &engine::Done) -> Vec<PathBuf> {
    let top = done.renamed.iter().map(|r| r.2).min().unwrap_or(0);
    done.renamed.iter().filter(|r| r.2 == top).map(|r| r.1.clone()).collect()
}

/// The file manager with the renamed files selected (FileManager1), else their folder.
fn show_in_files(paths: &[PathBuf]) {
    let Some(first) = paths.first() else { return };
    let uris: Vec<String> = paths.iter().map(|p| format!("file://{}", uri_path(p))).collect();
    let shown = zbus::blocking::Connection::session().ok().is_some_and(|conn| {
        conn.call_method(
            Some("org.freedesktop.FileManager1"),
            "/org/freedesktop/FileManager1",
            Some("org.freedesktop.FileManager1"),
            "ShowItems",
            &(uris, ""),
        )
        .is_ok()
    });
    if !shown {
        let mut command = crate::launch::outside_command("xdg-open");
        command.arg(first.parent().unwrap_or(Path::new("/")));
        let _ = crate::launch::spawn_and_reap(command);
    }
}

/// A path for a file:// address: anything but letters, digits and -._~/ as %XX.
fn uri_path(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::new();
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// `archtoys --rename-speed` (the release benchmark, v1.2.0): on made-up
/// empty files, the preview and the rename of 100, 1,000 and 10,000 files
/// (timed apart), a folder 12 deep with Subfolders on, and S.P.R on it and
/// on names sharing many patterns. Returns (what, ms) and the peak memory (KB).
pub fn speed_report() -> (Vec<(String, f64)>, u64) {
    use std::time::Instant;
    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1e3;
    let root = std::env::temp_dir().join(format!("archtoys-rename-speed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut lines = Vec::new();
    let opts = Options { search: "IMG".into(), replace: "Trip".into(), ..Options::default() };
    for n in [100, 1_000, 10_000] {
        let dir = root.join(n.to_string());
        let _ = std::fs::create_dir_all(&dir);
        let files: Vec<PathBuf> = (0..n).map(|i| dir.join(format!("IMG_{i:05}.jpg"))).collect();
        for f in &files {
            let _ = std::fs::write(f, b"");
        }
        let items = engine::list(&files, &opts, usize::MAX);
        let start = Instant::now();
        let rows = engine::preview(&items, &opts, &mut Disk::default());
        lines.push((format!("preview of {n} files"), ms(start)));
        let start = Instant::now();
        std::hint::black_box(engine::apply(&items, &rows));
        lines.push((format!("rename of {n} files"), ms(start)));
    }
    // 12 folders, one in the other, 100 files in each
    let deep = root.join("deep");
    let mut at = deep.clone();
    for level in 1..=12 {
        let _ = std::fs::create_dir_all(&at);
        for i in 0..100 {
            let _ = std::fs::write(at.join(format!("Screenshot_2026-12-{level:02}_{i:04}.png")), b"");
        }
        at = at.join(format!("level {level}"));
    }
    let deep_opts = Options { search: "Screenshot".into(), replace: "Desktop".into(), subfolders: true, ..Options::default() };
    let start = Instant::now();
    let items = engine::list(std::slice::from_ref(&deep), &deep_opts, LIMIT);
    std::hint::black_box(engine::preview(&items, &deep_opts, &mut Disk::default()));
    lines.push(("list and preview of a folder 12 deep (1200 files, Subfolders on)".into(), ms(start)));
    let start = Instant::now();
    std::hint::black_box(spr::find(&spr::names(std::slice::from_ref(&deep), spr::MAX_NAMES, spr::MAX_DEPTH)));
    lines.push(("S.P.R on that folder".into(), ms(start)));
    // 40 words they start with, 27 years of months and days, 25 words in the middle
    let word = |k: usize| format!("{}{}cam", (b'a' + (k / 26 % 26) as u8) as char, (b'a' + (k % 26) as u8) as char);
    let names: Vec<(String, bool)> = (0..spr::MAX_NAMES)
        .map(|i| (format!("{} {}-{:02}-{:02} {} {i}.jpg", word(i % 40), 2000 + i % 27, 1 + i % 12, 1 + i % 28, word(100 + i % 25)), false))
        .collect();
    let start = Instant::now();
    std::hint::black_box(spr::find(&names));
    lines.push((format!("S.P.R on {} names sharing many patterns", names.len()), ms(start)));
    let _ = std::fs::remove_dir_all(&root);
    let peak = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("VmHWM:").and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())))
        .unwrap_or(0);
    (lines, peak)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_says_what_and_where() {
        let dir = std::env::temp_dir().join(format!("archtoys-rename-text-{}", std::process::id())).join("Lisbon 2026");
        std::fs::create_dir_all(dir.join("inside")).unwrap();
        let files: Vec<PathBuf> = (0..3).map(|i| dir.join(format!("IMG_{i}.jpg"))).collect();
        let up = name_of(dir.parent().unwrap());
        assert_eq!(files_text(&files), format!("3 files from Lisbon 2026, in {up}"));
        assert_eq!(files_text(&files[..1]), format!("1 file from Lisbon 2026, in {up}"));
        let mixed = vec![files[0].clone(), dir.join("inside")];
        assert_eq!(files_text(&mixed), format!("1 file and 1 folder from Lisbon 2026, in {up}"));
        std::fs::remove_dir_all(dir.parent().unwrap()).ok();
    }

    #[test]
    fn s_p_r_fills_an_empty_search_only() {
        let found = spr::find(&[("IMG_1.jpg".to_string(), false), ("IMG_2.jpg".to_string(), false)]);
        assert_eq!(spr_best(&found, "", false).map(|f| f.text.as_str()), Some("IMG"));
        // typed first: left alone (and the preview stays on the tab it's on)
        assert_eq!(spr_best(&found, "trip", false), None);
        // filled in by S.P.R (Subfolders switched): swapped for the new best
        assert_eq!(spr_best(&found, "Screenshot", true).map(|f| f.text.as_str()), Some("IMG"));
        // nothing found: the field stays empty, the preview on All
        assert_eq!(spr_best(&[], "", false), None);
        assert_eq!(spr_best(&[], "IMG", true), None);
    }

    #[test]
    fn done_reads_like_the_mockup() {
        let renamed = vec![
            (PathBuf::from("/p/Pictures/IMG_2041.jpg"), PathBuf::from("/p/Pictures/Lisbon 2026-08-12 001.jpg"), 0),
            (PathBuf::from("/p/Pictures/IMG_2042.jpg"), PathBuf::from("/p/Pictures/Lisbon 2026-08-12 002.jpg"), 0),
        ];
        assert_eq!(done_line(&renamed), "In Pictures, from IMG_2041.jpg to Lisbon 2026-08-12 001.jpg and on");
        assert_eq!(names_text(&renamed, "Renamed"), "Renamed 2 files");
        assert_eq!(uri_path(Path::new("/a b/ü#.jpg")), "/a%20b/%C3%BC%23.jpg");
    }

    #[test]
    fn show_in_files_selects_the_files_renamed_inside_a_folder() {
        // Subfolders on, the selected folder kept its name: only its files were renamed
        let done = engine::Done {
            renamed: vec![
                (PathBuf::from("/p/Trip/IMG_1.jpg"), PathBuf::from("/p/Trip/Lisbon 1.jpg"), 1),
                (PathBuf::from("/p/Trip/day 2/IMG_2.jpg"), PathBuf::from("/p/Trip/day 2/Lisbon 2.jpg"), 2),
            ],
            ..Default::default()
        };
        assert_eq!(to_show(&done), vec![PathBuf::from("/p/Trip/Lisbon 1.jpg")]);
    }

    #[test]
    fn show_in_files_after_undo_selects_the_names_put_back() {
        let dir = std::env::temp_dir().join(format!("archtoys-rename-show-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("IMG_1.jpg");
        std::fs::write(&file, b"x").unwrap();
        let opts = Options { search: "IMG".into(), replace: "Trip".into(), ..Options::default() };
        let items = engine::list(std::slice::from_ref(&file), &opts, LIMIT);
        let mut done = engine::apply(&items, &engine::preview(&items, &opts, &mut Disk::default()));
        assert_eq!(to_show(&done), vec![dir.join("Trip_1.jpg")]);
        // what the Done window's Undo does
        done = engine::undo(&mut done);
        assert_eq!(to_show(&done), vec![file]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn subfolders_on_a_big_selection_no_longer_freezes_the_window() {
        let selected: Vec<PathBuf> = (0..20_000).map(|i| PathBuf::from(format!("/nowhere/Lisbon 2026/IMG_{i:05}.jpg"))).collect();
        let mut old = engine::list(&selected, &Options::default(), LIMIT);
        for item in old.iter_mut().step_by(3) {
            item.checked = false;
        }
        let start = std::time::Instant::now();
        let items = relist(&old, &selected, &Options { subfolders: true, ..Options::default() });
        assert!(start.elapsed() < std::time::Duration::from_secs(1), "{:?}", start.elapsed());
        assert_eq!(items, old);
    }

    #[test]
    fn s_p_r_text_follows_use_patterns() {
        assert_eq!(spr_search("2026-12", true), "2026\\-12");
        assert_eq!(spr_search("2026-12", false), "2026-12");
    }
}
