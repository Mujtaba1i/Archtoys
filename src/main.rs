// `slint!` macro, not a build script: that route also builds every image encoder
// Slint has (an AV1 one among them), about 60 crates the app never uses.
slint::slint! {
    #[edition = "1.19"]
    export * from "ui/app.slint";
}

mod awake;
mod color;
mod config;
mod diagnostics;
mod editor;
mod fontfind;
mod formats;
mod freeze;
mod gnome;
mod hotkey;
#[cfg(test)]
mod hunt;

/// One entry per keycap. Two shortcuts ("A, B" from the desktop) get "or"
/// between them, which Home draws as a word, not a key.
fn hotkey_keys(hotkey: &str) -> Vec<String> {
    let mut keys = Vec::new();
    for (i, combo) in hotkey.split(',').map(str::trim).filter(|c| !c.is_empty()).enumerate() {
        if i > 0 {
            keys.push("or".to_string());
        }
        // "Ctrl++" is Ctrl and the + key
        let combo = combo.replace("++", "+plus");
        keys.extend(combo.split('+').map(str::trim).filter(|k| !k.is_empty()).map(|k| {
            if k == "plus" {
                "+".to_string()
            } else {
                k.to_string()
            }
        }));
    }
    keys
}

#[cfg(test)]
mod keys_tests {
    #[test]
    fn two_shortcuts_become_two_sets_of_keys() {
        assert_eq!(super::hotkey_keys("Ctrl+Super+C"), ["Ctrl", "Super", "C"]);
        assert_eq!(super::hotkey_keys("Meta+Ctrl+S, Meta+Shift+S"), ["Meta", "Ctrl", "S", "or", "Meta", "Shift", "S"]);
        assert_eq!(super::hotkey_keys("Ctrl++"), ["Ctrl", "+"]);
        assert!(super::hotkey_keys("").is_empty());
    }
}

/// `env::args` panics on a non-UTF-8 name (a file from the file manager).
/// shortcut: such a name is kept with U+FFFD in it, so that file is skipped
/// as missing; carrying its bytes needs the D-Bus forward to send bytes too.
fn command_line(args: impl Iterator<Item = std::ffi::OsString>) -> Vec<String> {
    args.map(|a| a.to_string_lossy().into_owned()).collect()
}

/// Flags before the `--resize`/`--rename`/`--locksmith` file list (a file named --update there is a file).
fn flags(args: &[String]) -> &[String] {
    &args[..args.iter().position(|a| a == "--resize" || a == "--rename" || a == "--locksmith").unwrap_or(args.len())]
}

/// Paths made absolute here, as the running copy has another working folder.
/// A file to rename resolves only its folder, so a link is renamed, not its target.
fn menu_job(args: &[String], cwd: &std::path::Path) -> Option<(String, Vec<String>)> {
    let i = flags(args).len();
    let (action, files) = match args.get(i)?.as_str() {
        "--resize" => (args.get(i + 1)?.clone(), &args[i + 2..]),
        "--locksmith" => ("locksmith".to_string(), &args[i + 1..]),
        _ => ("rename".to_string(), &args[i + 1..]),
    };
    let full = |f: &String| {
        let path = cwd.join(f);
        let path = match (action.as_str(), path.parent(), path.file_name()) {
            ("rename", Some(dir), Some(name)) => std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()).join(name),
            _ => std::fs::canonicalize(&path).unwrap_or(path),
        };
        path.to_string_lossy().to_string()
    };
    Some((action.clone(), files.iter().map(full).collect()))
}

