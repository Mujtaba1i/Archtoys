//! KDE Plasma on Wayland: make the main window invisible during a pick, and
//! visible again afterwards (and brought to the front, after Open in a text
//! capture: Wayland doesn't let an app raise its own window), through a tiny
//! KWin script.
//!
//! Hiding a window on Wayland destroys it, and the new window comes back where
//! the desktop puts it (apps can't place windows there). A window that KWin
//! draws fully transparent stays where it is, at its size, and is left out of
//! the screenshot the freeze frame is made from.
//!
//! On GNOME (Wayland) the Archtoys helper extension does the same (gnome.rs),
//! so these functions go there when it runs.
//!
//! v0.9.4: captures without the mouse pointer, through KWin's own screenshot
//! service (`capture_workspace`).

use std::sync::Mutex;
use zbus::blocking::{Connection, Proxy};

const PLUGIN: &str = "archtoys-pick-opacity";
/// The script that puts the window back where it was closed (kept loaded).
const REMEMBER: &str = "archtoys-remember-window";

/// The main window's frame geometry (x, y, width, height) as KWin last saw
/// it, for config.json.
static GEOMETRY: Mutex<Option<[i32; 4]>> = Mutex::new(None);

pub fn geometry() -> Option<[i32; 4]> {
    *GEOMETRY.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn set_geometry(geometry: Option<[i32; 4]>) {
    *GEOMETRY.lock().unwrap_or_else(|e| e.into_inner()) = geometry.filter(|g| sane(*g));
}

/// "120,80,1000,760" from the script (KWin's numbers can have decimals).
pub fn parse_geometry(text: &str) -> Option<[i32; 4]> {
    let n: Vec<i32> = text.split(',').map(|p| p.trim().parse::<f64>().ok().map(|v| v.round() as i32)).collect::<Option<_>>()?;
    let g: [i32; 4] = n.try_into().ok()?;
    sane(g).then_some(g)
}

fn sane([_, _, w, h]: [i32; 4]) -> bool {
    (100..20000).contains(&w) && (100..20000).contains(&h)
}

fn wayland() -> bool {
    std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v.eq_ignore_ascii_case("wayland"))
}

/// A KDE Plasma Wayland session.
pub fn kde_wayland() -> bool {
    wayland() && std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|v| v.to_ascii_uppercase().contains("KDE"))
}

/// Plasma's clipboard history (Meta+V) keeps no pictures unless "Image data
/// copied explicitly" is on, and it's off by default: Screenshot to clipboard
/// switched on turns it on too, when it's off. Never off again (v1.0.1). Its
/// setting is SaveImages in klipperrc, and Klipper reads it again on
/// reloadConfig (Plasma 6.3 and later; before, at its next start).
pub(crate) fn keep_clipboard_images() {
    let kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|v| v.to_ascii_uppercase().contains("KDE"));
    if !kde || crate::sandbox::flatpak_id().is_some() {
        return;
    }
    std::thread::spawn(|| {
        let key = ["--file", "klipperrc", "--group", "General", "--key", "SaveImages"];
        // no kreadconfig6: Plasma 5, whose clipboard has no such setting
        let Ok(read) = std::process::Command::new("kreadconfig6").args(key).args(["--default", "false"]).output() else { return };
        if String::from_utf8_lossy(&read.stdout).trim() == "true" {
            return;
        }
        let wrote = std::process::Command::new("kwriteconfig6").args(key).args(["--type", "bool", "true"]).status();
        if !wrote.is_ok_and(|s| s.success()) {
            return eprintln!("screenshot: couldn't turn on images in Plasma's clipboard history");
        }
        if let Ok(conn) = Connection::session() {
            let _ = conn.call_method(Some("org.kde.klipper"), "/klipper", Some("org.kde.klipper.klipper"), "reloadConfig", &());
        }
    });
}

/// The GNOME helper does it (on X11 the app places its own window).
fn gnome() -> bool {
    wayland() && crate::gnome::active()
}

/// True where the window can be faded, raised and put back: KDE Plasma on
/// Wayland (KWin), and GNOME on Wayland with the Archtoys helper.
pub fn available() -> bool {
    kde_wayland() || gnome()
}

