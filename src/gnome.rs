//! GNOME: the Archtoys helper, a small GNOME Shell extension
//! (`gnome-extension/`, v0.9.4). On KDE, Archtoys loads KWin scripts
//! (kwin.rs); GNOME only runs JavaScript extensions, so there it is the
//! helper that fades the window during a capture, raises it, puts it back
//! where it was, takes screenshots without the mouse pointer and shows the
//! tray icon where no AppIndicator host runs. Archtoys decides, the helper
//! does it, over D-Bus.
//!
//! Archtoys installs it in the user's folder and turns it on itself (no
//! extensions.gnome.org, so it always matches this version). GNOME on Wayland
//! loads a new extension only at the next log in, so turning it on logs out.
//! An installed helper that is older than this Archtoys is replaced at
//! startup, and the new one runs after the next log out.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::OnceLock;
use zbus::blocking::{Connection, Proxy};

pub const UUID: &str = "archtoys@mujtaba1i.github.io";
const EXTENSION_JS: &str = include_str!("../gnome-extension/extension.js");
const METADATA: &str = include_str!("../gnome-extension/metadata.json");
const SHELL: &str = "org.gnome.Shell";
const PATH: &str = "/io/github/Mujtaba1i/Archtoys/Shell";
const IFACE: &str = "io.github.Mujtaba1i.Archtoys.Shell";

/// What Settings shows (the Helper global's `state`).
pub const NOT_GNOME: u8 = 0;
pub const OFF: u8 = 1;
/// Installed and turned on, it starts at the next log in.
pub const WAITING: u8 = 2;
pub const ON: u8 = 3;

static STATE: AtomicU8 = AtomicU8::new(NOT_GNOME);
/// The first-start card was shown (config.json: gnome_card_shown).
static CARD_SHOWN: AtomicBool = AtomicBool::new(false);

pub fn card_shown() -> bool {
    CARD_SHOWN.load(Ordering::Relaxed)
}

pub fn set_card_shown(shown: bool) {
    CARD_SHOWN.store(shown, Ordering::Relaxed);
}

pub fn state() -> u8 {
    STATE.load(Ordering::Relaxed)
}

/// The helper runs in this session.
pub fn active() -> bool {
    state() == ON
}

/// A GNOME session ("GNOME", or "ubuntu:GNOME" on Ubuntu).
pub fn on_gnome() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|v| v.split(':').any(|d| d.eq_ignore_ascii_case("GNOME")))
}

fn dir() -> PathBuf {
    crate::sandbox::user_data_dir().join("gnome-shell/extensions").join(UUID)
}

/// The helper's files, with this version written in.
fn files() -> [(&'static str, String); 2] {
    [("metadata.json", METADATA.replace("@VERSION@", env!("CARGO_PKG_VERSION"))), ("extension.js", EXTENSION_JS.to_string())]
}

/// Writes the files that differ. True if any did.
fn write_files(dir: &Path) -> Result<bool, String> {
    std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let mut changed = false;
    for (name, text) in files() {
        let path = dir.join(name);
        if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
            continue;
        }
        std::fs::write(&path, text).map_err(|err| format!("{}: {err}", path.display()))?;
        changed = true;
    }
    Ok(changed)
}

fn conn() -> Option<&'static Connection> {
    static CONN: OnceLock<Option<Connection>> = OnceLock::new();
    CONN.get_or_init(|| Connection::session().map_err(|err| eprintln!("GNOME helper: session bus: {err}")).ok()).as_ref()
}

fn proxy() -> Result<Proxy<'static>, String> {
    let conn = conn().ok_or("no session bus")?;
    Proxy::new(conn, SHELL, PATH, IFACE).map_err(|err| err.to_string())
}

/// The running helper's version, or an error when it isn't running.
fn running_version() -> Result<String, String> {
    proxy()?.call("Version", &()).map_err(|err| err.to_string())
}

