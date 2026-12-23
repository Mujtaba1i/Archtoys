//! FancyZones on X11. XInput 2 raw button events (they come even while the window manager moves a window)
//! wake a thread, and while the left button is down an active window that moves is being dragged.
//! On the drop it's moved with _NET_MOVERESIZE_WINDOW, so the window manager handles the frame.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use x11rb::connection::Connection as _;
use x11rb::protocol::xinput::{self, ConnectionExt as _, XIEventMask};
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask, GrabMode, ModMask, StackMode, Window,
    WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

/// Not XWayland under a Wayland desktop.
pub(super) fn session() -> bool {
    match std::env::var("XDG_SESSION_TYPE") {
        Ok(kind) if !kind.is_empty() => kind.eq_ignore_ascii_case("x11"),
        _ => std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_some(),
    }
}

fn key_mask(key: &str) -> u16 {
    match key {
        "Ctrl" => 4,
        "Alt" => 8,
        "Super" => 64,
        _ => 1,
    }
}

const BUTTON1: u16 = 0x100;

/// The window manager has Win + arrow keys.
pub(super) static ARROWS_TAKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const ARROWS: [(u32, super::layout::Dir); 4] = [
    (0xff51, super::layout::Dir::Left),
    (0xff52, super::layout::Dir::Up),
    (0xff53, super::layout::Dir::Right),
    (0xff54, super::layout::Dir::Down),
];

/// Super + an arrow, Super + Ctrl + a number, Super + Ctrl + Page Down.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Arrow(super::layout::Dir),
    Zone(usize),
    Cycle,
}

const SUPER: u16 = 64;
const SUPER_CTRL: u16 = 64 | 4;

fn key_codes(conn: &RustConnection, syms: &[u32]) -> Vec<Option<u8>> {
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let Some(map) = conn.get_keyboard_mapping(min, max - min + 1).ok().and_then(|c| c.reply().ok()) else { return vec![None; syms.len()] };
    let per = map.keysyms_per_keycode.max(1) as usize;
    syms.iter().map(|sym| map.keysyms.chunks(per).position(|k| k.contains(sym)).map(|i| min + i as u8)).collect()
}

/// (keycode, modifiers, action)
fn zone_keys(conn: &RustConnection) -> Vec<(u8, u16, Act)> {
    let mut wanted: Vec<(u32, u16, Act)> = ARROWS.iter().map(|(sym, dir)| (*sym, SUPER, Act::Arrow(*dir))).collect();
    // '1' to '9', then Page Down
    wanted.extend((1..=9u32).map(|n| (0x30 + n, SUPER_CTRL, Act::Zone(n as usize))));
    wanted.push((0xff56, SUPER_CTRL, Act::Cycle));
    let codes = key_codes(conn, &wanted.iter().map(|w| w.0).collect::<Vec<_>>());
    wanted.into_iter().zip(codes).filter_map(|((_, mods, act), code)| code.map(|c| (c, mods, act))).collect()
}

/// Grabs with Caps Lock and Num Lock on or off too. False: another program has them.
fn grab_keys(conn: &RustConnection, root: Window, keys: &[(u8, u16, Act)], take: bool) -> bool {
    let mut ok = true;
    for (code, base, _) in keys {
        for extra in [0u16, 2, 16, 18] {
            let mods = ModMask::from(base | extra);
            if take {
                ok &= conn.grab_key(false, root, mods, *code, GrabMode::ASYNC, GrabMode::ASYNC).is_ok_and(|c| c.check().is_ok());
            } else {
                let _ = conn.ungrab_key(*code, root, mods);
            }
        }
    }
    let _ = conn.flush();
    ok
}

/// Xft.dpi / 96. Never 0: "Xft.dpi: 0" once divided the zones and gaps by zero.
fn xft_scale(resources: &str) -> Option<f64> {
    let dpi = resources.lines().find_map(|l| l.strip_prefix("Xft.dpi:").and_then(|v| v.trim().parse::<f64>().ok()))?;
    Some(dpi / 96.0).filter(|s| s.is_finite() && *s > 0.0)
}

