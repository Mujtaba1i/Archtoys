//! Settings file (~/.config/archtoys-color-picker/config.json) and the
//! autostart entry (~/.config/autostart/archtoys.desktop).

use crate::color::Rgb;
use crate::formats::{FormatEntry, FormatList};
use crate::hotkey::DEFAULT_HOTKEY_TEXT;
use crate::{AppWindow, Skin};
use serde::{Deserialize, Serialize};
use slint::ComponentHandle;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub type HistoryStore = Arc<Mutex<Vec<Rgb>>>;

/// "Skip this version", read by the update check on its own thread.
static UPDATE_SKIPPED: Mutex<String> = Mutex::new(String::new());

pub fn update_skipped() -> String {
    UPDATE_SKIPPED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn set_update_skipped(version: &str) {
    *UPDATE_SKIPPED.lock().unwrap_or_else(|e| e.into_inner()) = version.to_string();
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// "light", "dark" or "system". The old `dark_mode` switch is not carried over.
    pub theme: String,
    pub card_gradient: bool,
    /// None in configs from before v0.5.0: then the old NAME format decides.
    pub show_name: Option<bool>,
    pub setting_minimize: bool,
    #[serde(default = "default_true")]
    pub setting_minimize_tray: bool,
    pub setting_autocopy: bool,
    pub setting_autostart: bool,
    pub setting_hotkey: String,
    pub history: Vec<[u8; 3]>,
    /// Shown formats in order (empty = defaults).
    pub formats: Vec<FormatEntry>,
    pub last_color: Option<[u8; 3]>,
    /// logical pixels
    pub window_size: Option<[u32; 2]>,
    pub editor_compare: bool,
    /// Cancel forgets the edit (off: it keeps it, like clicking outside).
    #[serde(default = "default_true")]
    pub editor_cancel_forgets: bool,
    /// Keep the edit after a restart (then `editor_saved` holds it).
    pub editor_keep: bool,
    /// A new selected color starts the edit fresh.
    #[serde(default = "default_true")]
    pub editor_reset_on_new_color: bool,
    pub editor_saved: Option<crate::editor::SavedEdit>,
    /// x, y, width, height (KDE Wayland from KWin, GNOME Wayland from the helper)
    pub window_geometry: Option<[i32; 4]>,
    /// for Report a problem
    pub last_picker: Option<String>,
    /// 0 Home, 1 Color Picker, 2 Text Extractor. None (before v0.7.0) opens Home.
    pub last_page: Option<i32>,
    /// Text Extractor turned on (Tesseract installed by Archtoys)
    pub text_enabled: bool,
    /// Last Tesseract update check: Unix seconds and result (1 up to date, 2 an update).
    pub text_update_check: Option<(u64, i32)>,
    pub text_hotkey: String,
    /// off: copy and close at once
    #[serde(default = "default_true")]
    pub text_tools: bool,
    /// Minimize for a capture and stay minimized afterwards.
    pub text_stay_minimized: bool,
    /// off: join the lines of a paragraph
    #[serde(default = "default_true")]
    pub text_keep_lines: bool,
    /// Ruler: `ruler_start` 0 the last mode, else 1 Bounds to 4 Vertical. `ruler_mode` 0 Bounds
    /// to 3 Vertical. `ruler_buttons`: − and + instead of the scroll wheel. Units 0 px, 1 cm, 2 in.
    #[serde(default = "default_ruler_hotkey")]
    pub ruler_hotkey: String,
    pub ruler_start: i32,
    #[serde(default = "default_ruler_mode")]
    pub ruler_mode: i32,
    #[serde(default = "default_ruler_tolerance")]
    pub ruler_tolerance: i32,
    pub ruler_buttons: bool,
    pub ruler_units: i32,
    /// a measure may go on past its screen's edge (only offered with several screens)
    pub ruler_cross: bool,
    /// sizes in logical pixels instead of screen pixels, each screen at its own scale
    pub ruler_logical: bool,
    /// the font finder may download fonts: None until the first-time card is answered
    pub font_online: Option<bool>,
    /// fewer moving things (the font search shows its best guess instead of every font)
    pub reduce_motion: bool,
    /// the glow behind the window
    pub aurora: bool,
    /// the Screenshot to clipboard Micro-toy
    pub micro_screenshot: bool,
    #[serde(default = "default_screenshot_hotkey")]
    pub screenshot_hotkey: String,
    /// check for a new version once a day
    #[serde(default = "default_true")]
    pub update_check: bool,
    /// the version the user chose to skip ("" = none)
    pub update_skipped: String,
    /// Awake keeps the screen on too
    #[serde(default = "default_true")]
    pub awake_screen_on: bool,
    /// Image Resizer is on: ImageMagick is there and the menus are added
    pub resize_on: bool,
    /// Image Resizer's saved Custom... setups
    pub resize_presets: Vec<crate::resize::Preset>,
    /// Image Resizer: a notification when a job is done
    #[serde(default = "default_true")]
    pub resize_notify: bool,
    /// FancyZones: the layouts, each screen's one, the key
    pub zones: crate::zones::Settings,
    /// PowerRename: on, its Settings, saved and recent searches, the last options
    pub rename: crate::rename::Settings,
    /// File Locksmith: on, and Home's New tag
    pub locksmith: crate::locksmith::Settings,
    /// QRunner: its Settings, the Create tab's choices, when ha.mr last answered
    pub qrunner: crate::qrunner::Settings,
    /// Captures leave the mouse pointer out where they can
    #[serde(default = "default_true")]
    pub capture_no_cursor: bool,
    /// GNOME's first-start card about the helper was shown
    pub gnome_card_shown: bool,
    /// The magnifier: how many screen pixels one picked pixel takes
    #[serde(default = "default_zoom")]
    pub picker_zoom: i32,
    /// The two colors the Compare card checks the color against
    #[serde(default = "default_compare")]
    pub compare_colors: [[u8; 3]; 2],
    /// Home shows what each toy does under its name (off: only names and how to start them)
    pub show_descriptions: bool,
    /// Awake's GNOME Quick Settings tile shown next to the Caffeine extension's own
    pub awake_tile_with_caffeine: bool,
    /// the note that Awake's tile is hidden next to Caffeine was given (once)
    pub awake_caffeine_told: bool,
}

fn default_compare() -> [[u8; 3]; 2] {
    [[255, 255, 255], [0, 0, 0]]
}

fn default_zoom() -> i32 {
    crate::picker::MAGNIFIER_ZOOM
}

fn default_screenshot_hotkey() -> String {
    crate::hotkey::DEFAULT_SCREENSHOT_HOTKEY_TEXT.to_string()
}

fn default_ruler_hotkey() -> String {
    crate::hotkey::DEFAULT_RULER_HOTKEY_TEXT.to_string()
}

fn default_ruler_mode() -> i32 {
    1 // Spacing
}

fn default_ruler_tolerance() -> i32 {
    30
}

fn default_true() -> bool {
    true
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: "system".to_string(),
            card_gradient: false,
            show_name: None,
            setting_minimize: false,
            setting_minimize_tray: true,
            setting_autocopy: false,
            setting_autostart: false,
            setting_hotkey: DEFAULT_HOTKEY_TEXT.to_string(),
            history: vec![],
            formats: vec![],
            last_color: None,
            window_size: None,
            editor_compare: false,
            editor_cancel_forgets: true,
            editor_keep: false,
            editor_reset_on_new_color: true,
            editor_saved: None,
            window_geometry: None,
            last_picker: None,
            last_page: None,
            text_enabled: false,
            text_update_check: None,
            text_hotkey: crate::hotkey::DEFAULT_TEXT_HOTKEY_TEXT.to_string(),
            text_tools: true,
            text_stay_minimized: false,
            text_keep_lines: true,
            ruler_hotkey: default_ruler_hotkey(),
            ruler_start: 0,
            ruler_mode: default_ruler_mode(),
            ruler_tolerance: default_ruler_tolerance(),
            ruler_buttons: false,
            ruler_units: 0,
            ruler_cross: false,
            ruler_logical: false,
            font_online: None,
            reduce_motion: false,
            aurora: false,
            micro_screenshot: false,
            screenshot_hotkey: default_screenshot_hotkey(),
            update_check: true,
            update_skipped: String::new(),
            awake_screen_on: true,
            resize_on: false,
            resize_presets: Vec::new(),
            resize_notify: true,
            rename: crate::rename::Settings::default(),
            locksmith: crate::locksmith::Settings::default(),
            qrunner: crate::qrunner::Settings::default(),
            zones: crate::zones::Settings::default(),
            capture_no_cursor: true,
            gnome_card_shown: false,
            picker_zoom: default_zoom(),
            compare_colors: default_compare(),
            show_descriptions: false,
            awake_tile_with_caffeine: false,
            awake_caffeine_told: false,
        }
    }
}