/// The KWin script that sets the main window's opacity (title "Archtoys"; the
/// picker windows have other titles), and with `raise` un-minimizes it and
/// makes it the active window (`activeWindow` in Plasma 6, `activeClient` in 5).
fn script(opacity: f64, raise: bool) -> String {
    let raise = if raise {
        "        w.minimized = false;\n\
         \x20       if (typeof workspace.activeWindow !== \"undefined\") workspace.activeWindow = w; else workspace.activeClient = w;\n"
    } else {
        ""
    };
    format!(
        "const list = workspace.windowList ? workspace.windowList() : workspace.clientList();\n\
         for (const w of list) {{\n\
         \x20   if (w.caption === \"Archtoys\" && w.resourceClass === \"archtoys\") {{\n\
         \x20       w.opacity = {opacity};\n\
         {raise}\
         \x20   }}\n\
         }}\n"
    )
}

/// Asks KWin to draw the main window with `opacity` (0 = invisible, 1 = normal).
/// KWin reads the script file and runs it shortly after `start` returns, so
/// the file stays (in the runtime folder, cleared at logout) and the script is
/// only unloaded before the next one.
pub fn set_main_window_opacity(opacity: f64) -> Result<(), String> {
    if gnome() {
        return crate::gnome::set_opacity(opacity);
    }
    run(PLUGIN, &format!("opacity-{opacity}"), &script(opacity, false))
}

/// Makes the main window visible, un-minimized and the active window.
pub fn raise_main_window() -> Result<(), String> {
    if gnome() {
        return crate::gnome::raise();
    }
    run(PLUGIN, "raise", &script(1.0, true))
}

/// Wayland doesn't let an app place its window, so it opened wherever the
/// desktop chose (issue #11). This KWin script (the way the "Remember Window
/// Positions" script does it) puts the main window back where it was: each
/// time it appears it gets the saved frame geometry (if that's still on a
/// screen), and when it closes or is moved or resized the script keeps the
/// new one and tells Archtoys (`SaveGeometry` on its D-Bus name), which saves
/// it in config.json for the next start. Loaded once, at startup. KWin puts
/// a new window in place in the same step it tells scripts about it, before
/// it draws a frame of it, so the window doesn't visibly jump. Only the place
/// is set: Archtoys sets its own size (`ui_state::restore_size`), and on
/// KWin 6 a size set by a script waits for the app to take it, holding the
/// move back with it. The same plain script works on Plasma 5 and 6.
pub fn remember_main_window() -> Result<(), String> {
    if gnome() {
        return crate::gnome::remember(geometry());
    }
    run(REMEMBER, "remember", &remember_script(geometry()))
}

fn saved_js(saved: Option<[i32; 4]>) -> String {
    saved.map(|[x, y, w, h]| format!("[{x}, {y}, {w}, {h}]")).unwrap_or_else(|| "null".into())
}

fn remember_script(saved: Option<[i32; 4]>) -> String {
    let saved = saved_js(saved);
    format!(
        r#"let saved = {saved};
const isMain = w => w.caption === "Archtoys" && w.resourceClass === "archtoys";
function onScreen(s) {{
    if (!workspace.screens) return true;
    const cx = s[0] + s[2] / 2, cy = s[1] + s[3] / 2;
    return workspace.screens.some(o => cx >= o.geometry.x && cx < o.geometry.x + o.geometry.width
        && cy >= o.geometry.y && cy < o.geometry.y + o.geometry.height);
}}
function remember(w) {{
    const g = w.frameGeometry;
    saved = [g.x, g.y, g.width, g.height];
    callDBus("io.github.Mujtaba1i.Archtoys", "/io/github/Mujtaba1i/Archtoys", "io.github.Mujtaba1i.Archtoys",
        "SaveGeometry", saved.join(","));
}}
function hook(w) {{
    if (!isMain(w)) return;
    if (saved && onScreen(saved)) w.frameGeometry = {{x: saved[0], y: saved[1], width: w.frameGeometry.width, height: w.frameGeometry.height}};
    const closed = w.closed || w.windowClosed;
    if (closed) closed.connect(() => remember(w));
    const moved = w.interactiveMoveResizeFinished || w.clientFinishUserMovedResized;
    if (moved) moved.connect(() => remember(w));
}}
(workspace.windowAdded || workspace.clientAdded).connect(hook);
(workspace.windowList ? workspace.windowList() : workspace.clientList()).forEach(hook);
"#
    )
}