/// From RandR, with the scale winit would use.
/// shortcut: winit also guesses a scale from a monitor's size in mm when
/// Xft.dpi isn't set, not done here, only used before the window is shown.
pub(super) fn monitors() -> Vec<(String, i32, i32, i32, i32, f64)> {
    use x11rb::protocol::randr::ConnectionExt as _;
    let Ok((conn, n)) = x11rb::connect(None) else { return Vec::new() };
    let root = conn.setup().roots[n].root;
    let scale = std::env::var("WINIT_X11_SCALE_FACTOR")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or_else(|| {
            conn.get_property(false, root, AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING, 0, 100_000)
                .ok()
                .and_then(|c| c.reply().ok())
                .and_then(|r| xft_scale(&String::from_utf8_lossy(&r.value)))
                .unwrap_or(1.0)
        });
    let Some(reply) = conn.randr_get_monitors(root, true).ok().and_then(|c| c.reply().ok()) else { return Vec::new() };
    reply
        .monitors
        .iter()
        .filter(|m| m.width > 0 && m.height > 0)
        .map(|m| {
            let name = conn
                .get_atom_name(m.name)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|r| String::from_utf8_lossy(&r.name).into_owned())
                .unwrap_or_default();
            (name, i32::from(m.x), i32::from(m.y), i32::from(m.width), i32::from(m.height), scale)
        })
        .collect()
}

/// Parked while FancyZones is off, woken when the settings change.
static THREAD: std::sync::OnceLock<std::thread::Thread> = std::sync::OnceLock::new();
/// A message to this window ends the thread's wait for X events.
static WAKER: AtomicU32 = AtomicU32::new(0);

pub(super) fn start() {
    let started = std::thread::Builder::new().name("zones-x11".into()).spawn(|| {
        if let Err(err) = watch() {
            eprintln!("zones: stopped following window drags: {err}");
        }
    });
    match started {
        Ok(handle) => {
            let _ = THREAD.set(handle.thread().clone());
        }
        Err(err) => eprintln!("zones: couldn't follow window drags: {err}"),
    }
}

pub(super) fn wake() {
    if let Some(thread) = THREAD.get() {
        thread.unpark();
    }
    let waker = WAKER.load(Relaxed);
    if waker == 0 {
        return;
    }
    // a round trip, not a flush: a busy X server dropped the message otherwise
    if let Ok((conn, _)) = x11rb::connect(None) {
        let event = ClientMessageEvent::new(32, waker, AtomEnum::NONE, [0u32; 5]);
        let _ = conn.send_event(false, waker, EventMask::NO_EVENT, event);
        let _ = conn.get_input_focus().map(|c| c.reply());
    }
}

fn atom(conn: &RustConnection, name: &str) -> Result<u32, String> {
    Ok(conn.intern_atom(false, name.as_bytes()).map_err(|e| e.to_string())?.reply().map_err(|e| e.to_string())?.atom)
}

fn cardinals(conn: &RustConnection, window: Window, property: u32, kind: impl Into<u32>) -> Vec<u32> {
    conn.get_property(false, window, property, kind, 0, 64)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|r| r.value32().map(|v| v.collect()))
        .unwrap_or_default()
}

struct Drag {
    window: Window,
    start: (i32, i32),
    moving: bool,
    last: Option<(i32, i32, bool)>,
    work: Option<(i32, i32, i32, i32)>,
}