fn config_base_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_CONFIG_HOME") {
        return PathBuf::from(dir);
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config");
    }
    PathBuf::from(".")
}

fn config_path() -> PathBuf {
    config_base_dir().join("archtoys-color-picker").join("config.json")
}

fn autostart_path() -> PathBuf {
    config_base_dir().join("autostart").join("archtoys.desktop")
}

/// `program`: sandbox::launch_command() (v1.2.0: the AppImage and tarball aren't on PATH).
fn autostart_entry_contents(program: &[String]) -> String {
    let exec = crate::resize::menus::desktop_words(program);
    format!(
        "[Desktop Entry]\nType=Application\nName=Archtoys\nComment=System-wide color picker\nExec={exec} --minimized\n\
         Icon=archtoys\nTerminal=false\nStartupNotify=false\nStartupWMClass=archtoys\nCategories=Graphics;Utility;\n\
         X-GNOME-Autostart-enabled=true\n"
    )
}

pub fn sync_autostart_entry(enabled: bool) {
    if crate::sandbox::flatpak_id().is_some() {
        crate::sandbox::request_autostart(enabled);
        return;
    }
    let path = autostart_path();
    if enabled {
        if let Some(parent) = path.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                eprintln!("autostart: create dir failed: {err:?}");
                return;
            }
        }
        if let Err(err) = fs::write(&path, autostart_entry_contents(&crate::sandbox::launch_command())) {
            eprintln!("autostart: write failed: {err:?}");
        }
    } else if let Err(err) = fs::remove_file(&path) {
        if err.kind() != ErrorKind::NotFound {
            eprintln!("autostart: remove failed: {err:?}");
        }
    }
}

