//! KDE Plasma 6 (Wayland): is Shift held? KWin tells any app through its
//! keystate protocol (version 5, Plasma 6: the modifiers too). The Snap
//! Assistant on KDE shows only while it is (v1.0.2): a KWin script can't see
//! the keys. A thread waits on the Wayland connection: nothing runs until a
//! key's state changes.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols_plasma::keystate::client::org_kde_kwin_keystate::{self, Key, OrgKdeKwinKeystate, State};

/// Shift is held now.
static SHIFT: AtomicBool = AtomicBool::new(false);
/// KWin tells us (keystate version 5 and later): the Snap Assistant can work.
static KNOWN: AtomicBool = AtomicBool::new(false);

pub(super) fn shift() -> bool {
    SHIFT.load(Relaxed)
}

pub(super) fn known() -> bool {
    KNOWN.load(Relaxed)
}

/// Starts listening, once. `changed` runs on Slint's event loop when Shift goes down or up.
pub(super) fn start(changed: fn()) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Relaxed) {
        return;
    }
    let started = std::thread::Builder::new().name("kde-keys".into()).spawn(move || {
        if let Err(err) = listen(changed) {
            eprintln!("zones: no Shift from KWin, so no Snap Assistant on KDE ({err})");
        }
    });
    if let Err(err) = started {
        eprintln!("zones: couldn't listen for Shift: {err}");
    }
}

struct Keys {
    changed: fn(),
}

fn listen(changed: fn()) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let (globals, mut queue) = registry_queue_init::<Keys>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    // version 5 or nothing: before it, KWin tells only the lock keys
    let keystate: OrgKdeKwinKeystate = globals.bind(&qh, 5..=5, ()).map_err(|e| format!("KWin's keystate 5: {e}"))?;
    keystate.fetchStates();
    KNOWN.store(true, Relaxed);
    // the FancyZones page shows the Snap Assistant's switch now
    let _ = slint::invoke_from_event_loop(super::refresh_page);
    let mut keys = Keys { changed };
    loop {
        queue.blocking_dispatch(&mut keys).map_err(|e| e.to_string())?;
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Keys {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as wayland_client::Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<OrgKdeKwinKeystate, ()> for Keys {
    fn event(keys: &mut Self, _: &OrgKdeKwinKeystate, event: org_kde_kwin_keystate::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // plain numbers in the protocol (no enum on the arguments)
        let org_kde_kwin_keystate::Event::StateChanged { key, state } = event else { return };
        if key != Key::Shift as u32 {
            return;
        }
        let down = state == State::Pressed as u32;
        if SHIFT.swap(down, Relaxed) != down {
            let changed = keys.changed;
            let _ = slint::invoke_from_event_loop(changed);
        }
    }
}
