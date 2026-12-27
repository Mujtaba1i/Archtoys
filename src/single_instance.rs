//! One copy at a time: a lock file the kernel frees on a crash, plus a D-Bus name a second launch asks to act.
//! Two copies would save the config at once and register the hotkey and tray icon twice.

use crate::hotkey::Trigger;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};
use zbus::blocking::Connection;

const BUS_NAME: &str = "io.github.Mujtaba1i.Archtoys";
const OBJECT_PATH: &str = "/io/github/Mujtaba1i/Archtoys";

pub enum Lock {
    /// Keep this alive until the app exits.
    Held(#[allow(dead_code)] File),
    TakenByAnother,
    /// The lock file couldn't be used. Run anyway rather than not at all.
    Unavailable,
}

fn user_id() -> u32 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0)
}

fn lock_path() -> PathBuf {
    // a Flatpak's runtime folder is new for each run: the shared one
    if let Some(dir) = crate::sandbox::shared_runtime_dir() {
        return dir.join("archtoys.lock");
    }
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) => PathBuf::from(dir).join("archtoys.lock"),
        // /tmp is shared by every user: the user id keeps them from locking each other out
        None => std::env::temp_dir().join(format!("archtoys-{}.lock", user_id())),
    }
}

pub fn acquire() -> Lock {
    acquire_at(&lock_path())
}

fn acquire_at(path: &Path) -> Lock {
    let file = match File::options().create(true).truncate(false).write(true).open(path) {
        Ok(file) => file,
        Err(err) => {
            eprintln!("single instance: can't open the lock file: {err}");
            return Lock::Unavailable;
        }
    };
    match file.try_lock() {
        Ok(()) => Lock::Held(file),
        Err(TryLockError::WouldBlock) => Lock::TakenByAnother,
        Err(TryLockError::Error(err)) => {
            eprintln!("single instance: can't lock: {err}");
            Lock::Unavailable
        }
    }
}

/// `method`: "Show", "Pick", "Extract", "Measure" or "Screenshot".
pub fn send(method: &str) -> Result<(), String> {
    let conn = Connection::session().map_err(|err| format!("session bus: {err}"))?;
    // right after its start, the first copy holds the lock but may not have its D-Bus name yet
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match conn.call_method(Some(BUS_NAME), OBJECT_PATH, Some(BUS_NAME), method, &()) {
            Ok(_) => return Ok(()),
            Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(100)),
            Err(err) => return Err(err.to_string()),
        }
    }
}