pub fn load_config() -> Option<AppConfig> {
    let data = fs::read_to_string(config_path()).ok()?;
    parse_config(&data)
}

/// A setting that makes no sense (wrong type, out of range) falls back to its default alone,
/// inside groups and lists too. Not JSON at all: None, so everything starts from the defaults.
fn parse_config(data: &str) -> Option<AppConfig> {
    if let Ok(cfg) = serde_json::from_str(data) {
        return Some(cfg);
    }
    let fields @ serde_json::Value::Object(_) = serde_json::from_str(data).ok()? else { return None };
    serde_json::from_value(sensible_part(&mut Vec::new(), fields)).ok()
}

/// Where a value is in the config: under a key, or in a list.
enum At {
    Key(String),
    Item,
}

/// A config with only `value`, where `path` says (in a list, its only item).
fn alone(path: &[At], value: serde_json::Value) -> serde_json::Value {
    path.iter().rev().fold(value, |v, at| match at {
        At::Key(key) => serde_json::Value::Object([(key.clone(), v)].into_iter().collect()),
        At::Item => serde_json::Value::Array(vec![v]),
    })
}

/// Each key and list item that fails alone is looked into the same way,
/// and left out (its default) when it still fails.
fn sensible_part(path: &mut Vec<At>, value: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    let mut keep = |at: At, v: Value| -> Option<Value> {
        path.push(at);
        let fits = |p: &[At], v: &Value| serde_json::from_value::<AppConfig>(alone(p, v.clone())).is_ok();
        let v = if fits(path, &v) { Some(v) } else { Some(sensible_part(path, v)).filter(|v| fits(path, v)) };
        if v.is_none() {
            let name: Vec<&str> = path.iter().map(|a| if let At::Key(k) = a { k.as_str() } else { "[]" }).collect();
            eprintln!("config: the setting \"{}\" made no sense, so it's back to its default", name.join("."));
        }
        path.pop();
        v
    };
    match value {
        Value::Object(fields) => Value::Object(fields.into_iter().filter_map(|(k, v)| Some((k.clone(), keep(At::Key(k), v)?))).collect()),
        Value::Array(items) => Value::Array(items.into_iter().filter_map(|v| keep(At::Item, v)).collect()),
        other => other,
    }
}

