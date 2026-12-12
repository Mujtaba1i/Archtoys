//! FancyZones on X11: a thread waits for the mouse's buttons (XInput 2's raw
//! events, which come even while the window manager moves a window), and
//! while the left one is down, for its moves and the keys. When the active
//! window moves meanwhile, it's being dragged: the zones follow (`dragged`),
//! and on the drop the window is moved to its zone with _NET_MOVERESIZE_WINDOW
//! (the window manager does it, frame included). Before v1.0.2 the thread
//! asked the X server every 60 ms where the pointer was, also with no drag.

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

/// An X11 session (not XWayland under a Wayland desktop).
pub(super) fn session() -> bool {
    match std::env::var("XDG_SESSION_TYPE") {
        Ok(kind) if !kind.is_empty() => kind.eq_ignore_ascii_case("x11"),
        _ => std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_some(),
    }
}

/// The modifier bit of a key in X11's pointer state.
fn key_mask(key: &str) -> u16 {
    match key {
        "Ctrl" => 4,
        "Alt" => 8,
        "Super" => 64,
        _ => 1,
    }
}

const BUTTON1: u16 = 0x100;

/// Win + arrow keys couldn't be taken: the window manager has them.
pub(super) static ARROWS_TAKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The arrow keys' keysyms (Left, Up, Right, Down) and where they go.
const ARROWS: [(u32, super::layout::Dir); 4] = [
    (0xff51, super::layout::Dir::Left),
    (0xff52, super::layout::Dir::Up),
    (0xff53, super::layout::Dir::Right),
    (0xff54, super::layout::Dir::Down),
];

/// The keycodes of the arrow keys.
fn arrow_keys(conn: &RustConnection) -> Vec<(u8, super::layout::Dir)> {
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let Some(map) = conn.get_keyboard_mapping(min, max - min + 1).ok().and_then(|c| c.reply().ok()) else { return Vec::new() };
    let per = map.keysyms_per_keycode.max(1) as usize;
    ARROWS
        .iter()
        .filter_map(|(sym, dir)| map.keysyms.chunks(per).position(|syms| syms.contains(sym)).map(|i| (min + i as u8, *dir)))
        .collect()
}