#[cfg(test)]
mod args_tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_file_name_that_isnt_utf8_no_longer_closes_archtoys_at_launch() {
        use std::os::unix::ffi::OsStringExt;
        let bad = std::ffi::OsString::from_vec(b"caf\xe9.jpg".to_vec());
        let a = command_line(["archtoys".into(), "--rename".into(), bad].into_iter());
        assert_eq!(a, args(&["archtoys", "--rename", "caf\u{FFFD}.jpg"]));
        assert_eq!(menu_job(&a, std::path::Path::new("/n")).map(|j| j.1.len()), Some(1));
    }

    #[test]
    fn a_file_named_like_a_flag_is_no_longer_read_as_one() {
        let a = args(&["archtoys", "--minimized", "--rename", "--update", "--version", "--extract-file"]);
        assert_eq!(flags(&a), args(&["archtoys", "--minimized"]));
        let (action, files) = menu_job(&a, std::path::Path::new("/nowhere")).unwrap();
        assert_eq!((action.as_str(), files), ("rename", args(&["/nowhere/--update", "/nowhere/--version", "/nowhere/--extract-file"])));
        // the first of the two is the job: a file named --resize is renamed
        let (action, files) = menu_job(&args(&["archtoys", "--rename", "--resize", "r50"]), std::path::Path::new("/n")).unwrap();
        assert_eq!((action.as_str(), files.len()), ("rename", 2));
        assert_eq!(menu_job(&args(&["archtoys", "--resize", "r50", "/p/a.png"]), std::path::Path::new("/n")).unwrap().0, "r50");
        assert_eq!(menu_job(&args(&["archtoys", "--resize"]), std::path::Path::new("/n")), None);
        assert_eq!(menu_job(&args(&["archtoys", "--pick"]), std::path::Path::new("/n")), None);
        let (action, files) = menu_job(&args(&["archtoys", "--locksmith", "a b.txt", "--rename"]), std::path::Path::new("/n")).unwrap();
        assert_eq!((action.as_str(), files), ("locksmith", args(&["/n/a b.txt", "/n/--rename"])));
    }

    #[test]
    fn a_selected_link_is_renamed_not_the_file_it_points_to() {
        let dir = std::env::temp_dir().join(format!("archtoys-link-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("real")).unwrap();
        std::fs::write(dir.join("real/photo.jpg"), "x").unwrap();
        let _ = std::os::unix::fs::symlink(dir.join("real/photo.jpg"), dir.join("shortcut.jpg"));
        let (_, files) = menu_job(&args(&["archtoys", "--rename", "shortcut.jpg"]), &dir).unwrap();
        assert_eq!(files, [std::fs::canonicalize(&dir).unwrap().join("shortcut.jpg").to_string_lossy()]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
mod kwin;
mod launch;
mod locksmith;
mod name_index;
mod names;
mod ocr;
mod picker;
mod portal;
mod qrunner;
mod rename;
mod resize;
mod ruler;
mod sandbox;
mod search;
mod single_instance;
mod tray;
mod ui_state;
mod update;
mod vault;
mod verify;
mod window;
mod zones;

use config::{apply_config, load_config, persist_config, sync_autostart_entry, HistoryStore};
use hotkey::{
    build_hotkey_from_capture, HotkeyService, HotkeyStatus, Shortcut, DEFAULT_HOTKEY_TEXT, DEFAULT_RULER_HOTKEY_TEXT,
    DEFAULT_SCREENSHOT_HOTKEY_TEXT, DEFAULT_TEXT_HOTKEY_TEXT,
};
use ksni::blocking::TrayMethods;
use picker::{start_picker, PickerSource};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ui_state::{show_message, sync_history_model, update_ui_colors};

pub(crate) const WINDOW_MIN_WIDTH: f64 = 760.0;
pub(crate) const WINDOW_MIN_HEIGHT: f64 = 560.0;

fn apply_hidden_startup_state(ui: &AppWindow) {
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use slint::winit_030::WinitWindowAccessor;

    ui.window().hide().ok();
    ui.window().with_winit_window(|window| {
        window.set_visible(false);
    });

    // A Wayland window can't exist hidden: it sat in the taskbar undrawn (issue #7).
    // Show and hide in one turn makes Slint destroy it, the next show makes a fresh one.
    let weak = ui.as_weak();
    let started = slint::spawn_local(async move {
        let Some(ui) = weak.upgrade() else { return };
        let Ok(window) = ui.window().winit_window().await else { return };
        let wayland = window.window_handle().is_ok_and(|handle| matches!(handle.as_raw(), RawWindowHandle::Wayland(..)));
        drop(window); // Slint only destroys a window nothing else holds
        if wayland {
            ui.window().show().ok();
            ui.window().hide().ok();
        }
    });
    if let Err(err) = started {
        eprintln!("startup: couldn't keep the window hidden: {err:?}");
    }
}

/// Shows the window in any state (tray, minimized, behind others, another
/// desktop). Where the desktop refuses to raise it, the taskbar entry flashes.
pub(crate) fn bring_to_front(ui: &AppWindow) {
    use slint::winit_030::{winit, WinitWindowAccessor};

    if picker::PICKER_ACTIVE.load(std::sync::atomic::Ordering::SeqCst) {
        return; // a pick in progress wins
    }
    ui_state::show_window(ui);
    ui.window().with_winit_window(|window| {
        window.set_minimized(false);
        window.focus_window();
    });
    let ui_weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(300), move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        ui.window().with_winit_window(|window| {
            if !window.has_focus() {
                window.request_user_attention(Some(winit::window::UserAttentionType::Informational));
            }
        });
    });
}

/// With no font installed the text library panics deep inside: say how to fix it.
/// Any other crash leaves its reason for the next "Report a bug".
fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if info.location().is_some_and(|l| l.file().contains("fontique")) {
            eprintln!(
                "Archtoys can't find any fonts. Install one, for example DejaVu Sans \
                 (ttf-dejavu on Arch, fonts-dejavu-core on Debian and Ubuntu, \
                 dejavu-sans-fonts on Fedora), and start it again."
            );
            std::process::exit(1);
        }
        diagnostics::save_crash(info);
        default_hook(info);
    }));
}

/// The CPU renderer has no blurred shadows or rounded clipping, so the UI draws stand-ins.
/// Each window has its own `Skin`, so each sets it.
pub(crate) fn cpu_drawn() -> bool {
    !cfg!(feature = "opengl")
}

/// Gives a window Reduce motion's value, false once the window is gone
type StillSetter = Box<dyn Fn(bool) -> bool>;