fn watch() -> Result<(), String> {
    let (conn, n) = x11rb::connect(None).map_err(|e| format!("connect: {e}"))?;
    let root = conn.setup().roots[n].root;
    let active_atom = atom(&conn, "_NET_ACTIVE_WINDOW")?;
    let workarea_atom = atom(&conn, "_NET_WORKAREA")?;
    let desktop_atom = atom(&conn, "_NET_CURRENT_DESKTOP")?;
    let active = || cardinals(&conn, root, active_atom, AtomEnum::WINDOW).first().copied().filter(|w| *w != 0);
    let place =
        |w: Window| conn.translate_coordinates(w, root, 0, 0).ok().and_then(|c| c.reply().ok()).map(|r| (r.dst_x as i32, r.dst_y as i32));
    let workarea = || {
        let desk = cardinals(&conn, root, desktop_atom, AtomEnum::CARDINAL).first().copied().unwrap_or(0) as usize;
        let all = cardinals(&conn, root, workarea_atom, AtomEnum::CARDINAL);
        all.get(desk * 4..desk * 4 + 4).or(all.get(0..4)).map(|a| (a[0] as i32, a[1] as i32, a[2] as i32, a[3] as i32))
    };
    // the zones go just under the dragged window's frame, the Snap Assistant's strip over it
    let below = |w: Window| {
        use std::sync::atomic::Ordering::Relaxed;
        let overlay = super::OVERLAY_XID.load(Relaxed);
        if overlay == 0 {
            return;
        }
        if super::SNAPPING.load(Relaxed) {
            let _ = conn.configure_window(overlay, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
            let _ = conn.flush();
            return;
        }
        let mut top = w;
        while let Some(tree) = conn.query_tree(top).ok().and_then(|c| c.reply().ok()) {
            if tree.parent == root || tree.parent == 0 {
                break;
            }
            top = tree.parent;
        }
        let _ = conn.configure_window(overlay, &ConfigureWindowAux::new().sibling(top).stack_mode(StackMode::BELOW));
        let _ = conn.flush();
    };
    let keys = zone_keys(&conn);
    let arrows: Vec<(u8, u16, Act)> = keys.iter().copied().filter(|k| matches!(k.2, Act::Arrow(_))).collect();
    let numbers: Vec<(u8, u16, Act)> = keys.iter().copied().filter(|k| matches!(k.2, Act::Zone(_))).collect();
    let cycles: Vec<(u8, u16, Act)> = keys.iter().copied().filter(|k| k.2 == Act::Cycle).collect();
    let mut grabbed = false;
    // (numbers, cycle key): numbers follow Win + arrow keys, the cycle key has its own switch
    let mut extra = (false, false);
    let mut drag: Option<Drag> = None;
    conn.xinput_xi_query_version(2, 2).map_err(|e| e.to_string())?.reply().map_err(|e| format!("XInput 2: {e}"))?;
    // None: nothing, Some(dragging): buttons, plus moves and keys while dragging
    let mut selected: Option<Option<bool>> = None;
    let mut select = |what: Option<bool>| {
        if selected == Some(what) {
            return;
        }
        selected = Some(what);
        let mut mask = XIEventMask::from(0u32);
        if let Some(dragging) = what {
            mask = XIEventMask::RAW_BUTTON_PRESS | XIEventMask::RAW_BUTTON_RELEASE;
            if dragging {
                mask = mask | XIEventMask::RAW_MOTION | XIEventMask::RAW_KEY_PRESS | XIEventMask::RAW_KEY_RELEASE;
            }
        }
        let masks = [xinput::EventMask { deviceid: xinput::Device::ALL_MASTER.into(), mask: vec![mask] }];
        let _ = conn.xinput_xi_select_events(root, &masks);
        let _ = conn.flush();
    };
    let waker = conn.generate_id().map_err(|e| e.to_string())?;
    conn.create_window(0, waker, root, -1, -1, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new()).map_err(|e| e.to_string())?;
    conn.flush().map_err(|e| e.to_string())?;
    WAKER.store(waker, Relaxed);
    let mut down = false;
    let mut last_move = Instant::now();
    loop {
        let on = super::settings().on;
        let want = on && super::settings().win_arrows;
        if want != grabbed {
            grabbed = want;
            let ok = grab_keys(&conn, root, &arrows, want);
            if want && !ok {
                grab_keys(&conn, root, &arrows, false);
            }
            let taken = want && !ok;
            if ARROWS_TAKEN.swap(taken, std::sync::atomic::Ordering::Relaxed) != taken {
                let _ = slint::invoke_from_event_loop(super::refresh_page);
            }
        }
        let want_extra = (want, on && super::settings().cycle);
        if want_extra != extra {
            for (keys, before, now) in [(&numbers, extra.0, want_extra.0), (&cycles, extra.1, want_extra.1)] {
                if before != now && !grab_keys(&conn, root, keys, now) && now {
                    eprintln!("zones: another program has Super + Ctrl + a number or Page Down");
                }
            }
            extra = want_extra;
        }
        if !on {
            // no X events asked for until the settings change
            drag = None;
            down = false;
            select(None);
            std::thread::park();
            continue;
        }
        select(Some(down));
        match conn.wait_for_event().map_err(|e| e.to_string())? {
            Event::KeyPress(key) => {
                // each key is grabbed with one set of modifiers, so its code is enough
                let Some(act) = keys.iter().find(|(code, _, _)| *code == key.detail).map(|k| k.2) else { continue };
                let Some(window) = active() else { continue };
                if act == Act::Cycle {
                    if let Err(err) = cycle(&conn, root, window) {
                        eprintln!("zones: couldn't switch to the next window in the zone: {err}");
                    }
                    continue;
                }
                let mut top = window;
                while let Some(tree) = conn.query_tree(top).ok().and_then(|c| c.reply().ok()) {
                    if tree.parent == root || tree.parent == 0 {
                        break;
                    }
                    top = tree.parent;
                }
                let Some(g) = conn.get_geometry(top).ok().and_then(|c| c.reply().ok()) else { continue };
                let frame = (g.x as i32, g.y as i32, g.width as i32, g.height as i32);
                let work = workarea();
                let _ = slint::invoke_from_event_loop(move || match act {
                    Act::Arrow(dir) => super::arrow(window, frame, dir, work),
                    Act::Zone(n) => super::to_zone(window, frame, n, work),
                    Act::Cycle => {}
                });
                continue;
            }
            Event::XinputRawButtonPress(e) if e.detail == 1 => down = true,
            // the step below then puts the window in its zone
            Event::XinputRawButtonRelease(e) if e.detail == 1 => down = false,
            // a mouse can send 1000 moves a second, 60 are enough
            Event::XinputRawMotion(_) if down && last_move.elapsed() >= Duration::from_millis(16) => last_move = Instant::now(),
            Event::XinputRawKeyPress(_) | Event::XinputRawKeyRelease(_) if down => {}
            // the waker's message, a move too soon, the other buttons
            _ => continue,
        }
        let p = conn.query_pointer(root).map_err(|e| e.to_string())?.reply().map_err(|e| e.to_string())?;
        let mask = u16::from(p.mask);
        let (x, y) = (p.root_x as i32, p.root_y as i32);
        if mask & BUTTON1 == 0 {
            if let Some(d) = drag.take().filter(|d| d.moving) {
                let window = d.window;
                let _ = slint::invoke_from_event_loop(move || {
                    let to = super::dropped();
                    // let the window manager finish its own move
                    slint::Timer::single_shot(Duration::from_millis(150), move || {
                        let done = match to {
                            Some(to) => move_window(window, to),
                            None => restore_size(window, x),
                        };
                        if let Err(err) = done {
                            eprintln!("zones: couldn't move the window: {err}");
                        }
                    });
                });
            }
            continue;
        }
        let d = match drag.as_mut() {
            Some(d) => d,
            None => {
                let Some(w) = active() else { continue };
                let Some(start) = place(w) else { continue };
                drag.insert(Drag { window: w, start, moving: false, last: None, work: None })
            }
        };
        if !d.moving {
            // the click may have made another window the active one
            match active() {
                Some(w) if w != d.window => {
                    *d = Drag { window: w, start: place(w).unwrap_or(d.start), moving: false, last: None, work: None };
                    continue;
                }
                _ => {}
            }
            if place(d.window).is_none_or(|now| now == d.start) {
                continue;
            }
            d.moving = true;
            d.work = workarea();
        }
        let held = mask & key_mask(&super::settings().key) != 0;
        if d.last != Some((x, y, held)) {
            d.last = Some((x, y, held));
            let work = d.work;
            let _ = slint::invoke_from_event_loop(move || super::dragged(x, y, held, work));
            below(d.window);
        }
    }
}

fn same_place(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    (a.0 - b.0).abs() <= 4 && (a.1 - b.1).abs() <= 4 && (a.2 - b.2).abs() <= 4 && (a.3 - b.3).abs() <= 4
}

/// A window, its frame (x, y, w, h), and whether it's on this desktop and shown.
type Stacked = (Window, (i32, i32, i32, i32), bool);

/// The lowest other window in the active one's place (`stack` is bottom to top), so pressing again cycles.
fn next_in_zone(stack: &[Stacked], active: Window, at: (i32, i32, i32, i32)) -> Option<Window> {
    stack.iter().find(|(w, f, here)| *w != active && *here && same_place(*f, at)).map(|s| s.0)
}

/// Super + Ctrl + Page Down: raises the next window in the active window's zone.
fn cycle(conn: &RustConnection, root: Window, active: Window) -> Result<(), String> {
    let frame = |w: Window| extents(conn, w).ok().and_then(|e| frame_now(conn, root, w, e));
    let Some(at) = frame(active) else { return Ok(()) };
    let (desktop, state, hidden) = (atom(conn, "_NET_WM_DESKTOP")?, atom(conn, "_NET_WM_STATE")?, atom(conn, "_NET_WM_STATE_HIDDEN")?);
    let desk = |w: Window| cardinals(conn, w, desktop, AtomEnum::CARDINAL).first().copied();
    let stack: Vec<Stacked> = cardinals(conn, root, atom(conn, "_NET_CLIENT_LIST_STACKING")?, AtomEnum::WINDOW)
        .into_iter()
        .filter_map(|w| {
            let here = desk(w) == desk(active) && !cardinals(conn, w, state, AtomEnum::ATOM).contains(&hidden);
            frame(w).map(|f| (w, f, here))
        })
        .collect();
    let Some(next) = next_in_zone(&stack, active, at) else { return Ok(()) };
    // source 2: a pager-like tool, time 0: now
    let event = ClientMessageEvent::new(32, next, atom(conn, "_NET_ACTIVE_WINDOW")?, [2u32, 0, 0, 0, 0]);
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, event).map_err(|e| e.to_string())?;
    conn.flush().map_err(|e| e.to_string())
}