/// Takes (or gives back) Super + the arrow keys, with Caps Lock and Num Lock on or off.
/// False: another program has them.
fn grab_arrows(conn: &RustConnection, root: Window, keys: &[(u8, super::layout::Dir)], take: bool) -> bool {
    let mut ok = true;
    for (code, _) in keys {
        for extra in [0u16, 2, 16, 18] {
            let mods = ModMask::from(64u16 | extra);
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

/// The monitors from RandR: name, place, size and the scale winit would use
/// (Xft.dpi / 96, else 1).
/// shortcut: winit also guesses a scale from a monitor's size in mm when
/// Xft.dpi isn't set, not done here, only used before the window is shown.
pub(super) fn monitors() -> Vec<(String, i32, i32, i32, i32, f64)> {
    use x11rb::protocol::randr::ConnectionExt as _;
    let Ok((conn, n)) = x11rb::connect(None) else { return Vec::new() };
    let root = conn.setup().roots[n].root;
    let scale =
        std::env::var("WINIT_X11_SCALE_FACTOR").ok().and_then(|v| v.parse::<f64>().ok()).filter(|v| *v > 0.0).unwrap_or_else(|| {
            conn.get_property(false, root, AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING, 0, 100_000)
                .ok()
                .and_then(|c| c.reply().ok())
                .and_then(|r| {
                    String::from_utf8_lossy(&r.value)
                        .lines()
                        .find_map(|l| l.strip_prefix("Xft.dpi:").and_then(|v| v.trim().parse::<f64>().ok()))
                })
                .map_or(1.0, |dpi| dpi / 96.0)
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

/// The watching thread, woken when the settings change (it sleeps while FancyZones is off).
static THREAD: std::sync::OnceLock<std::thread::Thread> = std::sync::OnceLock::new();
/// Its own window: a message to it ends its wait for X events (wake).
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
    // a round trip, not a flush: the message is handled before this connection
    // goes (v1.0.1's lesson: a busy X server dropped it otherwise)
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
    // the zones go just under the dragged window's frame (its top window under
    // the root), the Snap Assistant's strip over it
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
    let keys = arrow_keys(&conn);
    let mut grabbed = false;
    let mut drag: Option<Drag> = None;
    // XInput 2: the buttons always, the moves and keys too while the left one is down
    conn.xinput_xi_query_version(2, 2).map_err(|e| e.to_string())?.reply().map_err(|e| format!("XInput 2: {e}"))?;
    // what's asked for now: None nothing, Some(dragging); sent only when it changes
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
        // Win + arrow keys: taken while both switches are on
        let on = super::settings().on;
        let want = on && super::settings().win_arrows;
        if want != grabbed {
            grabbed = want;
            let ok = grab_arrows(&conn, root, &keys, want);
            if want && !ok {
                grab_arrows(&conn, root, &keys, false);
            }
            let taken = want && !ok;
            if ARROWS_TAKEN.swap(taken, std::sync::atomic::Ordering::Relaxed) != taken {
                let _ = slint::invoke_from_event_loop(super::refresh_page);
            }
        }
        if !on {
            // FancyZones off: no drags followed, no keys taken, no X events
            // asked for: nothing to do until the settings change (they wake it)
            drag = None;
            down = false;
            select(None);
            std::thread::park();
            continue;
        }
        select(Some(down));
        match conn.wait_for_event().map_err(|e| e.to_string())? {
            Event::KeyPress(key) => {
                let Some(dir) = keys.iter().find(|(code, _)| *code == key.detail).map(|k| k.1) else { continue };
                let Some(window) = active() else { continue };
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
                let _ = slint::invoke_from_event_loop(move || super::arrow(window, frame, dir, work));
                continue;
            }
            Event::XinputRawButtonPress(e) if e.detail == 1 => down = true,
            // the step below sees the button up and puts the window in its zone
            Event::XinputRawButtonRelease(e) if e.detail == 1 => down = false,
            // a mouse can send 1000 moves a second: 60 are enough to follow it
            Event::XinputRawMotion(_) if down && last_move.elapsed() >= Duration::from_millis(16) => last_move = Instant::now(),
            Event::XinputRawKeyPress(_) | Event::XinputRawKeyRelease(_) if down => {}
            // the waker's message (the settings changed), a move too soon, the other buttons
            _ => continue,
        }
        let p = conn.query_pointer(root).map_err(|e| e.to_string())?.reply().map_err(|e| e.to_string())?;
        let mask = u16::from(p.mask);
        let (x, y) = (p.root_x as i32, p.root_y as i32);
        if mask & BUTTON1 == 0 {
            if let Some(d) = drag.take().filter(|d| d.moving) {
                let window = d.window;
                let _ = slint::invoke_from_event_loop(move || {
                    // after the window manager is done with its own move
                    if let Some(to) = super::dropped() {
                        slint::Timer::single_shot(Duration::from_millis(150), move || {
                            if let Err(err) = move_window(window, to) {
                                eprintln!("zones: couldn't move the window: {err}");
                            }
                        });
                    }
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
            // the zones were shown on the last move (or now): the window stays on top of them
            below(d.window);
        }
    }
}

/// Asks the window manager to put `window` at (x, y, w, h), its frame included.
/// shortcut: a maximized window stays maximized on window managers that don't
/// unmaximize it on the drag, add a _NET_WM_STATE remove if one shows up.
pub(super) fn move_window(window: Window, (x, y, w, h): (i32, i32, i32, i32)) -> Result<(), String> {
    let (conn, n) = x11rb::connect(None).map_err(|e| format!("connect: {e}"))?;
    let root = conn.setup().roots[n].root;
    let frame = cardinals(&conn, window, atom(&conn, "_NET_FRAME_EXTENTS")?, AtomEnum::CARDINAL);
    let [l, r, t, b] = <[u32; 4]>::try_from(frame).unwrap_or([0; 4]).map(|v| v as i32);
    // north-west gravity (x, y are the frame's corner), all four set, from a pager-like tool
    let flags = 1 | (0b1111 << 8) | (2 << 12);
    let data = [flags, x as u32, y as u32, (w - l - r).max(1) as u32, (h - t - b).max(1) as u32];
    let event = ClientMessageEvent::new(32, window, atom(&conn, "_NET_MOVERESIZE_WINDOW")?, data);
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, event).map_err(|e| e.to_string())?;
    // and the plain request (ICCCM: x, y are the frame's corner), for window managers that skip the first
    let plain = ConfigureWindowAux::new().x(x).y(y).width(data[3]).height(data[4]);
    // checked: a round trip, so the requests are handled before the connection closes
    let done = conn.configure_window(window, &plain).map_err(|e| e.to_string())?.check();
    done.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_key_has_its_bit() {
        assert_eq!(key_mask("Shift"), 1);
        assert_eq!(key_mask("Ctrl"), 4);
        assert_eq!(key_mask("Alt"), 8);
        assert_eq!(key_mask("Super"), 64);
    }
}