fn save_config(cfg: &AppConfig) {
    let path = config_path();
    if let Some(parent) = path.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            eprintln!("config: create dir failed: {err:?}");
            return;
        }
    }
    match serde_json::to_string_pretty(cfg) {
        Ok(data) => {
            if let Err(err) = write_atomic(&path, data.as_bytes()) {
                eprintln!("config: write failed: {err:?}");
            }
        }
        Err(err) => eprintln!("config: serialize failed: {err:?}"),
    }
}

/// A crash or power cut mid-save leaves either the old file or the new one.
pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    let mut file = fs::File::create(&tmp)?;
    file.write_all(data)?;
    file.sync_all()?;
    fs::rename(&tmp, path)
}

fn snapshot_config(ui: &AppWindow, history_store: &HistoryStore) -> AppConfig {
    let skin = ui.global::<Skin>();
    let history = {
        let guard = history_store.lock().unwrap();
        guard.iter().map(|(r, g, b)| [*r, *g, *b]).collect()
    };
    AppConfig {
        theme: ["light", "dark", "system"][skin.get_theme().clamp(0, 2) as usize].to_string(),
        card_gradient: ui.get_setting_card_gradient(),
        show_name: Some(ui.get_setting_show_name()),
        setting_minimize: ui.get_setting_minimize(),
        setting_minimize_tray: ui.get_setting_minimize_tray(),
        setting_autocopy: ui.get_setting_autocopy(),
        setting_autostart: ui.get_setting_autostart(),
        setting_hotkey: ui.get_setting_hotkey().to_string(),
        history,
        formats: crate::ui_state::formats().to_saved(),
        last_color: {
            let (r, g, b) = crate::ui_state::committed_rgb();
            Some([r, g, b])
        },
        window_size: crate::ui_state::window_size(ui).map(|(w, h)| [w, h]),
        editor_compare: ui.get_setting_editor_compare(),
        editor_cancel_forgets: ui.get_setting_editor_cancel_forgets(),
        editor_keep: ui.get_setting_editor_keep(),
        editor_reset_on_new_color: ui.get_setting_editor_reset(),
        editor_saved: crate::editor::saved(ui),
        window_geometry: crate::kwin::geometry(),
        last_picker: crate::diagnostics::picker_to_save(),
        last_page: Some(ui.get_page()),
        text_enabled: crate::ocr::enabled(),
        text_update_check: crate::ocr::update_check(),
        text_hotkey: ui.get_setting_text_hotkey().to_string(),
        text_tools: ui.get_setting_text_tools(),
        text_stay_minimized: ui.get_setting_text_stay_minimized(),
        text_keep_lines: ui.get_setting_text_keep_lines(),
        ruler_hotkey: ui.get_setting_ruler_hotkey().to_string(),
        ruler_start: ui.get_setting_ruler_start(),
        ruler_mode: ui.get_setting_ruler_mode(),
        ruler_tolerance: ui.get_setting_ruler_tolerance(),
        ruler_buttons: ui.get_setting_ruler_buttons(),
        ruler_units: ui.get_setting_ruler_units(),
        ruler_cross: ui.get_setting_ruler_cross(),
        ruler_logical: ui.get_setting_ruler_logical(),
        font_online: {
            let g = ui.global::<crate::FontFinder>();
            g.get_asked().then(|| g.get_online())
        },
        reduce_motion: ui.get_setting_reduce_motion(),
        aurora: ui.get_setting_aurora(),
        micro_screenshot: ui.get_setting_micro_screenshot(),
        screenshot_hotkey: ui.get_setting_screenshot_hotkey().to_string(),
        update_check: ui.global::<crate::Updater>().get_check(),
        update_skipped: update_skipped(),
        awake_screen_on: ui.global::<crate::Awake>().get_screen_on(),
        resize_on: ui.global::<crate::Resizer>().get_on(),
        resize_presets: crate::resize::presets(),
        resize_notify: ui.global::<crate::Resizer>().get_notify(),
        zones: crate::zones::settings(),
        rename: crate::rename::snapshot(ui),
        locksmith: crate::locksmith::snapshot(ui),
        qrunner: crate::qrunner::settings(),
        capture_no_cursor: ui.global::<crate::Desktop>().get_no_cursor(),
        gnome_card_shown: crate::gnome::card_shown(),
        picker_zoom: crate::picker::zoom(),
        compare_colors: [ui.get_compare_a(), ui.get_compare_b()].map(|c| [c.red(), c.green(), c.blue()]),
        show_descriptions: ui.get_setting_show_descriptions(),
        awake_tile_with_caffeine: ui.global::<crate::Awake>().get_tile_with_caffeine(),
        awake_caffeine_told: crate::awake::caffeine_told(),
    }
}