/// KWin said no to its screenshot service once: not asked again this run.
static CAPTURE_REFUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// KWin lets only apps whose desktop file asks for it (archtoys.desktop:
/// X-KDE-DBUS-Restricted-Interfaces) use its screenshot service, matched by
/// the program's path. The .deb, RPM and AUR packages install both under
/// /usr; the AppImage and the tarball install no desktop file, so they can't.
/// (ARCHTOYS_TEST_NO_CURSOR: CI, where KWin runs without that check.)
pub fn capture_possible() -> bool {
    let packaged = std::env::current_exe().is_ok_and(|p| p.starts_with("/usr/"));
    kde_wayland() && (packaged || std::env::var_os("ARCHTOYS_TEST_NO_CURSOR").is_some())
}

/// Every screen at full resolution, without the mouse pointer: KWin's
/// ScreenShot2 service. KWin writes the raw pixels into a pipe and says their
/// size and format in its reply. Blocking.
pub fn capture_workspace() -> Result<crate::freeze::Screenshot, String> {
    use std::collections::HashMap;
    use std::io::Read;
    use std::sync::atomic::Ordering;
    use zbus::zvariant::{Fd, OwnedValue, Value};

    if CAPTURE_REFUSED.load(Ordering::Relaxed) {
        return Err("KWin refused it earlier".into());
    }
    let (mut reader, writer) = std::io::pipe().map_err(|err| format!("pipe: {err}"))?;
    // read while KWin writes: a picture is far bigger than the pipe holds
    let reading = std::thread::spawn(move || {
        let mut data = Vec::new();
        reader.read_to_end(&mut data).map(|_| data)
    });
    let conn = Connection::session().map_err(|err| format!("session bus: {err}"))?;
    let proxy = Proxy::new(&conn, "org.kde.KWin", "/org/kde/KWin/ScreenShot2", "org.kde.KWin.ScreenShot2")
        .map_err(|err| format!("KWin screenshot: {err}"))?;
    // hide-caller-windows: KWin leaves Archtoys' own windows out unless told not to,
    // and with Minimize on pick off the window belongs in the frozen screen (issue #54)
    let options: HashMap<&str, Value> = HashMap::from([
        ("include-cursor", Value::from(false)),
        ("native-resolution", Value::from(true)),
        ("hide-caller-windows", Value::from(false)),
    ]);
    let reply: Result<HashMap<String, OwnedValue>, zbus::Error> =
        proxy.call("CaptureWorkspace", &(options, Fd::from(std::os::fd::AsFd::as_fd(&writer))));
    drop(writer); // KWin keeps its own copy until it's done: then the reader ends
    let reply = reply.map_err(|err| {
        if err.to_string().contains("NoAuthorized") || err.to_string().contains("not authorized") {
            CAPTURE_REFUSED.store(true, Ordering::Relaxed);
        }
        format!("KWin screenshot: {err}")
    })?;
    let data = reading.join().map_err(|_| "reading the screenshot failed")?.map_err(|err| format!("reading the screenshot: {err}"))?;
    let number = |key: &str| reply.get(key).and_then(|v| u32::try_from(v).ok()).ok_or(format!("KWin screenshot: no {key}"));
    raw_to_rgba(&data, number("width")?, number("height")?, number("stride")?, number("format")?)
}

/// KWin's raw pixels (a QImage format number) to RGBA. The screen is opaque,
/// so a premultiplied format needs no undoing.
fn raw_to_rgba(data: &[u8], width: u32, height: u32, stride: u32, format: u32) -> Result<crate::freeze::Screenshot, String> {
    // QImage: 4 RGB32, 5 ARGB32, 6 ARGB32 premultiplied (B G R A in memory);
    // 16 RGBX8888, 17 RGBA8888, 18 RGBA8888 premultiplied (R G B A)
    let bgra = match format {
        4..=6 => true,
        16..=18 => false,
        other => return Err(format!("KWin screenshot: pixel format {other} not handled")),
    };
    let (w, h, stride) = (width as usize, height as usize, stride as usize);
    if w == 0 || h == 0 || stride < w * 4 || data.len() < stride * (h - 1) + w * 4 {
        return Err(format!("KWin screenshot: {} bytes for {width}x{height}, stride {stride}", data.len()));
    }
    let mut rgba = Vec::with_capacity(w * h * 4);
    for row in data.chunks(stride).take(h) {
        for px in row[..w * 4].as_chunks::<4>().0 {
            let (r, b) = if bgra { (px[2], px[0]) } else { (px[0], px[2]) };
            rgba.extend_from_slice(&[r, px[1], b, 255]);
        }
    }
    Ok(crate::freeze::Screenshot { rgba, width, height })
}