thread_local! {
    /// The open windows other than the main one, each told at once when Reduce motion changes
    /// (they copy it when they open, CodeRabbit on PR #100)
    static STILL_WINDOWS: RefCell<Vec<StillSetter>> = RefCell::new(Vec::new());
}

/// A window to tell when Reduce motion changes. `set` gives it the value, false once it's gone.
pub(crate) fn follow_still(set: impl Fn(bool) -> bool + 'static) {
    STILL_WINDOWS.with(|w| w.borrow_mut().push(Box::new(set)));
}

fn spread_still(on: bool) {
    STILL_WINDOWS.with(|w| w.borrow_mut().retain(|set| set(on)));
}

/// CI (ARCHTOYS_DEBUG_POINTER): a line the end-to-end test waits for, so it waits on what
/// happened and not on a guessed time (v1.3.6)
pub(crate) fn ci_note(line: &str) {
    if std::env::var_os("ARCHTOYS_DEBUG_POINTER").is_some() {
        eprintln!("{line}");
    }
}

fn open_link(url: &str) {
    if !url.starts_with("https://") {
        return;
    }
    let mut command = launch::outside_command("xdg-open");
    command.arg(url);
    if let Err(err) = launch::spawn_and_reap(command) {
        eprintln!("about: couldn't open {url}: {err}");
    }
}

/// The cargo-about licence page, gzipped (243 KB -> 17 KB in the binary), unpacked only here.
fn open_licenses() {
    use std::io::Read;
    const LICENSES_GZ: &[u8] = include_bytes!("../data/third-party-licenses.html.gz");
    let mut html = Vec::new();
    if let Err(err) = flate2::read::GzDecoder::new(LICENSES_GZ).read_to_end(&mut html) {
        eprintln!("about: couldn't unpack the licence list: {err}");
        return;
    }
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let path = dir.join("archtoys-licenses.html");
    if let Err(err) = std::fs::write(&path, html) {
        eprintln!("about: couldn't write the licence list: {err}");
        return;
    }
    let mut command = launch::outside_command("xdg-open");
    command.arg(&path);
    if let Err(err) = launch::spawn_and_reap(command) {
        eprintln!("about: couldn't open the licence list: {err}");
    }
}

