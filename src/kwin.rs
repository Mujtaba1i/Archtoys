//! KDE Plasma on Wayland, through tiny KWin scripts: fade, raise and place the main window, and pointer-free captures.
//! Hiding a window on Wayland destroys it, so it is drawn fully transparent instead: it stays put and is left out of
//! the screenshot. On GNOME the Archtoys helper does the same (gnome.rs).

use std::sync::Mutex;
use zbus::blocking::{Connection, Proxy};

const PLUGIN: &str = "archtoys-pick-opacity";
/// The script that puts the window back where it was closed (kept loaded).
const REMEMBER: &str = "archtoys-remember-window";

/// The main window's frame (x, y, width, height) as KWin last saw it, for config.json.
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

pub fn kde_wayland() -> bool {
    wayland() && std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|v| v.to_ascii_uppercase().contains("KDE"))
}

/// Plasma's clipboard history keeps no pictures unless SaveImages (klipperrc) is on, off by default.
/// Screenshot to clipboard turns it on, never off. Klipper rereads it on reloadConfig (Plasma 6.3 and later).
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

/// KDE Plasma on Wayland, or GNOME on Wayland with the Archtoys helper.
pub fn available() -> bool {
    kde_wayland() || gnome()
}

/// Matches the title "Archtoys" because the picker windows have other titles.
/// `activeWindow` is Plasma 6, `activeClient` Plasma 5.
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

/// 0 = invisible, 1 = normal. KWin runs the file shortly after `start` returns, so the file stays
/// (runtime folder) and the script is only unloaded before the next one.
pub fn set_main_window_opacity(opacity: f64) -> Result<(), String> {
    if gnome() {
        return crate::gnome::set_opacity(opacity);
    }
    run(PLUGIN, &format!("opacity-{opacity}"), &script(opacity, false))
}

pub fn raise_main_window() -> Result<(), String> {
    if gnome() {
        return crate::gnome::raise();
    }
    run(PLUGIN, "raise", &script(1.0, true))
}

/// Wayland apps can't place their window (issue #11), so this script puts it at the saved frame if still on a
/// screen and reports moves with `SaveGeometry`. KWin places it before its first frame, so it doesn't jump.
/// Only the place is set: on KWin 6 a script-set size waits for the app and holds the move back.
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

/// KWin's screenshot service needs X-KDE-DBUS-Restricted-Interfaces in the desktop file, matched by path.
/// Only the /usr packages have it, not the AppImage or tarball. ARCHTOYS_TEST_NO_CURSOR: CI, where KWin skips the check.
pub fn capture_possible() -> bool {
    let packaged = std::env::current_exe().is_ok_and(|p| p.starts_with("/usr/"));
    kde_wayland() && (packaged || std::env::var_os("ARCHTOYS_TEST_NO_CURSOR").is_some())
}

/// Without the pointer, via ScreenShot2. KWin writes raw pixels into a pipe and replies with size and format. Blocking.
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
    // with Minimize on pick off, Archtoys' own window belongs in the frozen screen (issue #54)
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

/// Whether KWin refused its screenshot service (no point asking again this run).
pub(crate) fn capture_refused() -> bool {
    CAPTURE_REFUSED.load(std::sync::atomic::Ordering::Relaxed)
}

