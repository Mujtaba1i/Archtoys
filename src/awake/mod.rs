//! Awake: keeps the computer awake for a chosen time. Asks the desktop portal to
//! inhibit suspend (and idle when the screen stays on), with logind as the fallback.
//! Easter egg: while it's on, the sidebar cup sometimes puffs steam.

pub mod clock;

use crate::{AppWindow, Awake, AwakePanel};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zbus::zvariant::{OwnedFd, OwnedObjectPath, Value};

/// The lengths on the page, in minutes (6 = until turned off, 7 = until a time).
pub const LENGTHS: [u64; 6] = [15, 30, 60, 120, 240, 480];
pub const FOREVER: i32 = 6;
pub const UNTIL: i32 = 7;

/// Holding one of these keeps the computer awake. Dropping it lets it sleep.
enum Inhibitor {
    // closing the handle lets go (so does the connection closing)
    Portal(zbus::blocking::Connection, OwnedObjectPath),
    // logind lets go when the descriptor closes
    Logind(#[allow(dead_code)] OwnedFd),
}

impl Drop for Inhibitor {
    fn drop(&mut self) {
        if let Inhibitor::Portal(conn, handle) = self {
            let _ = conn.call_method(
                Some("org.freedesktop.portal.Desktop"),
                handle.as_str(),
                Some("org.freedesktop.portal.Request"),
                "Close",
                &(),
            );
        }
    }
}

/// Asks the desktop to stay awake: suspend always, idle (the screen) too when `screen_on`.
fn inhibit(screen_on: bool) -> Result<Inhibitor, String> {
    let portal = || -> Result<Inhibitor, String> {
        let conn = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
        let flags: u32 = if screen_on { 4 | 8 } else { 4 };
        let mut options: HashMap<&str, Value> = HashMap::new();
        options.insert("reason", Value::from("Archtoys Awake"));
        options.insert("handle_token", Value::from(crate::portal::new_token("archtoys_awake")));
        let reply = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.Inhibit"),
                "Inhibit",
                &("", flags, options),
            )
            .map_err(|e| e.to_string())?;
        let handle: OwnedObjectPath = reply.body().deserialize().map_err(|e| e.to_string())?;
        Ok(Inhibitor::Portal(conn, handle))
    };
    let logind = || -> Result<Inhibitor, String> {
        let conn = zbus::blocking::Connection::system().map_err(|e| e.to_string())?;
        let what = if screen_on { "sleep:idle" } else { "sleep" };
        let reply = conn
            .call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                Some("org.freedesktop.login1.Manager"),
                "Inhibit",
                &(what, "Archtoys", "Awake keeps the computer awake", "block"),
            )
            .map_err(|e| e.to_string())?;
        let fd: OwnedFd = reply.body().deserialize().map_err(|e| e.to_string())?;
        Ok(Inhibitor::Logind(fd))
    };
    portal().or_else(|portal_err| {
        logind().map_err(|logind_err| format!("the desktop said no ({portal_err}), and so did logind ({logind_err})"))
    })
}

struct Session {
    _inhibitor: Inhibitor,
    choice: i32,
    started: Instant,
    // None: until turned off
    end: Option<Instant>,
    end_wall: Option<SystemTime>,
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    static TICK: slint::Timer = slint::Timer::default();
    static PUFF: slint::Timer = slint::Timer::default();
    static PANEL: RefCell<Option<AwakePanel>> = const { RefCell::new(None) };
    static UI: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
    static PERSIST: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

fn main_ui() -> Option<AppWindow> {
    UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade()))
}

/// Runs `f` on the Awake global of the main window and of the tray panel.
fn each_global(f: impl Fn(&Awake)) {
    if let Some(ui) = main_ui() {
        f(&ui.global::<Awake>());
    }
    PANEL.with(|p| {
        if let Some(panel) = p.borrow().as_ref() {
            f(&panel.global::<Awake>());
        }
    });
}