/// Zoned windows: (size before, zone size). Dragged out, a window gets its size back, as KWin tiles do.
type Sizes = std::collections::BTreeMap<Window, ((i32, i32), (i32, i32))>;
static BEFORE: std::sync::Mutex<Sizes> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// (left, right, top, bottom)
fn extents(conn: &RustConnection, window: Window) -> Result<[i32; 4], String> {
    let frame = cardinals(conn, window, atom(conn, "_NET_FRAME_EXTENTS")?, AtomEnum::CARDINAL);
    Ok(<[u32; 4]>::try_from(frame).unwrap_or([0; 4]).map(|v| v as i32))
}

fn frame_now(conn: &RustConnection, root: Window, window: Window, [l, r, t, b]: [i32; 4]) -> Option<(i32, i32, i32, i32)> {
    let g = conn.get_geometry(window).ok()?.reply().ok()?;
    let at = conn.translate_coordinates(window, root, 0, 0).ok()?.reply().ok()?;
    Some((i32::from(at.dst_x) - l, i32::from(at.dst_y) - t, i32::from(g.width) + l + r, i32::from(g.height) + t + b))
}

/// Keeps the pointer as far into the `w` wide window as it was into `frame`.
pub(super) fn unzoned_x(frame: (i32, i32, i32, i32), w: i32, px: i32) -> i32 {
    if frame.2 <= 0 {
        return px;
    }
    px - (i64::from(px - frame.0) * i64::from(w) / i64::from(frame.2)) as i32
}