/// Hands an Image Resizer job to the running copy.
pub fn send_resize(action: &str, files: &[String]) -> Result<(), String> {
    let conn = Connection::session().map_err(|err| format!("session bus: {err}"))?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match conn.call_method(Some(BUS_NAME), OBJECT_PATH, Some(BUS_NAME), "Resize", &(action, files)) {
            Ok(_) => return Ok(()),
            Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(100)),
            Err(err) => return Err(err.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_launch_finds_the_lock_taken_until_the_first_one_ends() {
        let path = std::env::temp_dir().join(format!("archtoys-lock-test-{}.lock", std::process::id()));
        let first = acquire_at(&path);
        assert!(matches!(first, Lock::Held(_)));
        assert!(matches!(acquire_at(&path), Lock::TakenByAnother));
        drop(first); // the first copy ends: the system frees the lock
        assert!(matches!(acquire_at(&path), Lock::Held(_)));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn without_a_runtime_folder_the_name_carries_the_user_id() {
        let name = std::env::temp_dir().join(format!("archtoys-{}.lock", user_id()));
        assert!(name.to_string_lossy().contains("archtoys-"));
    }
}

struct Remote {
    show: Trigger,
    pick: Trigger,
    extract: Trigger,
    measure: Trigger,
    screenshot: Trigger,
    resize: ResizeTrigger,
    tray: TrayTrigger,
}

/// The GNOME helper's tray menu: an action and its number (gnome.rs).
pub type TrayTrigger = std::sync::Arc<dyn Fn(String, i32) + Send + Sync>;

/// Image Resizer's start: the action and the files.
pub type ResizeTrigger = std::sync::Arc<dyn Fn(String, Vec<String>) + Send + Sync>;

#[zbus::interface(name = "io.github.Mujtaba1i.Archtoys")]
impl Remote {
    fn show(&self) {
        (self.show)();
    }

    fn pick(&self) {
        (self.pick)();
    }

    fn extract(&self) {
        (self.extract)();
    }

    fn measure(&self) {
        (self.measure)();
    }

    fn screenshot(&self) {
        (self.screenshot)();
    }

    /// Image Resizer from a file manager's menu: an action and the files (full paths).
    fn resize(&self, action: &str, files: Vec<String>) {
        (self.resize)(action.to_string(), files);
    }

    /// The GNOME helper's tray: "open", "extract", "awake-start" (length's number), "awake-add" (minutes), "awake-stop",
    /// "awake-screen" (1 on, 0 off), "quit", and "hello" when it sees Archtoys start (icon and window place are resent).
    fn tray_action(&self, action: &str, value: i32) {
        (self.tray)(action.to_string(), value);
    }

    /// FancyZones' KWin tiles script (zones/kde.rs) when it's done: "ok" or what went wrong.
    fn zones_tiles(&self, result: &str) {
        let result = result.to_string();
        let _ = slint::invoke_from_event_loop(move || crate::zones::tiles_reported(&result));
    }

    /// The GNOME helper (FancyZones): a window is dragged on monitor `connector`
    /// (its geometry and work area), the pointer at (x, y), the key held or not.
    fn zone_drag(&self, connector: &str, monitor: Vec<i32>, work: Vec<i32>, x: i32, y: i32, held: bool) {
        let (Ok(m), Ok(w)) = (<[i32; 4]>::try_from(monitor), <[i32; 4]>::try_from(work)) else { return };
        if !crate::zones::on_screen(m[0], m[1], m[2], m[3]) || !crate::zones::on_screen(w[0], w[1], w[2], w[3]) {
            return;
        }
        let connector = connector.to_string();
        let _ = slint::invoke_from_event_loop(move || crate::zones::gnome_dragged(&connector, m.into(), w.into(), x, y, held));
    }

    /// The GNOME helper before v1.1.0: the drag ended.
    fn zone_drop(&self) {
        let _ = slint::invoke_from_event_loop(crate::zones::gnome_dropped);
    }

    /// The GNOME helper: the drag ended here, so the window lands in that zone even if the last ZoneDrag was lost.
    fn zone_drop_at(&self, connector: &str, monitor: Vec<i32>, work: Vec<i32>, x: i32, y: i32, held: bool) {
        let (Ok(m), Ok(w)) = (<[i32; 4]>::try_from(monitor), <[i32; 4]>::try_from(work)) else {
            let _ = slint::invoke_from_event_loop(crate::zones::gnome_dropped);
            return;
        };
        if !crate::zones::on_screen(m[0], m[1], m[2], m[3]) || !crate::zones::on_screen(w[0], w[1], w[2], w[3]) {
            let _ = slint::invoke_from_event_loop(crate::zones::gnome_dropped);
            return;
        }
        let connector = connector.to_string();
        let _ = slint::invoke_from_event_loop(move || {
            crate::zones::gnome_dragged(&connector, m.into(), w.into(), x, y, held);
            crate::zones::gnome_dropped();
        });
    }

    /// FancyZones' KDE drag script (zones/kde.rs): "DP-1;x,y,w,h;x,y,w,h;x,y" (screen, work area, pointer).
    /// Answers where the window and Archtoys' small window would go, "x,y,w,h;x,y,w,h" (see zones::kde_dragged).
    fn kde_zone_drag(&self, step: &str) -> String {
        let Some(drag) = crate::zones::kde_drag(step) else { return String::new() };
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = slint::invoke_from_event_loop(move || {
            let _ = tx.send(crate::zones::kde_dragged(drag));
        });
        rx.recv_timeout(std::time::Duration::from_millis(200)).unwrap_or_default()
    }

    /// The drag script: KWin grew Archtoys' bar into the strip (zones::show_compact).
    fn kde_zones_grown(&self) {
        let _ = slint::invoke_from_event_loop(crate::zones::kde_grown);
    }

    /// The drag script: dropped at `step` (as KdeZoneDrag says it). Answers where it goes, "x,y,w,h" ("" nowhere).
    fn kde_zone_drop(&self, step: &str) -> String {
        let drag = crate::zones::kde_drag(step);
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = slint::invoke_from_event_loop(move || {
            let _ = tx.send(crate::zones::kde_dropped(drag));
        });
        rx.recv_timeout(std::time::Duration::from_millis(500)).unwrap_or_default()
    }

    /// The GNOME helper: Win + an arrow key ("left", "right", "up", "down") on the
    /// focused window on monitor `connector`, its frame and the work area.
    fn zone_arrow(&self, connector: &str, dir: &str, frame: Vec<i32>, work: Vec<i32>) {
        let (Ok(f), Ok(w)) = (<[i32; 4]>::try_from(frame), <[i32; 4]>::try_from(work)) else { return };
        let Some(dir) = crate::zones::layout::Dir::parse(dir) else { return };
        let connector = connector.to_string();
        let _ = slint::invoke_from_event_loop(move || crate::zones::gnome_arrow(&connector, dir, f.into(), w.into()));
    }

    /// The GNOME helper: Win + Ctrl + a number (1 to 9) on the focused window on monitor `connector`.
    fn zone_number(&self, connector: &str, n: i32, work: Vec<i32>) {
        let Ok(w) = <[i32; 4]>::try_from(work) else { return };
        let (connector, n) = (connector.to_string(), n.max(0) as usize);
        let _ = slint::invoke_from_event_loop(move || crate::zones::gnome_zone(&connector, n, w.into()));
    }

    /// The KWin script (kwin.rs) or the GNOME helper: where the main window was, "x,y,w,h".
    fn save_geometry(&self, geometry: &str) {
        if let Some(g) = crate::kwin::parse_geometry(geometry) {
            crate::kwin::set_geometry(Some(g));
        }
    }
}

/// Starts answering later launches. Keep the connection alive.
pub fn serve(
    show: Trigger,
    pick: Trigger,
    extract: Trigger,
    measure: Trigger,
    screenshot: Trigger,
    resize: ResizeTrigger,
    tray: TrayTrigger,
) -> Option<Connection> {
    let result = zbus::blocking::connection::Builder::session()
        .and_then(|builder| builder.name(BUS_NAME))
        .and_then(|builder| builder.serve_at(OBJECT_PATH, Remote { show, pick, extract, measure, screenshot, resize, tray }))
        .and_then(|builder| builder.build());
    match result {
        Ok(conn) => Some(conn),
        Err(err) => {
            eprintln!("single instance: can't listen on D-Bus ({err}), so a second launch will just exit");
            None
        }
    }
}