/// At startup: is the helper running, and is the installed copy this
/// version's (else it is replaced, for the next log in)? Nothing outside
/// GNOME or in a Flatpak (it can't turn the extension on from there).
pub fn startup() {
    if !on_gnome() || crate::sandbox::flatpak_id().is_some() {
        return;
    }
    // GNOME 46 is the oldest the helper is made for: on an older GNOME (or one
    // whose version can't be read) Archtoys works as before v0.9.4 and never offers it
    match shell_major() {
        Some(major) if major >= OLDEST_GNOME => {}
        found => {
            eprintln!(
                "GNOME helper: not offered on GNOME {} (it needs {OLDEST_GNOME} or newer)",
                found.map_or("of an unknown version".into(), |m| m.to_string())
            );
            return;
        }
    }
    let installed = dir().join("metadata.json").exists();
    if installed {
        match write_files(&dir()) {
            Ok(true) => eprintln!("GNOME helper: a new version is installed, it starts after you log out"),
            Ok(false) => {}
            Err(err) => eprintln!("GNOME helper: couldn't update it ({err})"),
        }
    }
    let state = match running_version() {
        Ok(version) => {
            if version != env!("CARGO_PKG_VERSION") {
                eprintln!("GNOME helper: version {version} runs, {} starts after you log out", env!("CARGO_PKG_VERSION"));
            }
            ON
        }
        Err(_) if installed && enabled_in_gsettings() => WAITING,
        Err(_) => OFF,
    };
    STATE.store(state, Ordering::Relaxed);
}

/// The oldest GNOME the helper supports (Ubuntu 24.04 LTS has 46).
const OLDEST_GNOME: u32 = 46;

/// GNOME Shell's major version ("46.0" -> 46), from its own D-Bus property.
fn shell_major() -> Option<u32> {
    let conn = conn()?;
    let shell = Proxy::new(conn, SHELL, "/org/gnome/Shell", SHELL).ok()?;
    let version: String = shell.get_property("ShellVersion").ok()?;
    parse_major(&version)
}

fn parse_major(version: &str) -> Option<u32> {
    version.split('.').next()?.trim().parse().ok()
}