/// Dropped on no zone: a window Archtoys zoned gets its size back, unless it was resized since.
pub(super) fn restore_size(window: Window, px: i32) -> Result<(), String> {
    let Some((size, zone)) = BEFORE.lock().unwrap_or_else(|e| e.into_inner()).remove(&window) else { return Ok(()) };
    let (conn, n) = x11rb::connect(None).map_err(|e| format!("connect: {e}"))?;
    let root = conn.setup().roots[n].root;
    let ext = extents(&conn, window)?;
    let Some(f) = frame_now(&conn, root, window, ext) else { return Ok(()) };
    if (f.2 - zone.0).abs() > 2 || (f.3 - zone.1).abs() > 2 {
        return Ok(());
    }
    send_move(&conn, root, window, (unzoned_x(f, size.0, px), f.1, size.0, size.1), ext)
}

/// `to` includes the frame. Remembers the size from before the first zone.
/// shortcut: a maximized window stays maximized on window managers that don't
/// unmaximize it on the drag, add a _NET_WM_STATE remove if one shows up.
pub(super) fn move_window(window: Window, to: (i32, i32, i32, i32)) -> Result<(), String> {
    let (conn, n) = x11rb::connect(None).map_err(|e| format!("connect: {e}"))?;
    let root = conn.setup().roots[n].root;
    let ext = extents(&conn, window)?;
    if let Some(now) = frame_now(&conn, root, window, ext) {
        let mut before = BEFORE.lock().unwrap_or_else(|e| e.into_inner());
        let size = before.get(&window).map_or((now.2, now.3), |b| b.0);
        before.insert(window, (size, (to.2, to.3)));
    }
    send_move(&conn, root, window, to, ext)
}