/// The page's clock, counting down each second: "14:59", "1:25:00".
pub fn clock_text(left: Duration) -> String {
    let s = left.as_millis().div_ceil(1000) as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// A length in words: "35 min", "2 h", "2 h 4 min".
fn span_text(mins: u64) -> String {
    match (mins / 60, mins % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// Home's badge: "1:25 left", "25 min left".
pub fn short_text(left: Duration) -> String {
    let m = left.as_secs().div_ceil(60);
    if m >= 60 {
        format!("{}:{:02} left", m / 60, m % 60)
    } else {
        format!("{m} min left")
    }
}

/// Shows the session (or nothing) everywhere, and keeps the tray's line in step.
fn render() {
    let state = SESSION.with(|s| {
        s.borrow().as_ref().map(|s| {
            let now = Instant::now();
            match s.end {
                Some(end) => {
                    let left = end.saturating_duration_since(now);
                    let total = end.saturating_duration_since(s.started).max(Duration::from_secs(1));
                    let until = s.end_wall.map(|w| format!("Awake until {}", clock::time_text(w))).unwrap_or_default();
                    // gone + left = the whole length, both in whole minutes
                    let whole = (total.as_secs() + 30) / 60;
                    let gone = format!("{} of {} gone", span_text(whole.saturating_sub(left.as_secs().div_ceil(60))), span_text(whole));
                    (s.choice, clock_text(left), short_text(left), until, gone, left.as_secs_f32() / total.as_secs_f32())
                }
                // no countdown: words, the size of "Awake is off"
                None => (s.choice, "Staying awake".to_string(), "On".to_string(), "Until you turn it off".to_string(), String::new(), 1.0),
            }
        })
    });
    each_global(|g| match &state {
        Some((choice, left, short, until, gone, fraction)) => {
            g.set_running(true);
            g.set_choice(*choice);
            g.set_left(left.as_str().into());
            g.set_left_short(short.as_str().into());
            g.set_until(until.as_str().into());
            g.set_gone(gone.as_str().into());
            g.set_fraction(*fraction);
        }
        None => {
            g.set_running(false);
            g.set_choice(-1);
            g.set_puff(false);
        }
    });
    crate::tray::set_awake(state.as_ref().map(|(_, _, short, _, _, _)| short.clone()));
}

/// Whether the note that the tile is hidden next to Caffeine was given (config: awake_caffeine_told).
static CAFFEINE_TOLD: AtomicBool = AtomicBool::new(false);

pub fn caffeine_told() -> bool {
    CAFFEINE_TOLD.load(Ordering::Relaxed)
}

pub fn set_caffeine_told(told: bool) {
    CAFFEINE_TOLD.store(told, Ordering::Relaxed);
}

fn persist() {
    PERSIST.with(|p| {
        if let Some(p) = p.borrow().as_ref() {
            p()
        }
    });
}

/// Caffeine has its own Quick Settings tile, so Awake's is hidden next to it:
/// said once, and Settings gets the switch that shows it.
pub(crate) fn caffeine_seen(installed: bool) {
    if let Some(ui) = main_ui() {
        ui.global::<Awake>().set_caffeine(installed);
    }
    if installed && CAFFEINE_TOLD.load(Ordering::Relaxed) {
        crate::ci_note("awake: Caffeine note given before");
    }
    if installed && !CAFFEINE_TOLD.swap(true, Ordering::Relaxed) {
        persist();
        std::thread::spawn(|| {
            crate::portal::notify(
                "Awake's tile is hidden",
                "You have Caffeine, which has its own tile in Quick Settings. To show Awake's too, turn it on in Archtoys, Settings, Awake.",
            )
        });
    }
    send_tile();
}

/// Tells the GNOME helper whether to show Awake's tile next to Caffeine (the setting).
pub(crate) fn send_tile() {
    if let Some(ui) = main_ui() {
        crate::gnome::set_awake_tile(ui.global::<Awake>().get_tile_with_caffeine());
    }
}

fn screen_on() -> bool {
    main_ui().map(|ui| ui.global::<Awake>().get_screen_on()).unwrap_or(true)
}

/// Starts (or restarts with a new length). `end_wall` None: until turned off.
fn begin(choice: i32, end_wall: Option<SystemTime>) {
    let inhibitor = match inhibit(screen_on()) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("awake: couldn't keep the computer awake: {e}");
            each_global(|g| g.set_error("Your desktop didn't let Archtoys keep the computer awake".into()));
            return;
        }
    };
    each_global(|g| g.set_error("".into()));
    let now = Instant::now();
    let end = end_wall.map(|w| now + w.duration_since(SystemTime::now()).unwrap_or_default());
    SESSION.with(|s| *s.borrow_mut() = Some(Session { _inhibitor: inhibitor, choice, started: now, end, end_wall }));
    TICK.with(|t| t.start(slint::TimerMode::Repeated, Duration::from_secs(1), tick));
    schedule_puff();
    render();
}

fn stop() {
    SESSION.with(|s| *s.borrow_mut() = None);
    TICK.with(|t| t.stop());
    PUFF.with(|t| t.stop());
    render();
}

/// The app's clock stops while the computer sleeps, so the end is taken from the
/// wall clock (else "until 18:30" ran late by as long as it slept).
fn end_from_wall(wall: SystemTime, wall_now: SystemTime, now: Instant) -> Instant {
    now + wall.duration_since(wall_now).unwrap_or_default()
}

fn tick() {
    let done = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let Some(s) = s.as_mut() else { return false };
        let now = Instant::now();
        s.end = s.end_wall.map(|wall| end_from_wall(wall, SystemTime::now(), now));
        s.end.is_some_and(|end| now >= end)
    });
    if done {
        stop();
        std::thread::spawn(notify_time_up);
    } else {
        render();
    }
}