fn gsettings(args: &[&str]) -> Result<String, String> {
    let out = Command::new("gsettings").args(args).output().map_err(|err| format!("gsettings: {err}"))?;
    if !out.status.success() {
        return Err(format!("gsettings {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The names in a GSettings string list: "['a@b', 'c@d']" or "@as []".
fn parse_list(text: &str) -> Vec<String> {
    text.split('\'').skip(1).step_by(2).map(str::to_string).collect()
}

fn format_list(items: &[String]) -> String {
    format!("[{}]", items.iter().map(|i| format!("'{i}'")).collect::<Vec<_>>().join(", "))
}

fn enabled_in_gsettings() -> bool {
    gsettings(&["get", "org.gnome.shell", "enabled-extensions"]).is_ok_and(|list| parse_list(&list).iter().any(|u| u == UUID))
}

/// Installs the helper and turns it on for the next log in. GNOME's own
/// "turn off all extensions" switch is respected: then it says so.
pub fn install() -> Result<(), String> {
    write_files(&dir())?;
    let mut enabled = parse_list(&gsettings(&["get", "org.gnome.shell", "enabled-extensions"])?);
    if !enabled.iter().any(|u| u == UUID) {
        enabled.push(UUID.to_string());
        gsettings(&["set", "org.gnome.shell", "enabled-extensions", &format_list(&enabled)])?;
    }
    let disabled = parse_list(&gsettings(&["get", "org.gnome.shell", "disabled-extensions"])?);
    if disabled.iter().any(|u| u == UUID) {
        let rest: Vec<String> = disabled.into_iter().filter(|u| u != UUID).collect();
        gsettings(&["set", "org.gnome.shell", "disabled-extensions", &format_list(&rest)])?;
    }
    STATE.store(WAITING, Ordering::Relaxed);
    if gsettings(&["get", "org.gnome.shell", "disable-user-extensions"]).is_ok_and(|v| v == "true") {
        return Err("Extensions are turned off in GNOME. Turn them on in the Extensions app, then log out.".into());
    }
    Ok(())
}

/// GNOME's own log out dialog (it asks first, and can be cancelled).
pub fn log_out() {
    if let Err(err) = Command::new("gnome-session-quit").arg("--logout").spawn() {
        eprintln!("GNOME helper: couldn't log out ({err})");
    }
}

// --- What kwin.rs does on KDE (Wayland only: on X11 the app does it itself) ---

pub fn set_opacity(opacity: f64) -> Result<(), String> {
    proxy()?.call("SetOpacity", &(opacity,)).map_err(|err| format!("GNOME helper: {err}"))
}

pub fn raise() -> Result<(), String> {
    proxy()?.call("Raise", &()).map_err(|err| format!("GNOME helper: {err}"))
}

/// FancyZones: follow window drags (`follow`, reported with ZoneDrag and
/// ZoneDropAt), take Super + arrow keys (`arrows`, reported with ZoneArrow), the
/// key that shows the zones (a Clutter modifier mask), and the screens'
/// connector names ("DP-1") so the helper can name the monitor.
pub fn set_zones(follow: bool, arrows: bool, key_mask: u32, connectors: Vec<String>) -> Result<(), String> {
    proxy()?.call("SetZones", &(follow, arrows, key_mask, connectors)).map_err(|err| format!("GNOME helper: {err}"))
}

/// FancyZones: draws the zones described in `json` over the screen ("" hides them).
pub fn show_zones(json: &str) {
    let sent: Result<(), String> = proxy().and_then(|p| p.call("ShowZones", &(json,)).map_err(|err| err.to_string()));
    if let Err(err) = sent {
        eprintln!("GNOME helper: zones not shown: {err}");
    }
}

/// FancyZones: puts the window just dragged (or the focused one) at (x, y, w, h), its frame.
pub fn move_window((x, y, w, h): (i32, i32, i32, i32), focused: bool) -> Result<(), String> {
    proxy()?.call("MoveWindow", &(vec![x, y, w, h], focused)).map_err(|err| format!("GNOME helper: {err}"))
}

/// Where the main window goes when it appears (none: where GNOME puts it).
pub fn remember(geometry: Option<[i32; 4]>) -> Result<(), String> {
    let g: Vec<i32> = geometry.map(Vec::from).unwrap_or_default();
    proxy()?.call("Remember", &(g,)).map_err(|err| format!("GNOME helper: {err}"))
}

/// Every screen, without the mouse pointer: the helper writes a PNG in the
/// runtime folder and says where (loading it deletes it). Blocking.
pub fn screenshot() -> Result<crate::freeze::Screenshot, String> {
    let path: String = proxy()?.call("Screenshot", &(false,)).map_err(|err| format!("GNOME helper: {err}"))?;
    crate::freeze::load_png(Path::new(&path))
}

/// The tray icon (a PNG file), Awake's time left ("" when off) and Keep the
/// screen on. Sent on its own thread: the UI never waits for GNOME.
pub fn set_tray(icon: PathBuf, awake: String, screen: bool) {
    std::thread::spawn(move || {
        let result: Result<(), String> = proxy()
            .and_then(|p| p.call("SetTray", &(icon.to_string_lossy().as_ref(), awake.as_str(), screen)).map_err(|err| err.to_string()));
        if let Err(err) = result {
            eprintln!("GNOME helper: tray: {err}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnome_versions_are_read_by_their_major_number() {
        assert_eq!(parse_major("46.0"), Some(46));
        assert_eq!(parse_major("50.beta"), Some(50));
        assert_eq!(parse_major("45.4"), Some(45));
        assert!(parse_major("45.4").is_some_and(|m| m < OLDEST_GNOME));
        assert_eq!(parse_major(""), None);
        assert_eq!(parse_major("beta"), None);
    }

    #[test]
    fn the_extension_list_keeps_the_others() {
        assert!(parse_list("@as []").is_empty());
        let list = parse_list("['dash-to-dock@micxgx.gmail.com', 'ubuntu-appindicators@ubuntu.com']");
        assert_eq!(list, ["dash-to-dock@micxgx.gmail.com", "ubuntu-appindicators@ubuntu.com"]);
        let mut with = list.clone();
        with.push(UUID.into());
        assert_eq!(
            format_list(&with),
            "['dash-to-dock@micxgx.gmail.com', 'ubuntu-appindicators@ubuntu.com', 'archtoys@mujtaba1i.github.io']"
        );
        assert_eq!(parse_list(&format_list(&with)), with);
        assert_eq!(format_list(&[]), "[]");
    }

    #[test]
    fn the_helper_carries_this_version_and_writes_only_what_changed() {
        let [(_, metadata), (_, js)] = files();
        let meta: serde_json::Value = serde_json::from_str(&metadata).unwrap();
        assert_eq!(meta["uuid"], UUID);
        assert_eq!(meta["version-name"], env!("CARGO_PKG_VERSION"));
        assert!(meta["shell-version"].as_array().unwrap().iter().any(|v| v == "46"));
        // the methods Archtoys calls are the ones the extension offers
        for method in ["Version", "SetOpacity", "Raise", "Remember", "Screenshot", "SetTray"] {
            assert!(js.contains(&format!("<method name=\"{method}\"")), "{method}");
        }
        // and the ones it calls back are on Archtoys' D-Bus name
        assert!(js.contains("'SaveGeometry'") && js.contains("'TrayAction'"));

        let dir = std::env::temp_dir().join(format!("archtoys-gnome-test-{}", std::process::id()));
        assert!(write_files(&dir).unwrap());
        assert!(!write_files(&dir).unwrap());
        std::fs::write(dir.join("extension.js"), "old").unwrap();
        assert!(write_files(&dir).unwrap());
        std::fs::remove_dir_all(&dir).ok();
    }
}