/// The outputs KWin has, by its names: the DRM connectors (eDP-1, HDMI-A-1, DP-1).
fn output_names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir("/sys/class/drm")
        .map(|dir| {
            dir.filter_map(|entry| entry.ok().map(|e| e.path()))
                .filter(|path| std::fs::read_to_string(path.join("status")).is_ok_and(|s| s.trim() == "connected"))
                .filter_map(|path| path.file_name()?.to_str()?.split_once('-').map(|(_, name)| name.to_string()))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names.dedup();
    names
}

/// Each output's own screenshot, at its screen's pixels: for monitors below the highest scale.
/// Blocking; call it before the frozen screen's windows go up (so they are in it as in the
/// shared screenshot, and it is the same moment). Empty when KWin can't give one.
pub(crate) fn capture_screens() -> Vec<(String, crate::freeze::Screenshot)> {
    // Not only the /usr packages: an AppImage can get these too (KWin 6.8's ScreenShot2 hands
    // them to any program). If KWin refuses, capture_refused() stops asking and the shared
    // screenshot is used instead.
    if !kde_wayland() || capture_refused() {
        return vec![];
    }
    // tests: headless KWin can't take screenshots and its outputs aren't DRM connectors, so a
    // test hands each output's one in, "NAME=file.png" comma separated (after the checks above,
    // so they're tested too)
    if let Some(test) = std::env::var_os("ARCHTOYS_TEST_SCREENS") {
        return test_screens(&test.to_string_lossy());
    }
    let names = output_names();
    if names.len() < 2 {
        // one monitor: the shared screenshot is at its screen's pixels already
        return vec![];
    }
    let mut screens = Vec::new();
    for name in names {
        match capture_screen(&name) {
            Ok(shot) => screens.push((name, shot)),
            Err(err) if !capture_refused() => eprintln!("kwin screenshot: no own screenshot of {name} ({err})"),
            Err(_) => {}
        }
    }
    screens
}

/// ARCHTOYS_TEST_SCREENS "NAME=file.png,NAME=file.png" → each output's screenshot (copies: the
/// loader deletes the file it read). A file that can't be read is left out, said on stderr.
fn test_screens(spec: &str) -> Vec<(String, crate::freeze::Screenshot)> {
    let mut screens = Vec::new();
    for (n, item) in spec.split(',').filter(|s| !s.trim().is_empty()).enumerate() {
        let Some((name, path)) = item.split_once('=') else {
            eprintln!("kwin screenshot: test screens: {item:?} isn't NAME=file.png");
            continue;
        };
        let copy = std::env::temp_dir().join(format!("archtoys-test-screen-{}-{n}.png", std::process::id()));
        match std::fs::copy(path.trim(), &copy).map_err(|err| err.to_string()).and_then(|_| crate::freeze::load_png(&copy)) {
            Ok(shot) => screens.push((name.trim().to_string(), shot)),
            Err(err) => eprintln!("kwin screenshot: test screen {name}: {err}"),
        }
    }
    screens
}

/// One output's own screenshot, at its screen's pixels (not the shared workspace screenshot's
/// resampled ones), with the pointer when the shared screenshot has it. Blocking, like
/// `capture_workspace`.
/// Mixed scaling: a workspace capture is rendered at the highest output scale, so a monitor
/// whose scale is lower gets more pixels than its screen has.
pub(crate) fn capture_screen(name: &str) -> Result<crate::freeze::Screenshot, String> {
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
    // the pointer as "hide the mouse pointer" asks. Where the shared screenshot comes from the
    // portal (the AppImage, a tarball: since PR #99 they get these too), a top-scale monitor can
    // still show the pointer, as before. The monitors with their own screenshot follow the setting
    let include_cursor = !crate::picker::NO_CURSOR.load(Ordering::Relaxed);
    // as in the shared screenshot (taken with this, before the frozen screen's windows go up):
    // the caller's own windows stay in it (issue #54)
    let options: HashMap<&str, Value> = HashMap::from([
        ("include-cursor", Value::from(include_cursor)),
        ("native-resolution", Value::from(true)),
        ("hide-caller-windows", Value::from(false)),
    ]);
    let reply: Result<HashMap<String, OwnedValue>, zbus::Error> =
        proxy.call("CaptureScreen", &(name, options, Fd::from(std::os::fd::AsFd::as_fd(&writer))));
    drop(writer); // KWin keeps its own copy until it's done: then the reader ends
    let reply = reply.map_err(|err| {
        if err.to_string().contains("NoAuthorized") || err.to_string().contains("not authorized") {
            CAPTURE_REFUSED.store(true, Ordering::Relaxed);
        }
        format!("KWin screenshot of {name}: {err}")
    })?;
    let data = reading.join().map_err(|_| "reading the screenshot failed")?.map_err(|err| format!("reading the screenshot: {err}"))?;
    let number = |key: &str| reply.get(key).and_then(|v| u32::try_from(v).ok()).ok_or(format!("KWin screenshot: no {key}"));
    raw_to_rgba(&data, number("width")?, number("height")?, number("stride")?, number("format")?)
}

/// KWin's raw pixels (a QImage format number) to RGBA. The screen is opaque,
/// so a premultiplied format needs no undoing.
fn raw_to_rgba(data: &[u8], width: u32, height: u32, stride: u32, format: u32) -> Result<crate::freeze::Screenshot, String> {
    // QImage: 4 RGB32, 5 ARGB32, 6 ARGB32 premultiplied (B G R A in memory),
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
mod test_screens_tests {
    #[test]
    fn test_screens_load_each_named_picture_and_skip_bad_ones() {
        let dir = std::env::temp_dir().join(format!("archtoys-test-screens-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.png");
        image::RgbaImage::from_pixel(4, 3, image::Rgba([1, 2, 3, 255])).save(&a).unwrap();
        let spec = format!("DP-1={}, broken , HDMI-A-1=/nonexistent.png,Virtual-2={}", a.display(), a.display());
        let got = super::test_screens(&spec);
        let names: Vec<_> = got.iter().map(|(n, s)| (n.as_str(), s.width, s.height)).collect();
        assert_eq!(names, [("DP-1", 4, 3), ("Virtual-2", 4, 3)]);
        assert!(a.exists(), "the test's own file is kept (a copy is loaded)");
        std::fs::remove_dir_all(&dir).ok();
    }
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

#[cfg(test)]
mod hunt_tests {
    use super::*;

    #[test]
    fn kwin_answers_survive_garbage() {
        for t in crate::hunt::texts() {
            let _ = parse_geometry(&t);
        }
        for t in ["1e40,1e40,500,500", "NaN,0,500,500", "0,0,inf,500", "-1e40,0,100,100", "0,0,0,0", "1,2,3"] {
            if let Some([_, _, w, h]) = parse_geometry(t) {
                assert!((100..20000).contains(&w) && (100..20000).contains(&h));
            }
        }
        let mut rng = crate::hunt::Rng::new(0x6e1);
        for _ in 0..2000 {
            let len = rng.below(4096) as usize;
            let data = rng.bytes(len);
            let edge = [0, 1, 2, 3, 4, 64, u32::MAX];
            let pick = |rng: &mut crate::hunt::Rng| edge[rng.below(edge.len() as u64) as usize];
            let (w, h, stride) = (pick(&mut rng), pick(&mut rng), pick(&mut rng));
            let format = [0, 4, 5, 6, 16, 17, 18, 99][rng.below(8) as usize];
            if let Ok(shot) = raw_to_rgba(&data, w, h, stride, format) {
                assert_eq!(shot.rgba.len() as u64, w as u64 * h as u64 * 4);
            }
        }
    }
}