/// Unloads a script loaded with `run` (nothing happens if it isn't loaded).
pub(crate) fn unload(plugin: &str) {
    let Ok(conn) = Connection::session() else { return };
    if let Ok(scripting) = Proxy::new(&conn, "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting") {
        let _: Result<bool, _> = scripting.call("unloadScript", &(plugin,));
    }
}

pub(crate) fn run(plugin: &str, name: &str, js: &str) -> Result<(), String> {
    // KWin reads the file: in a Flatpak, from the folder the desktop shares with it
    let dir = crate::sandbox::shared_runtime_dir()
        .or_else(|| std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from))
        .unwrap_or_else(std::env::temp_dir);
    let path = dir.join(format!("archtoys-kwin-{name}.js"));
    std::fs::write(&path, js).map_err(|err| format!("writing the KWin script: {err}"))?;

    let conn = Connection::session().map_err(|err| format!("session bus: {err}"))?;
    let scripting =
        Proxy::new(&conn, "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting").map_err(|err| format!("KWin scripting: {err}"))?;
    let _: bool = scripting.call("unloadScript", &(plugin,)).unwrap_or(false);
    let id: i32 =
        scripting.call("loadScript", &(path.to_string_lossy().as_ref(), plugin)).map_err(|err| format!("KWin loadScript: {err}"))?;
    if id < 0 {
        return Err("KWin refused the script".to_string());
    }
    scripting.call::<_, _, ()>("start", &()).map_err(|err| format!("KWin start: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_targets_only_the_main_window() {
        let js = script(0.0, false);
        assert!(js.contains("w.caption === \"Archtoys\""));
        assert!(js.contains("w.resourceClass === \"archtoys\""));
        assert!(js.contains("w.opacity = 0;") && !js.contains("activeWindow"));
        let raise = script(1.0, true);
        assert!(raise.contains("w.opacity = 1;") && raise.contains("w.minimized = false;"));
        assert!(raise.contains("workspace.activeWindow = w") && raise.contains("workspace.activeClient = w"));
    }

    #[test]
    fn kwin_pixels_become_rgba() {
        // 2x1 with a padded stride of 12: blue then red, in BGRA and RGBA order
        let bgra = [255, 0, 0, 255, 0, 0, 255, 255, 9, 9, 9, 9];
        let shot = raw_to_rgba(&bgra, 2, 1, 12, 6).unwrap();
        assert_eq!(shot.rgba, [0, 0, 255, 255, 255, 0, 0, 255]);
        let rgba = [0, 0, 255, 0, 255, 0, 0, 0];
        assert_eq!(raw_to_rgba(&rgba, 2, 1, 8, 18).unwrap().rgba, [0, 0, 255, 255, 255, 0, 0, 255]);
        // nonsense is an error, never a panic
        assert!(raw_to_rgba(&bgra, 2, 1, 12, 99).is_err());
        assert!(raw_to_rgba(&bgra, 4, 1, 12, 6).is_err());
        assert!(raw_to_rgba(&bgra, 2, 2, 12, 6).is_err());
        assert!(raw_to_rgba(&[], 0, 0, 0, 6).is_err());
    }

    #[test]
    fn the_window_is_put_back_where_it_was() {
        let js = remember_script(Some([120, 80, 1000, 760]));
        assert!(js.contains("let saved = [120, 80, 1000, 760];"));
        assert!(js.contains("w.frameGeometry = {x: saved[0], y: saved[1], width: w.frameGeometry.width"));
        assert!(js.contains("\"SaveGeometry\", saved.join(\",\")"));
        assert!(remember_script(None).contains("let saved = null;"));
        // what the script sends back, and nonsense it must not keep
        assert_eq!(parse_geometry("120,80.4,1000,759.6"), Some([120, 80, 1000, 760]));
        assert_eq!(parse_geometry("1,2,3"), None);
        assert_eq!(parse_geometry("0,0,0,0"), None);
        assert_eq!(parse_geometry("a,b,c,d"), None);
    }
}