/// Easter egg: every 3 to 15 minutes at random, the sidebar cup puffs for under a second.
fn schedule_puff() {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0) as u64;
    let wait = Duration::from_secs(180 + nanos % 720);
    PUFF.with(|t| {
        t.start(slint::TimerMode::SingleShot, wait, || {
            if SESSION.with(|s| s.borrow().is_some()) {
                each_global(|g| g.set_puff(true));
                slint::Timer::single_shot(Duration::from_millis(900), || {
                    each_global(|g| g.set_puff(false));
                    schedule_puff();
                });
            }
        })
    });
}

/// "Time's up", through the desktop's notifications.
fn notify_time_up() {
    crate::portal::notify("Time's up", "Awake stopped. Your computer can sleep again.");
}

fn start_choice(choice: i32) {
    let running = SESSION.with(|s| s.borrow().as_ref().map(|s| s.choice));
    // the chosen length clicked again stops it
    if running == Some(choice) {
        stop();
        return;
    }
    match choice {
        UNTIL => open_until(),
        FOREVER => begin(FOREVER, None),
        i if (0..6).contains(&i) => begin(i, Some(SystemTime::now() + Duration::from_secs(LENGTHS[i as usize] * 60))),
        _ => {}
    }
}

fn add(minutes: i32) {
    let changed = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let Some(session) = s.as_mut() else { return false };
        let (Some(end), Some(wall)) = (session.end, session.end_wall) else { return false };
        let now = Instant::now();
        let delta = Duration::from_secs(minutes.unsigned_abs() as u64 * 60);
        // never less than a minute left
        let new_end = if minutes >= 0 { end + delta } else { end.checked_sub(delta).unwrap_or(now).max(now + Duration::from_secs(60)) };
        let new_wall = if new_end >= end { wall + (new_end - end) } else { wall - (end - new_end) };
        session.end = Some(new_end);
        session.end_wall = Some(new_wall);
        true
    });
    if changed {
        render();
    }
}

/// The "Until..." dialog, starting an hour from now (on the next quarter hour).
fn open_until() {
    let Some(ui) = main_ui() else { return };
    crate::ui_state::show_window(&ui);
    if ui.get_page() != 4 {
        ui.invoke_go(4);
    }
    let soon = SystemTime::now() + Duration::from_secs(3600);
    let (h, m) = clock::hour_minute(soon);
    let m = (m.div_ceil(15) * 15) % 60;
    let g = ui.global::<Awake>();
    let twelve = g.get_twelve_hour();
    let (shown, pm) = clock::to_shown_hour(h, twelve);
    // "07" on a 24-hour clock, "7" with AM/PM
    g.set_until_hour(if twelve { shown.to_string() } else { format!("{shown:02}") }.into());
    g.set_until_minute(format!("{m:02}").into());
    g.set_until_pm(pm);
    until_changed();
    g.set_until_open(true);
}

/// The time the dialog's fields say, as the next such moment.
fn until_target() -> Option<SystemTime> {
    let ui = main_ui()?;
    let g = ui.global::<Awake>();
    let hour: u32 = g.get_until_hour().trim().parse().ok()?;
    let minute: u32 = g.get_until_minute().trim().parse().ok()?;
    let hour = clock::from_shown_hour(hour, g.get_twelve_hour(), g.get_until_pm())?;
    if minute > 59 {
        return None;
    }
    clock::next_time(hour, minute)
}

fn until_changed() {
    let Some(ui) = main_ui() else { return };
    let text = match until_target() {
        Some(target) => {
            let mins = target.duration_since(SystemTime::now()).unwrap_or_default().as_secs().div_ceil(60);
            format!("Awake for {}", span_text(mins))
        }
        None => "Type a time, like 18:30".to_string(),
    };
    ui.global::<Awake>().set_until_preview(text.into());
}

fn start_until() {
    let Some(target) = until_target() else { return };
    if let Some(ui) = main_ui() {
        ui.global::<Awake>().set_until_open(false);
    }
    begin(UNTIL, Some(target));
}