fn send_move(
    conn: &RustConnection,
    root: Window,
    window: Window,
    (x, y, w, h): (i32, i32, i32, i32),
    [l, r, t, b]: [i32; 4],
) -> Result<(), String> {
    // north-west gravity, all four set, from a pager-like tool
    let flags = 1 | (0b1111 << 8) | (2 << 12);
    let data = [flags, x as u32, y as u32, (w - l - r).max(1) as u32, (h - t - b).max(1) as u32];
    let event = ClientMessageEvent::new(32, window, atom(conn, "_NET_MOVERESIZE_WINDOW")?, data);
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, event).map_err(|e| e.to_string())?;
    // the plain ICCCM request too, for window managers that skip the first
    let plain = ConfigureWindowAux::new().x(x).y(y).width(data[3]).height(data[4]);
    // a round trip, so the requests are handled before the connection closes
    let done = conn.configure_window(window, &plain).map_err(|e| e.to_string())?.check();
    done.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_xft_dpi_no_longer_makes_the_zones_scale_zero() {
        assert_eq!(xft_scale("Xft.dpi: 0"), None);
        assert_eq!(xft_scale("Xft.dpi:\tnan"), None);
        assert_eq!(xft_scale("Xft.dpi: inf"), None);
        assert_eq!(xft_scale("Xft.dpi: -96"), None);
        assert_eq!(xft_scale("Xcursor.size: 24\nXft.dpi:\t144"), Some(1.5));
        assert_eq!(xft_scale(""), None);
    }

    #[test]
    fn each_key_has_its_bit() {
        assert_eq!(key_mask("Shift"), 1);
        assert_eq!(key_mask("Ctrl"), 4);
        assert_eq!(key_mask("Alt"), 8);
        assert_eq!(key_mask("Super"), 64);
    }

    #[test]
    fn the_next_window_in_the_zone_is_the_lowest_other_one_there() {
        let zone = (0, 0, 800, 600);
        // bottom to top: elsewhere, zone on another desktop, zone (off by a pixel), the active one
        let stack = [(1, (800, 0, 800, 600), true), (2, zone, false), (3, (2, 1, 801, 600), true), (4, zone, true)];
        assert_eq!(next_in_zone(&stack, 4, zone), Some(3));
        assert_eq!(next_in_zone(&stack[..2], 4, zone), None);
    }

    #[test]
    fn a_window_dragged_out_of_its_zone_keeps_the_pointer_as_far_into_it() {
        // the pointer 60% into the zone stays 60% into the 500 wide window
        assert_eq!(unzoned_x((100, 0, 1000, 800), 500, 700), 400);
        assert_eq!(unzoned_x((0, 0, 0, 0), 500, 50), 50);
    }
}