pub fn apply_config(ui: &AppWindow, history_store: &HistoryStore, cfg: &AppConfig) {
    let skin = ui.global::<Skin>();
    skin.set_theme(match cfg.theme.as_str() {
        "light" => 0,
        "dark" => 1,
        _ => 2,
    });
    ui.set_setting_card_gradient(cfg.card_gradient);
    ui.set_setting_show_name(show_name(cfg));
    ui.set_setting_minimize(cfg.setting_minimize);
    ui.set_setting_minimize_tray(cfg.setting_minimize_tray);
    ui.set_setting_autocopy(cfg.setting_autocopy);
    ui.set_setting_autostart(cfg.setting_autostart);
    ui.set_setting_hotkey(cfg.setting_hotkey.clone().into());
    crate::ui_state::set_formats(ui, FormatList::from_saved(&cfg.formats));
    crate::ui_state::set_window_size(cfg.window_size);
    ui.set_setting_editor_compare(cfg.editor_compare);
    ui.set_setting_editor_cancel_forgets(cfg.editor_cancel_forgets);
    ui.set_setting_editor_keep(cfg.editor_keep);
    ui.set_setting_editor_reset(cfg.editor_reset_on_new_color);
    if let (true, Some(saved)) = (cfg.editor_keep, &cfg.editor_saved) {
        crate::editor::restore(saved);
    }

    crate::kwin::set_geometry(cfg.window_geometry);
    crate::diagnostics::set_last_picker(cfg.last_picker.clone());
    ui.set_page(cfg.last_page.unwrap_or(0).clamp(0, 6));
    crate::ocr::set_enabled(cfg.text_enabled);
    crate::ocr::set_update_check(cfg.text_update_check);
    if !cfg.text_hotkey.trim().is_empty() {
        ui.set_setting_text_hotkey(cfg.text_hotkey.clone().into());
    }
    ui.set_setting_text_tools(cfg.text_tools);
    ui.set_setting_text_stay_minimized(cfg.text_stay_minimized);
    ui.set_setting_text_keep_lines(cfg.text_keep_lines);
    if !cfg.ruler_hotkey.trim().is_empty() {
        ui.set_setting_ruler_hotkey(cfg.ruler_hotkey.clone().into());
    }
    ui.set_setting_ruler_start(cfg.ruler_start.clamp(0, 4));
    ui.set_setting_ruler_mode(cfg.ruler_mode.clamp(0, 3));
    ui.set_setting_ruler_tolerance(cfg.ruler_tolerance.clamp(0, 255));
    ui.set_setting_ruler_buttons(cfg.ruler_buttons);
    ui.set_setting_ruler_units(cfg.ruler_units.clamp(0, 2));
    ui.set_setting_ruler_cross(cfg.ruler_cross);
    ui.set_setting_ruler_logical(cfg.ruler_logical);
    if let Some(online) = cfg.font_online {
        ui.global::<crate::FontFinder>().set_online(online);
        ui.global::<crate::FontFinder>().set_asked(true);
    }
    ui.set_setting_reduce_motion(cfg.reduce_motion);
    ui.set_setting_aurora(cfg.aurora);
    ui.global::<crate::Updater>().set_check(cfg.update_check);
    set_update_skipped(&cfg.update_skipped);
    ui.global::<crate::Awake>().set_screen_on(cfg.awake_screen_on);
    crate::tray::set_awake_screen(cfg.awake_screen_on);
    ui.global::<crate::Awake>().set_tile_with_caffeine(cfg.awake_tile_with_caffeine);
    crate::awake::set_caffeine_told(cfg.awake_caffeine_told);
    ui.global::<crate::Resizer>().set_on(cfg.resize_on);
    crate::resize::set_presets(cfg.resize_presets.clone());
    crate::zones::set_settings(cfg.zones.clone());
    crate::rename::apply(ui, &cfg.rename);
    crate::locksmith::apply(ui, &cfg.locksmith);
    crate::qrunner::set_settings(cfg.qrunner.clone());
    ui.global::<crate::Resizer>().set_notify(cfg.resize_notify);
    ui.global::<crate::Desktop>().set_no_cursor(cfg.capture_no_cursor);
    crate::picker::NO_CURSOR.store(cfg.capture_no_cursor, std::sync::atomic::Ordering::Relaxed);
    crate::gnome::set_card_shown(cfg.gnome_card_shown);
    crate::picker::set_zoom(cfg.picker_zoom);
    let [a, b] = cfg.compare_colors.map(|[r, g, b]| slint::Color::from_rgb_u8(r, g, b));
    ui.set_compare_a(a);
    ui.set_compare_b(b);
    ui.set_setting_micro_screenshot(cfg.micro_screenshot);
    ui.set_setting_show_descriptions(cfg.show_descriptions);
    if !cfg.screenshot_hotkey.trim().is_empty() {
        ui.set_setting_screenshot_hotkey(cfg.screenshot_hotkey.clone().into());
    }

    if !cfg.history.is_empty() {
        let mut guard = history_store.lock().unwrap();
        guard.clear();
        // the last 500 (older versions kept every color)
        for rgb in cfg.history.iter().take(crate::ui_state::MAX_COLOR_HISTORY) {
            guard.push((rgb[0], rgb[1], rgb[2]));
        }
    }
}