fn screen_changed(on: bool) {
    // both windows and the tray show the same switch
    each_global(|g| g.set_screen_on(on));
    crate::tray::set_awake_screen(on);
    persist();
    // asked again with the new flags, keeping the time
    let current = SESSION.with(|s| s.borrow().as_ref().map(|s| (s.choice, s.end_wall)));
    if let Some((choice, wall)) = current {
        let started = SESSION.with(|s| s.borrow().as_ref().map(|s| s.started));
        SESSION.with(|s| *s.borrow_mut() = None);
        begin(choice, wall);
        if let Some(started) = started {
            SESSION.with(|s| {
                if let Some(s) = s.borrow_mut().as_mut() {
                    s.started = started;
                }
            });
        }
        render();
    }
}

/// Connects the callbacks of a window's Awake global (the main window's, or the tray panel's).
fn wire(g: &Awake, panel: bool) {
    g.on_start(start_choice);
    g.on_stop(stop);
    g.on_add(add);
    g.on_until_changed(until_changed);
    g.on_tile_changed(send_tile);
    g.on_start_until(start_until);
    // the window whose switch moved already holds the new value
    g.on_screen_changed(move || {
        let on = if panel {
            panel_handle().map(|p| p.global::<Awake>().get_screen_on())
        } else {
            main_ui().map(|ui| ui.global::<Awake>().get_screen_on())
        };
        screen_changed(on.unwrap_or(true));
    });
    g.on_open_app(|| {
        close_panel();
        if let Some(ui) = main_ui() {
            crate::ui_state::show_window(&ui);
            if ui.get_page() != 4 {
                ui.invoke_go(4);
            }
        }
    });
}

fn panel_handle() -> Option<AwakePanel> {
    PANEL.with(|p| p.borrow().as_ref().map(|p| p.clone_strong()))
}

pub(crate) fn install(ui: &AppWindow, persist: impl Fn() + 'static) {
    UI.with(|u| *u.borrow_mut() = Some(ui.as_weak()));
    PERSIST.with(|p| *p.borrow_mut() = Some(Box::new(persist)));
    wire(&ui.global::<Awake>(), false);
    if crate::kwin::kde_wayland() {
        if let Err(err) = place_panel() {
            eprintln!("awake: KWin can't put the tray's small window by the mouse ({err})");
        }
    }
}

/// The clock's format for the hour fields, asked once when Awake's page or tray window
/// first shows (v1.3.2), not at every start: it starts a program.
pub(crate) fn ask_clock() {
    thread_local!(static ASKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    let Some(ui) = main_ui() else { return };
    if ASKED.with(|a| a.replace(true)) {
        return;
    }
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let twelve = clock::system_12h_cached();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.global::<Awake>().set_twelve_hour(twelve);
            if let Some(panel) = panel_handle() {
                panel.global::<Awake>().set_twelve_hour(twelve);
            }
            render();
        });
    });
}

/// Wayland doesn't let an app place its window. On KDE Wayland this KWin script puts
/// Awake's tray window by the mouse, inside the work area. Loaded once at startup.
fn place_panel() -> Result<(), String> {
    crate::kwin::run("archtoys-awake-panel", "awake-panel", PANEL_JS)
}

const PANEL_JS: &str = r#"// By the tray icon the mouse just clicked: with the panel at the bottom the
// window sits right on it and grows upward (a timer started), its bottom edge
// staying put; with the panel at the top it hangs right under it. Always inside
// the work area. Plain numbers, read once when the window opens: a point read
// from KWin can follow the live value (Plasma 6), and then each click inside
// the window moved it up to that click whenever it grew or shrank (v1.0.1).
function place(w) {
    if (w.caption !== "Archtoys Awake" || w.resourceClass !== "archtoys") return;
    const mouse = workspace.cursorPos, cx = mouse.x, cy = mouse.y;
    const area = workspace.clientArea(KWin.MaximizeArea, w);
    const ax = area.x, ay = area.y, aw = area.width, ah = area.height;
    const low = cy > ay + ah / 2;
    const fit = h => {
        const y = low ? Math.min(cy - 12, ay + ah) - h : Math.max(cy + 12, ay);
        return Math.max(ay, Math.min(y, ay + ah - h));
    };
    const first = w.frameGeometry, width = first.width, height = first.height;
    const x = Math.max(ax, Math.min(cx - width / 2, ax + aw - width));
    w.frameGeometry = {x: x, y: fit(height), width: width, height: height};
    const changed = w.frameGeometryChanged || w.geometryChanged;
    if (changed) changed.connect(() => {
        const n = w.frameGeometry, nx = n.x, ny = n.y, nw = n.width, nh = n.height;
        const y = fit(nh);
        if (y !== ny) w.frameGeometry = {x: nx, y: y, width: nw, height: nh};
    });
}
(workspace.windowAdded || workspace.clientAdded).connect(place);
"#;