fn main() -> Result<(), slint::PlatformError> {
    install_panic_hook();
    ui_state::big_buffers_go_back();
    // before any other thread runs (setlocale)
    ocr::history::init_clock();
    // Text Extractor's helpers for CI and scripts: no window, no tray
    let all_args = command_line(std::env::args_os());
    let args = flags(&all_args);
    if let Some(i) = args.iter().position(|a| a == "--extract-file") {
        let code = match args.get(i + 1) {
            Some(path) => ocr::run_on_file(path),
            None => {
                eprintln!("usage: archtoys --extract-file IMAGE.png");
                2
            }
        };
        std::process::exit(code);
    }
    if let Some(i) = args.iter().position(|a| a == "--find-font") {
        let code = match args.get(i + 1) {
            Some(path) => fontfind::run_on_file(path),
            None => {
                eprintln!("usage: archtoys --find-font IMAGE.png");
                2
            }
        };
        std::process::exit(code);
    }
    if args.iter().any(|a| a == "--version" || a == "-v") {
        println!("archtoys {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.iter().any(|a| a == "--print-install-script") {
        std::process::exit(ocr::print_install_script());
    }
    // the CI network test (issue #98): QRunner's ha.mr check, without its window
    if args.iter().any(|a| a == "--check-hamr") {
        let ok = qrunner::hamr_answers();
        println!("ha.mr {}", if ok { "answered" } else { "didn't answer" });
        std::process::exit(if ok { 0 } else { 1 });
    }
    if args.iter().any(|a| a == "--check-tesseract") {
        std::process::exit(ocr::check_tesseract());
    }
    // the running file, before an update can replace it
    update::remember_exe();
    if args.iter().any(|a| a == "--search-speed") {
        let (worst, lines) = search::speed_report();
        for line in &lines {
            println!("{line}");
        }
        println!("worst: {worst:.3} ms (budget {} ms, the median of {} timings each)", search::SPEED_BUDGET_MS, search::SPEED_RUNS);
        std::process::exit(if worst < search::SPEED_BUDGET_MS { 0 } else { 1 });
    }
    if args.iter().any(|a| a == "--ruler-speed") {
        let (lines, worst) = ruler::logic::speed_report();
        for (what, ms) in &lines {
            println!("{ms:>8.3} ms  {what}");
        }
        println!("worst: {worst:.3} ms");
        std::process::exit(0);
    }
    if args.iter().any(|a| a == "--rename-speed") {
        let (lines, peak) = rename::speed_report();
        for (what, ms) in &lines {
            println!("{ms:>10.3} ms  {what}");
        }
        println!("peak memory: {peak} KB");
        // for bench.sh: the times in microseconds, then the peak memory
        let us: Vec<String> = lines.iter().map(|(_, ms)| format!("{:.0}", ms * 1000.0)).collect();
        println!("numbers: {} {peak}", us.join(" "));
        std::process::exit(0);
    }
    if args.iter().any(|a| a == "--qr-speed") {
        let lines = qrunner::speed_report();
        for (what, ms) in &lines {
            println!("{ms:>10.3} ms  {what}");
        }
        // for bench.sh: the times in microseconds
        let us: Vec<String> = lines.iter().map(|(_, ms)| format!("{:.0}", ms * 1000.0)).collect();
        println!("numbers: {}", us.join(" "));
        std::process::exit(0);
    }
    if args.iter().any(|a| a == "--update") {
        std::process::exit(update::cli(args.iter().any(|a| a == "--dry-run")));
    }
    let autostart = args.iter().any(|arg| arg == "--start-hidden" || arg == "--minimized");
    let pick_now = args.iter().any(|arg| arg == "--pick");
    let extract_now = args.iter().any(|arg| arg == "--extract");
    let measure_now = args.iter().any(|arg| arg == "--measure");
    let screenshot_now = args.iter().any(|arg| arg == "--screenshot");
    let resize_job = menu_job(&all_args, &std::env::current_dir().unwrap_or_default());

    let _instance_lock = match single_instance::acquire() {
        single_instance::Lock::TakenByAnother => {
            // an autostart launch while a copy runs exits quietly
            if let Some((action, files)) = &resize_job {
                if let Err(err) = single_instance::send_resize(action, files) {
                    eprintln!("Archtoys is already running, but it didn't answer: {err}");
                }
            } else if !autostart {
                let method = if pick_now {
                    "Pick"
                } else if extract_now {
                    "Extract"
                } else if measure_now {
                    "Measure"
                } else if screenshot_now {
                    "Screenshot"
                } else {
                    "Show"
                };
                if let Err(err) = single_instance::send(method) {
                    eprintln!("Archtoys is already running, but it didn't answer: {err}");
                }
            }
            return Ok(());
        }
        lock => lock,
    };
    // only the running app (not a CLI tool or second launch) keeps messages for Report a problem
    diagnostics::keep_recent_messages();
    // `--pick` and the like with no copy running start in the tray, then act like the hotkey
    let start_hidden = autostart || pick_now || extract_now || measure_now || screenshot_now || resize_job.is_some();

    // each picker window opens full screen on its own monitor (freeze.rs)
    slint::BackendSelector::new().backend_name("winit".into()).with_winit_window_attributes_hook(freeze::window_attributes).select()?;
    let ui = AppWindow::new()?;

    // app_id / WM_CLASS must match the desktop file or the icon is generic. After new(), before show.
    // A Flatpak's desktop file is named after its id (flatpak-builder renames it).
    let app_id = sandbox::flatpak_id().unwrap_or_else(|| "archtoys".into());
    if let Err(err) = slint::set_xdg_app_id(app_id.as_str()) {
        eprintln!("app id: couldn't set it: {err:?}");
    }
    ui.global::<Skin>().set_real_shadows(!cpu_drawn());
    ui.global::<Keys>().on_split(|hotkey| {
        let keys: Vec<slint::SharedString> = hotkey_keys(&hotkey).into_iter().map(Into::into).collect();
        slint::ModelRc::new(slint::VecModel::from(keys))
    });
    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    ui.set_search_names(ui_state::search_names().into());
    // v1.2.0's unpacked index in ~/.cache: removed beside the start, never in its way
    std::thread::spawn(name_index::forget_unpacked);
    if start_hidden {
        apply_hidden_startup_state(&ui);
    }
    let ui_handle = ui.as_weak();

    // The tray host may start after us (autostart at login): wait, or a hidden start
    // has no way back (issue #7). The dot is logo pink until a color is shown.
    let tray = tray::AppTray { ui: ui_handle.clone(), dot: (0xff, 0x2e, 0x93), awake: None, awake_screen: true }.assume_sni_available(true);
    match tray.spawn() {
        Ok(handle) => tray::install(handle),
        Err(err) => eprintln!("tray: failed to spawn: {err:?}"),
    }

    // no saved history: a default row, never an empty one
    let history_store: HistoryStore = Arc::new(Mutex::new(vec![(229, 57, 53), (203, 182, 172), (85, 85, 85)]));
    ui_state::install_models(&ui);
    editor::install(&ui);

    let mut start_color = (203, 182, 172);
    if let Some(cfg) = load_config() {
        apply_config(&ui, &history_store, &cfg);
        if let Some([r, g, b]) = cfg.last_color {
            start_color = (r, g, b);
        }
    }
    // the keyring's history key, asked early and off the UI thread (vault.rs), only when a
    // history will be read or written (v1.3.2): Text Extractor on, or a history saved before
    let data = ocr::lang::app_data_dir();
    if ocr::enabled() || ["text-history.atv", "qrunner-history.atv"].iter().any(|f| data.join(f).exists()) {
        std::thread::spawn(|| {
            vault::key();
        });
    }
    // the GNOME helper lets captures leave the pointer out, the window keep its place
    gnome::startup();
    {
        let desktop = ui.global::<Desktop>();
        desktop.set_helper(gnome::state() as i32);
        desktop.set_no_cursor_possible(picker::no_cursor_possible());
        desktop.set_card(gnome::state() == gnome::OFF && !gnome::card_shown());
    }
    if ui.get_setting_hotkey().trim().is_empty() {
        ui.set_setting_hotkey(DEFAULT_HOTKEY_TEXT.into());
    }
    if ui.get_setting_text_hotkey().trim().is_empty() {
        ui.set_setting_text_hotkey(DEFAULT_TEXT_HOTKEY_TEXT.into());
    }
    if ui.get_setting_ruler_hotkey().trim().is_empty() {
        ui.set_setting_ruler_hotkey(DEFAULT_RULER_HOTKEY_TEXT.into());
    }
    if ui.get_setting_screenshot_hotkey().trim().is_empty() {
        ui.set_setting_screenshot_hotkey(DEFAULT_SCREENSHOT_HOTKEY_TEXT.into());
    }
    // a Flatpak asks the desktop's Background portal, only when the switch changes
    if sandbox::flatpak_id().is_none() {
        sync_autostart_entry(ui.get_setting_autostart());
    }
    {
        let (save_ui, save_history) = (ui_handle.clone(), history_store.clone());
        ocr::install_ui(&ui, move || {
            if let Some(ui) = save_ui.upgrade() {
                persist_config(&ui, &save_history);
            }
        });
        let (save_ui, save_history) = (ui_handle.clone(), history_store.clone());
        ruler::install(&ui, &history_store, move || {
            if let Some(ui) = save_ui.upgrade() {
                persist_config(&ui, &save_history);
            }
        });
        let (save_ui, save_history) = (ui_handle.clone(), history_store.clone());
        fontfind::page::wire(&ui, &history_store, move || {
            if let Some(ui) = save_ui.upgrade() {
                persist_config(&ui, &save_history);
            }
        });
        let (save_ui, save_history) = (ui_handle.clone(), history_store.clone());
        resize::install(&ui, move || {
            if let Some(ui) = save_ui.upgrade() {
                persist_config(&ui, &save_history);
            }
        });
        resize::refresh_menus();
        let (save_ui, save_history) = (ui_handle.clone(), history_store.clone());
        rename::install(&ui, move || {
            if let Some(ui) = save_ui.upgrade() {
                persist_config(&ui, &save_history);
            }
        });
        rename::refresh_menus();
        let (save_ui, save_history) = (ui_handle.clone(), history_store.clone());
        locksmith::install(&ui, move || {
            if let Some(ui) = save_ui.upgrade() {
                persist_config(&ui, &save_history);
            }
        });
        locksmith::refresh_menus();
        let (save_ui, save_history) = (ui_handle.clone(), history_store.clone());
        awake::install(&ui, move || {
            if let Some(ui) = save_ui.upgrade() {
                persist_config(&ui, &save_history);
            }
        });
        let (save_ui, save_history) = (ui_handle.clone(), history_store.clone());
        qrunner::install(&ui, move || {
            if let Some(ui) = save_ui.upgrade() {
                persist_config(&ui, &save_history);
            }
        });
        let (save_ui, save_history) = (ui_handle.clone(), history_store.clone());
        zones::install(&ui, move || {
            if let Some(ui) = save_ui.upgrade() {
                persist_config(&ui, &save_history);
            }
        });
        let (save_ui, save_history) = (ui_handle.clone(), history_store.clone());
        update::page::install(&ui, move || {
            if let Some(ui) = save_ui.upgrade() {
                persist_config(&ui, &save_history);
            }
        });
    }

    // --- Global hotkeys ---
    let trigger: hotkey::Trigger = {
        let ui_weak = Mutex::new(ui_handle.clone());
        let history = history_store.clone();
        Arc::new(move || {
            let history = history.clone();
            let _ = ui_weak.lock().unwrap().upgrade_in_event_loop(move |ui| {
                if ui.get_page() != 1 {
                    ui.invoke_go(1);
                }
                start_picker(&ui, history, PickerSource::Hotkey);
            });
        })
    };
    let extract_trigger: hotkey::Trigger = {
        let ui_weak = Mutex::new(ui_handle.clone());
        Arc::new(move || {
            let _ = ui_weak.lock().unwrap().upgrade_in_event_loop(|ui| ocr::start_capture(&ui));
        })
    };
    let measure_trigger: hotkey::Trigger = {
        let ui_weak = Mutex::new(ui_handle.clone());
        Arc::new(move || {
            let _ = ui_weak.lock().unwrap().upgrade_in_event_loop(|ui| {
                if ui.get_page() != 3 {
                    ui.invoke_go(3);
                }
                ruler::start(&ui);
            });
        })
    };
    // ignored while the Micro-toy is switched off
    let screenshot_trigger: hotkey::Trigger = {
        let ui_weak = Mutex::new(ui_handle.clone());
        Arc::new(move || {
            let _ = ui_weak.lock().unwrap().upgrade_in_event_loop(|ui| ocr::capture::start_screenshot(&ui));
        })
    };
    let on_status: hotkey::StatusCallback = {
        let ui_weak = Mutex::new(ui_handle.clone());
        Arc::new(move |status: HotkeyStatus| {
            let _ = ui_weak.lock().unwrap().upgrade_in_event_loop(move |ui| match status {
                HotkeyStatus::SystemManaged(descriptions) => {
                    diagnostics::set_hotkey("desktop portal (GlobalShortcuts)");
                    ui.set_hotkey_system_managed(true);
                    ui.set_hotkey_display(descriptions.first().cloned().unwrap_or_default().into());
                    ui.set_text_hotkey_display(descriptions.get(1).cloned().unwrap_or_default().into());
                    ui.set_ruler_hotkey_display(descriptions.get(2).cloned().unwrap_or_default().into());
                    ui.set_screenshot_hotkey_display(descriptions.get(3).cloned().unwrap_or_default().into());
                }
                HotkeyStatus::Micro(3, description) => ui.set_screenshot_hotkey_display(description.into()),
                HotkeyStatus::Micro(..) => {}
                HotkeyStatus::AppManaged => {
                    diagnostics::set_hotkey("X11 (global-hotkey)");
                    ui.set_hotkey_system_managed(false);
                }
            });
        })
    };
    let shortcuts = vec![
        Shortcut {
            id: "pick-color",
            description: "Pick a color (Archtoys)",
            text: ui.get_setting_hotkey().to_string(),
            default: DEFAULT_HOTKEY_TEXT,
            trigger: trigger.clone(),
            micro: false,
            active: true,
        },
        Shortcut {
            id: "extract-text",
            description: "Extract text from the screen (Archtoys)",
            text: ui.get_setting_text_hotkey().to_string(),
            default: DEFAULT_TEXT_HOTKEY_TEXT,
            trigger: extract_trigger.clone(),
            micro: false,
            active: true,
        },
        Shortcut {
            id: "measure",
            description: "Measure on the screen (Archtoys)",
            text: ui.get_setting_ruler_hotkey().to_string(),
            default: DEFAULT_RULER_HOTKEY_TEXT,
            trigger: measure_trigger.clone(),
            micro: false,
            active: true,
        },
        Shortcut {
            id: "screenshot",
            description: "Screenshot to clipboard (Archtoys)",
            text: ui.get_setting_screenshot_hotkey().to_string(),
            default: DEFAULT_SCREENSHOT_HOTKEY_TEXT,
            trigger: screenshot_trigger.clone(),
            micro: true,
            active: ui.get_setting_micro_screenshot(),
        },
    ];
    let (hotkey_service, hotkey_texts) = HotkeyService::start(shortcuts, on_status);

    // later launches ask this copy to show itself, or to pick (`--pick`)
    let show: hotkey::Trigger = {
        let ui_weak = Mutex::new(ui_handle.clone());
        Arc::new(move || {
            let _ = ui_weak.lock().unwrap().upgrade_in_event_loop(|ui| bring_to_front(&ui));
        })
    };
    let resize_trigger: single_instance::ResizeTrigger = {
        let ui_weak = Mutex::new(ui_handle.clone());
        Arc::new(move |action: String, files: Vec<String>| {
            let _ = ui_weak.lock().unwrap().upgrade_in_event_loop(move |_ui| {
                if action == "rename" {
                    rename::start(files)
                } else if action == "locksmith" {
                    locksmith::start(files)
                } else {
                    resize::start(&action, files)
                }
            });
        })
    };
    // the GNOME helper's tray menu, and its hello when it sees Archtoys start
    let tray_trigger: single_instance::TrayTrigger = {
        let ui_weak = Mutex::new(ui_handle.clone());
        Arc::new(move |action: String, value: i32| {
            let _ = ui_weak.lock().unwrap().upgrade_in_event_loop(move |ui| match action.as_str() {
                "open" => ui_state::show_window(&ui),
                "extract" => ocr::start_capture(&ui),
                "awake-start" => awake::tray_start(value),
                "awake-add" => awake::tray_add(value),
                "awake-stop" => awake::tray_stop(),
                "awake-screen" => awake::tray_screen(value != 0),
                // GNOME helper: the Caffeine extension is installed (1) or not (0)
                "caffeine" => awake::caffeine_seen(value != 0),
                "quit" => {
                    slint::quit_event_loop().ok();
                }
                "hello" => {
                    tray::resend();
                    awake::send_tile();
                    zones::sync_desktop();
                    if kwin::available() {
                        if let Err(err) = kwin::remember_main_window() {
                            eprintln!("window: the GNOME helper can't put the window back where it was ({err})");
                        }
                    }
                }
                other => eprintln!("tray: unknown action {other:?}"),
            });
        })
    };
    let _remote = single_instance::serve(
        show,
        trigger.clone(),
        extract_trigger.clone(),
        measure_trigger.clone(),
        screenshot_trigger.clone(),
        resize_trigger.clone(),
        tray_trigger,
    );
    zones::sync_desktop();
    if let Some((action, files)) = resize_job {
        resize_trigger(action, files);
    }
    if pick_now {
        trigger();
    }
    if extract_now {
        extract_trigger();
    }
    if measure_now {
        measure_trigger();
    }
    if screenshot_now {
        screenshot_trigger();
    }
    let hotkey_service = Rc::new(hotkey_service);
    let active_hotkey_texts = Rc::new(RefCell::new(hotkey_texts.clone()));
    ui.set_setting_hotkey(hotkey_texts[0].clone().into());
    ui.set_setting_text_hotkey(hotkey_texts[1].clone().into());
    ui.set_setting_ruler_hotkey(hotkey_texts[2].clone().into());
    ui.set_setting_screenshot_hotkey(hotkey_texts[3].clone().into());

    sync_history_model(&ui, &history_store);
    update_ui_colors(&ui, start_color);

    let settings_ui = ui_handle.clone();
    let settings_history = history_store.clone();
    ui.on_settings_changed(move || {
        if let Some(ui) = settings_ui.upgrade() {
            picker::NO_CURSOR.store(ui.global::<Desktop>().get_no_cursor(), std::sync::atomic::Ordering::Relaxed);
            ui_state::refresh_rows(&ui); // names on or off
            spread_still(ui.get_setting_reduce_motion());
            persist_config(&ui, &settings_history);
            sync_autostart_entry(ui.get_setting_autostart());
        }
    });

    let hotkey_ui = ui_handle.clone();
    let hotkey_history = history_store.clone();
    let hotkey_service_apply = hotkey_service.clone();
    ui.on_hotkey_captured(move |key_text, ctrl, alt, shift, meta| {
        let Some(ui) = hotkey_ui.upgrade() else {
            return;
        };
        // which toy's hotkey was being recorded
        let index = ui.get_hotkey_target().clamp(0, 3) as usize;
        let result = build_hotkey_from_capture(&key_text, ctrl, alt, shift, meta)
            .and_then(|candidate| hotkey_service_apply.change(index, &candidate));
        let set = |ui: &AppWindow, text: String| match index {
            0 => ui.set_setting_hotkey(text.into()),
            1 => ui.set_setting_text_hotkey(text.into()),
            2 => ui.set_setting_ruler_hotkey(text.into()),
            _ => ui.set_setting_screenshot_hotkey(text.into()),
        };
        match result {
            Ok(text) => {
                active_hotkey_texts.borrow_mut()[index] = text.clone();
                set(&ui, text);
                persist_config(&ui, &hotkey_history);
            }
            Err(err) => {
                eprintln!("hotkey: {err}");
                show_message(&ui, &err);
                set(&ui, active_hotkey_texts.borrow()[index].clone());
            }
        }
    });

    // a Micro-toy switched on or off (on Home or in Settings)
    let micro_ui = ui_handle.clone();
    let micro_history = history_store.clone();
    let micro_service = hotkey_service.clone();
    ui.on_micro_toggled(move |on| {
        let Some(ui) = micro_ui.upgrade() else { return };
        ui.set_setting_micro_screenshot(on);
        micro_service.set_active(3, on);
        if on {
            kwin::keep_clipboard_images();
        }
        persist_config(&ui, &micro_history);
    });

    let open_settings_service = hotkey_service.clone();
    ui.on_open_hotkey_settings(move || open_settings_service.open_system_settings());

    let refresh_service = hotkey_service.clone();
    let refresh_ui = ui_handle.clone();
    ui.on_settings_opened(move || {
        refresh_service.refresh();
        if let Some(ui) = refresh_ui.upgrade() {
            ocr::page_shown(&ui); // the engine and languages in Text Extractor's settings
            ui.set_several_screens(window::screen_count(&ui) > 1); // offers the ruler's "Across screens"
        }
    });

    // --- GNOME helper: its card and Settings row ---
    let (g_ui, g_history) = (ui_handle.clone(), history_store.clone());
    ui.global::<Desktop>().on_turn_on(move || {
        let Some(ui) = g_ui.upgrade() else { return };
        let desktop = ui.global::<Desktop>();
        let result = gnome::install();
        desktop.set_helper(gnome::state() as i32);
        match result {
            Ok(()) => {
                desktop.set_message("".into());
                desktop.set_card(false);
                gnome::set_card_shown(true);
                persist_config(&ui, &g_history);
                gnome::log_out();
            }
            Err(err) => {
                eprintln!("GNOME helper: {err}");
                desktop.set_message(err.into());
            }
        }
    });
    ui.global::<Desktop>().on_log_out(gnome::log_out);
    let (g_ui, g_history) = (ui_handle.clone(), history_store.clone());
    ui.global::<Desktop>().on_card_closed(move || {
        let Some(ui) = g_ui.upgrade() else { return };
        ui.global::<Desktop>().set_card(false);
        gnome::set_card_shown(true);
        persist_config(&ui, &g_history);
    });

    // --- The frame: sidebar, pages ---
    let w_ui = ui_handle.clone();
    ui.on_window_move(move || {
        if let Some(ui) = w_ui.upgrade() {
            window::start_move(&ui);
        }
    });
    // GNOME on Wayland: Archtoys' own frame (window.rs)
    ui.set_own_frame(window::own_frame());
    let w_ui = ui_handle.clone();
    ui.on_window_minimize(move || {
        if let Some(ui) = w_ui.upgrade() {
            window::minimize(&ui);
        }
    });
    let w_ui = ui_handle.clone();
    ui.on_window_maximize(move || {
        if let Some(ui) = w_ui.upgrade() {
            window::toggle_maximized(&ui);
        }
    });
    let w_ui = ui_handle.clone();
    ui.on_window_close(move || {
        if let Some(ui) = w_ui.upgrade() {
            window::close(&ui);
        }
    });
    let w_ui = ui_handle.clone();
    ui.on_window_resize(move |edge| {
        if let Some(ui) = w_ui.upgrade() {
            window::start_resize(&ui, edge);
        }
    });
    let (w_ui, w_history) = (ui_handle.clone(), history_store.clone());
    ui.on_page_changed(move |page| {
        if let Some(ui) = w_ui.upgrade() {
            match page {
                0 => ocr::ensure_history(&ui), // Home shows the latest text
                2 => ocr::page_shown(&ui),
                3 => ruler::page_shown(&ui),
                4 => awake::ask_clock(),
                6 => qrunner::page_shown(),
                _ => {}
            }
            persist_config(&ui, &w_history); // reopen on this page
        }
    });
    ui.on_open_link(|url| open_link(&url));
    ui.on_open_licenses(open_licenses);

    // --- Each toy's page ---
    picker::page::wire(&ui, &history_store);
    ocr::page::wire(&ui);
    ruler::page::wire(&ui, &history_store);

    let report_ui = ui_handle.clone();
    ui.on_report_problem(move || {
        // no screen names in the report
        let screens = report_ui
            .upgrade()
            .map(|ui| {
                use slint::winit_030::WinitWindowAccessor;
                let list = ui.window().with_winit_window(|w| {
                    w.available_monitors()
                        .map(|m| ((m.position().x, m.position().y), (m.size().width, m.size().height), m.scale_factor()))
                        .collect::<Vec<_>>()
                });
                diagnostics::Screens {
                    screens: list.map(diagnostics::screens_line).unwrap_or_else(|| "unknown".into()),
                    scale: ui.window().scale_factor(),
                }
            })
            .unwrap_or(diagnostics::Screens { screens: "unknown".into(), scale: 1.0 });
        if let Err(err) = diagnostics::open_issue_page(&screens) {
            eprintln!("report: couldn't open the browser: {err}");
            if let Some(ui) = report_ui.upgrade() {
                show_message(&ui, "No browser found. Report at github.com/Mujtaba1i/Archtoys/issues");
            }
        }
    });

    let coffee_ui = ui_handle.clone();
    ui.on_buy_coffee(move || {
        if let Err(err) = launch::open_support_page() {
            eprintln!("support: couldn't open the browser: {err}");
            if let Some(ui) = coffee_ui.upgrade() {
                show_message(&ui, "No browser found. Support Archtoys at mujtaba1i.github.io/Archtoys/support");
            }
        }
    });

    let ui_close = ui_handle.clone();
    let close_history = history_store.clone();
    ui.window().on_close_requested(move || {
        if let Some(ui) = ui_close.upgrade() {
            if ui.get_setting_minimize_tray() {
                ui_state::hide_window(&ui);
                return slint::CloseRequestResponse::KeepWindowShown;
            }
            persist_config(&ui, &close_history);
        }
        slint::quit_event_loop().ok();
        slint::CloseRequestResponse::HideWindow
    });

    // on Wayland KWin (or the GNOME helper) puts the window back where it was
    if kwin::available() {
        if let Err(err) = kwin::remember_main_window() {
            eprintln!("window: the desktop can't put the window back where it was ({err})");
        }
    }
    if !start_hidden {
        ui.show()?;
        ui_state::restore_size(&ui);
        zones::refresh_when_shown(&ui);
    }

    // reopened on Text Extractor or Home: load its text once the window is up
    let late_ui = ui_handle.clone();
    slint::Timer::single_shot(Duration::from_secs(1), move || {
        if let Some(ui) = late_ui.upgrade() {
            match ui.get_page() {
                0 => ocr::ensure_history(&ui),
                2 => ocr::page_shown(&ui),
                3 => ruler::page_shown(&ui),
                4 => awake::ask_clock(),
                6 => qrunner::page_shown(),
                _ => {}
            }
        }
    });

    // what starting up needed and freed (fonts, the first frames)
    slint::Timer::single_shot(Duration::from_secs(3), ui_state::return_free_memory);

    let result = slint::run_event_loop_until_quit();
    // quit from the tray: save the window size too
    persist_config(&ui, &history_store);
    drop(hotkey_service);
    result
}