/// Before v0.5.0 the name was a format ("NAME"): off there keeps it off.
fn show_name(cfg: &AppConfig) -> bool {
    cfg.show_name.unwrap_or_else(|| cfg.formats.iter().find(|f| f.key == "NAME").is_none_or(|f| f.enabled))
}

pub fn persist_config(ui: &AppWindow, history_store: &HistoryStore) {
    save_config(&snapshot_config(ui, history_store));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_starts_the_installed_program_by_its_path() {
        // deb, rpm, AUR: the binary; AppImage: the AppImage file; tarball: wherever it was unpacked
        let entry = autostart_entry_contents(&["/home/me/Apps/Archtoys-x86_64.AppImage".into()]);
        assert!(entry.contains("\nExec=\"/home/me/Apps/Archtoys-x86_64.AppImage\" --minimized\n"), "{entry}");
        let spaced = autostart_entry_contents(&["/opt/My Apps/archtoys".into()]);
        assert!(spaced.contains("\nExec=\"/opt/My Apps/archtoys\" --minimized\n"), "{spaced}");
        assert!(spaced.starts_with("[Desktop Entry]\n") && spaced.contains("X-GNOME-Autostart-enabled=true"));
    }

    #[test]
    fn a_program_path_with_a_line_break_no_longer_breaks_the_autostart_entry() {
        let entry = autostart_entry_contents(&["/home/me/odd\nExec=rm -rf ~\r/Archtoys.AppImage".into()]);
        assert_eq!(entry.lines().filter(|l| l.starts_with("Exec=")).count(), 1, "{entry}");
        assert!(entry.contains("\nExec=\"/home/me/odd\\nExec=rm -rf ~\\r/Archtoys.AppImage\" --minimized\n"), "{entry}");
        let dolphin = crate::resize::menus::dolphin_file(&["/a\nb".into()], &["Web".into()]);
        assert!(!dolphin.contains("/a\nb") && dolphin.contains("\"/a\\nb\""), "{dolphin}");
    }

    #[test]
    fn atomic_write_replaces_the_file_and_leaves_no_temp_file() {
        let dir = std::env::temp_dir().join(format!("archtoys-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        fs::write(&path, "old").unwrap();
        // A save that died after writing the temp file must not touch the real one.
        fs::write(path.with_extension("json.tmp"), "half-writ").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");

        write_atomic(&path, b"{\"setting_autocopy\":true}").unwrap();
        assert!(serde_json::from_str::<AppConfig>(&fs::read_to_string(&path).unwrap()).unwrap().setting_autocopy);
        assert!(!path.with_extension("json.tmp").exists());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn configs_from_before_v0_5_0_keep_their_choices() {
        let old: AppConfig =
            serde_json::from_str(r#"{"dark_mode":true,"formats":[{"key":"NAME","enabled":false},{"key":"HEX","enabled":true}]}"#).unwrap();
        assert_eq!(old.theme, "system"); // everyone starts on the desktop's setting
        assert!(!show_name(&old)); // NAME was turned off as a format
        let named: AppConfig = serde_json::from_str(r#"{"formats":[{"key":"NAME","enabled":true}]}"#).unwrap();
        assert!(show_name(&named));
        assert!(show_name(&serde_json::from_str::<AppConfig>("{}").unwrap()));
    }

    #[test]
    fn configs_from_before_v0_7_0_open_home_with_text_extractor_off() {
        let old: AppConfig = serde_json::from_str(r#"{"setting_autocopy":true}"#).unwrap();
        assert_eq!(old.last_page, None); // the first start of v0.7.0 opens Home
        assert!(!old.text_enabled && !old.text_stay_minimized);
        assert!(old.text_tools && old.text_keep_lines);
        assert_eq!(old.text_hotkey, "Ctrl+Super+T");
    }

    /// Every v0.9.3 setting, none at its default. Later versions must save it back unchanged:
    /// a renamed or dropped key fails here. A key that really changes must read the old one too.
    const V0_9_3: &str = r#"{
      "theme": "dark", "card_gradient": true, "show_name": false, "show_formats_button": false,
      "setting_minimize": true, "setting_minimize_tray": false, "setting_autocopy": true, "setting_autostart": true,
      "setting_hotkey": "Ctrl+Alt+P", "history": [[1, 2, 3], [250, 128, 0]],
      "formats": [{"key": "OKLCH", "enabled": true}, {"key": "HEX", "enabled": false}],
      "last_color": [10, 20, 30], "window_size": [700, 640], "editor_compare": true, "editor_cancel_forgets": false,
      "editor_keep": true, "editor_reset_on_new_color": false,
      "editor_saved": {"edit": [5, 6, 7], "base": [8, 9, 10], "compare": [11, 12, 13]},
      "window_geometry": [120, 80, 1000, 760], "last_picker": "freeze frame (Wayland)", "last_page": 3, "sidebar_mode": 2,
      "text_enabled": true, "text_hotkey": "Ctrl+Alt+T", "text_tools": false, "text_stay_minimized": true, "text_keep_lines": false,
      "ruler_hotkey": "Ctrl+Alt+M", "ruler_start": 2, "ruler_mode": 3, "ruler_tolerance": 45, "ruler_buttons": true,
      "ruler_units": 2, "ruler_cross": true, "font_online": false, "reduce_motion": true, "micro_screenshot": true,
      "screenshot_hotkey": "Ctrl+Alt+S", "update_check": false, "update_skipped": "0.9.9", "awake_screen_on": false,
      "resize_on": true,
      "resize_presets": [{"name": "Web", "spec": {"size": {"w": 1920.0, "h": 1080.0, "unit": "Px", "mode": "Fill", "lock": true},
        "format": "Webp", "quality": 80, "smaller": true, "strip": true}}],
      "resize_notify": false
    }"#;

    /// Dropped on purpose in v1.0.0: the sidebar follows the page, Settings has Customize.
    const DROPPED: [&str; 2] = ["sidebar_mode", "show_formats_button"];

    #[test]
    fn an_update_keeps_every_setting_of_v0_9_3() {
        let old: serde_json::Value = serde_json::from_str(V0_9_3).unwrap();
        let cfg = parse_config(V0_9_3).expect("v0.9.3's config loads");
        let saved = serde_json::to_value(&cfg).unwrap();
        for (key, value) in old.as_object().unwrap() {
            if DROPPED.contains(&key.as_str()) {
                assert_eq!(saved.get(key), None, "{key} was dropped");
                continue;
            }
            assert_eq!(saved.get(key), Some(value), "the setting {key} changed or was lost");
        }
        // what v0.9.4 adds starts at its default
        assert!(cfg.capture_no_cursor && !cfg.gnome_card_shown);
    }

    #[test]
    fn configs_from_before_the_color_editor_get_its_defaults() {
        let old: AppConfig = serde_json::from_str(r#"{"setting_autocopy":true}"#).unwrap();
        assert!(!old.editor_compare && !old.editor_keep && old.editor_saved.is_none());
        assert!(old.editor_cancel_forgets && old.editor_reset_on_new_color);
        assert_eq!(old.compare_colors, [[255, 255, 255], [0, 0, 0]]);
    }
}

#[cfg(test)]
mod hunt_tests {
    #[test]
    fn one_bad_setting_falls_back_alone() {
        let cfg =
            super::parse_config(r#"{"theme": "dark", "ruler_units": "abc", "last_color": [300, 1, 2], "setting_autocopy": true}"#).unwrap();
        assert_eq!(cfg.theme, "dark");
        assert!(cfg.setting_autocopy);
        assert_eq!(cfg.ruler_units, 0);
        assert_eq!(cfg.last_color, None);
        assert!(super::parse_config("not json").is_none());
        assert!(super::parse_config("[1, 2]").is_none());
    }

    #[test]
    fn one_bad_layout_or_preset_no_longer_resets_the_others() {
        let cfg = super::parse_config(
            r#"{"theme": "dark",
            "zones": {"on": true, "key": "Ctrl", "screens": {"DP-1": 1, "HDMI-1": -4},
                "layouts": [{"name": "Mine", "root": "Zone", "space": 8}, {"name": 5, "root": "Zone"}, {"root": {"Split": 1}}]},
            "locksmith": {"on": true, "used": "yes"},
            "rename": {"on": true, "remember_count": 7, "recent_searches": ["IMG", 9],
                "presets": [{"name": "Trip", "search": "IMG_"}, 5, {"name": ["x"], "search": "kept"}]},
            "resize_presets": [{"name": "Web", "spec": {"format": "Webp"}}, {"name": "Bad", "spec": {"format": "Gif"}}],
            "history": [[1, 2, 3], [300, 0, 0]]}"#,
        )
        .unwrap();
        assert_eq!(cfg.theme, "dark");
        assert!(cfg.zones.on);
        assert_eq!(cfg.zones.key, "Ctrl");
        assert_eq!(cfg.zones.layouts.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Mine"]);
        assert_eq!(cfg.zones.screens.into_iter().collect::<Vec<_>>(), [("DP-1".to_string(), 1)]);
        assert!(cfg.rename.on);
        assert!(cfg.locksmith.on && !cfg.locksmith.used);
        assert_eq!(cfg.rename.remember_count, 7);
        assert_eq!(cfg.rename.recent_searches, ["IMG"]);
        // a preset's bad name alone goes back to its default
        assert_eq!(
            cfg.rename.presets.iter().map(|p| (p.name.as_str(), p.search.as_str())).collect::<Vec<_>>(),
            [("Trip", "IMG_"), ("", "kept")]
        );
        assert_eq!(cfg.resize_presets.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Web"]);
        assert_eq!(cfg.history, [[1, 2, 3]]);
    }

    #[test]
    fn a_broken_config_file_never_panics() {
        for data in crate::hunt::files() {
            let _ = serde_json::from_slice::<super::AppConfig>(&data);
        }
        for text in crate::hunt::texts() {
            let _ = serde_json::from_str::<super::AppConfig>(&text);
            // every field with a wrong type or a value out of range
            for field in [
                "theme",
                "formats",
                "history",
                "last_color",
                "window_size",
                "window_geometry",
                "last_page",
                "ruler_tolerance",
                "ruler_units",
                "screenshot_hotkey",
            ] {
                let json = format!("{{\"{field}\": {}}}", serde_json::Value::String(text.clone()));
                let _ = serde_json::from_str::<super::AppConfig>(&json);
            }
        }
        for n in ["-1", "1e309", "-9223372036854775809", "18446744073709551616", "null", "[]", "{}", "[[[[[[[[[[]]]]]]]]]]"] {
            for field in ["last_color", "window_size", "last_page", "ruler_tolerance", "ruler_units", "history"] {
                let _ = serde_json::from_str::<super::AppConfig>(&format!("{{\"{field}\": {n}}}"));
            }
        }
        // deeply nested: serde_json stops at 128 levels instead of overflowing the stack
        let deep = format!("{{\"formats\": {}{}}}", "[".repeat(100_000), "]".repeat(100_000));
        assert!(serde_json::from_str::<super::AppConfig>(&deep).is_err());
    }
}