fn close_panel() {
    PANEL.with(|p| {
        if let Some(panel) = p.borrow().as_ref() {
            let _ = panel.hide();
        }
    });
}

/// A click on the tray icon: Awake's small window, over the tray, or away
/// again when it's already open.
pub(crate) fn toggle_panel(x: i32, y: i32) {
    ask_clock();
    let open = PANEL.with(|p| p.borrow().as_ref().is_some_and(|p| p.window().is_visible()));
    if open {
        close_panel();
        return;
    }
    let made = PANEL.with(|p| p.borrow().is_some());
    if !made {
        let Ok(panel) = AwakePanel::new() else { return };
        wire(&panel.global::<Awake>(), true);
        panel.on_closed(close_panel);
        crate::window::close_when_unfocused(panel.window(), std::rc::Rc::new(close_panel));
        PANEL.with(|p| *p.borrow_mut() = Some(panel));
    }
    if let Some(panel) = panel_handle() {
        if let Some(ui) = main_ui() {
            let skin = ui.global::<crate::Skin>();
            let ps = panel.global::<crate::Skin>();
            ps.set_theme(skin.get_theme());
            ps.set_dark_t(skin.get_dark_t());
            ps.set_still(skin.get_still());
            ps.set_aurora(skin.get_aurora());
            ps.set_real_shadows(!crate::cpu_drawn());
            let g = ui.global::<Awake>();
            let pg = panel.global::<Awake>();
            pg.set_screen_on(g.get_screen_on());
            pg.set_twelve_hour(g.get_twelve_hour());
        }
        let _ = panel.show();
        // over the tray icon, usually at the bottom (X11 only: on KDE Wayland the KWin
        // script does it, other Wayland desktops place it themselves)
        if x > 0 || y > 0 {
            let size = panel.window().size();
            let px = (x - size.width as i32 / 2).max(0);
            let py = if y > 400 { (y - size.height as i32 - 12).max(0) } else { y + 12 };
            panel.window().set_position(slint::PhysicalPosition::new(px, py));
        }
    }
    render();
}

/// The tray menu's choices.
pub(crate) fn tray_start(choice: i32) {
    start_choice(choice);
}

pub(crate) fn tray_stop() {
    stop();
}

pub(crate) fn tray_add(minutes: i32) {
    add(minutes);
}

pub(crate) fn tray_screen(on: bool) {
    screen_changed(on);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn awake_until_a_time_ends_on_time_after_the_computer_slept() {
        let now = Instant::now();
        let wall_now = SystemTime::now();
        // an hour asleep: the wall clock is past 18:30, the app's clock isn't
        let until = wall_now - Duration::from_secs(60);
        assert!(end_from_wall(until, wall_now, now) <= now, "it ends at the next tick");
        let later = wall_now + Duration::from_secs(600);
        assert_eq!(end_from_wall(later, wall_now, now), now + Duration::from_secs(600));
    }

    #[test]
    fn the_panel_script_reads_the_mouse_once() {
        // the mouse only when the window opens, as numbers: a re-fit that reads it
        // again follows the clicks inside the window upward
        assert_eq!(PANEL_JS.matches("cursorPos").count(), 1);
        let handler = PANEL_JS.split("changed.connect").nth(1).unwrap();
        assert!(!handler.contains("cursorPos") && !handler.contains("mouse"));
    }

    #[test]
    fn time_left_reads_like_a_clock() {
        assert_eq!(clock_text(Duration::from_secs(5100)), "1:25:00");
        assert_eq!(clock_text(Duration::from_secs(900)), "15:00");
        assert_eq!(clock_text(Duration::from_millis(899_200)), "15:00");
        assert_eq!(clock_text(Duration::from_secs(899)), "14:59");
        assert_eq!(clock_text(Duration::from_secs(9)), "0:09");
        assert_eq!(span_text(35), "35 min");
        assert_eq!(span_text(120), "2 h");
        assert_eq!(span_text(124), "2 h 4 min");
        assert_eq!(short_text(Duration::from_secs(5140)), "1:26 left");
        assert_eq!(short_text(Duration::from_secs(1500)), "25 min left");
        assert_eq!(short_text(Duration::from_secs(1)), "1 min left");
    }

    #[test]
    fn the_lengths_are_the_page_s() {
        assert_eq!(LENGTHS, [15, 30, 60, 120, 240, 480]);
    }
}
