//! FancyZones (v1.0.0): each screen cut into zones. Hold a key while dragging
//! a window and drop it on a zone, or drag it to the top of the screen and
//! drop it on a zone of a layout there (the Snap Assistant). The drag is
//! followed on X11 by x11.rs and on GNOME by the helper extension; both call
//! `dragged` and `dropped` here, which draw the zones (ZoneOverlayWindow) and
//! say where the window goes. On KDE Plasma (Wayland) the layouts become
//! KWin's own tiles (kde.rs) and KWin's Shift-drag does the rest, and a KWin
//! script follows the drags for the Snap Assistant (v1.0.1).

mod kde;
mod kde_keys;
pub mod layout;
mod x11;

use crate::{AppWindow, FancyZones, ZoneEditorWindow, ZoneLayout, ZoneLine, ZoneOverlayWindow, ZoneRect, ZoneScreen};
use layout::{Layout, Line, Rect};
use serde::{Deserialize, Serialize};
use slint::winit_030::winit::monitor::MonitorHandle;
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// FancyZones on (off until switched on: Archtoys leaves the windows alone)
    pub on: bool,
    pub layouts: Vec<Layout>,
    /// each screen's layout (in `layouts`) by its name ("DP-1"); the others use the first
    pub screens: BTreeMap<String, usize>,
    /// held while dragging to show the zones: Shift, Ctrl, Alt or Super
    pub key: String,
    pub win_arrows: bool,
    /// the Snap Assistant: a window dragged to the top shows layouts to drop it on (v1.0.1: can be off)
    pub snap: bool,
    /// Win + Ctrl + Page Down brings up the next window in the active one's zone (v1.2.0, off by default)
    pub cycle: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            on: false,
            layouts: layout::presets(),
            screens: BTreeMap::new(),
            key: "Shift".into(),
            win_arrows: false,
            snap: true,
            cycle: false,
        }
    }
}

impl Settings {
    /// The layout a screen uses, and whether it's the default (it has none of its own).
    pub fn layout_for(&self, screen: &str) -> (usize, bool) {
        match self.screens.get(screen) {
            Some(&i) if i < self.layouts.len() => (i, false),
            _ => (0, true),
        }
    }
}

const KEYS: [&str; 4] = ["Shift", "Ctrl", "Alt", "Super"];

/// The overlay's X11 window, for x11.rs to keep it under the dragged window (0: none yet).
static OVERLAY_XID: AtomicU32 = AtomicU32::new(0);
/// The Snap Assistant's strip shows: the overlay goes over the dragged window, not under it.
static SNAPPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Read by the X11 thread too.
static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);

pub fn settings() -> Settings {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

pub fn set_settings(mut s: Settings) {
    if s.layouts.is_empty() {
        s.layouts = layout::presets();
    }
    // a hand-edited or damaged config can hold any tree and space (the editor keeps 0 to 200)
    for l in &mut s.layouts {
        l.root = layout::tidy(std::mem::replace(&mut l.root, layout::Node::Zone));
        l.space = l.space.clamp(0, 200);
    }
    if !KEYS.contains(&s.key.as_str()) {
        s.key = "Shift".into();
    }
    *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
    x11::wake();
}

fn change(f: impl FnOnce(&mut Settings)) {
    let mut s = settings();
    f(&mut s);
    set_settings(s);
}

/// A monitor, in physical pixels of the desktop.
#[derive(Clone)]
struct Screen {
    name: String,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    scale: f64,
    monitor: Option<MonitorHandle>,
}

impl Screen {
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

thread_local! {
    static UI: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
    static PERSIST: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    static EDITOR: RefCell<Option<Edit>> = const { RefCell::new(None) };
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
    /// KDE Plasma (Wayland): the bar, which grows itself into the strip, and the strip's own
    /// window, only when the grow didn't land (a headless KWin applies no resize the app makes)
    static KDE_TAB: RefCell<Option<Overlay>> = const { RefCell::new(None) };
    static KDE_STRIP: RefCell<Option<Overlay>> = const { RefCell::new(None) };
    /// KDE (v1.1.0): the zone under the pointer lit on the screen, and its size
    /// (made again at a new size, never resized)
    static KDE_TARGET: RefCell<Option<Overlay>> = const { RefCell::new(None) };
    static KDE_TARGET_SIZE: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((0, 0)) };
    static FOLLOWING: RefCell<Following> = RefCell::new(Following::default());
    /// what the GNOME helper draws now (sent again only when it changes)
    static GNOME_SHOWN: RefCell<String> = const { RefCell::new(String::new()) };
    /// KWin as found on D-Bus at the start (Wayland only)
    static KWIN: RefCell<kde::Kwin> = const { RefCell::new(kde::Kwin::Absent) };
    /// what the last tiles script did
    static TILES: RefCell<Tiles> = const { RefCell::new(Tiles::Idle) };
    /// Win + arrow keys couldn't be set up (KDE, GNOME): why
    static ARROWS_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    /// counts the scripts sent, so an old one's timeout doesn't count for a newer one
    static SENT: Cell<u32> = const { Cell::new(0) };
}

#[derive(Clone, Debug, PartialEq)]
enum Tiles {
    Idle,
    Waiting,
    Done,
    /// the script didn't load, failed, or never answered
    Failed(String),
}

/// KDE Plasma: KWin answers on D-Bus (its tiles do the zones, the key is its Shift).
fn kde() -> bool {
    KWIN.with(|k| *k.borrow() != kde::Kwin::Absent)
}

/// How long KWin gets to answer before the page says it didn't.
const TILES_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

fn main_window() -> Option<AppWindow> {
    UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade()))
}

fn persist() {
    PERSIST.with(|p| {
        if let Some(save) = p.borrow().as_ref() {
            save();
        }
    });
}

/// Slint's own scale when it's set (the windows are drawn at it).
fn forced_scale() -> Option<f64> {
    std::env::var("SLINT_SCALE_FACTOR").ok().and_then(|v| v.parse::<f64>().ok()).filter(|v| *v > 0.0)
}

/// Screens for the tests and screenshots: "DP-1 2560x1440+0+0,HDMI-1 1920x1080+2560+0".
fn test_screens() -> Option<Vec<Screen>> {
    let text = std::env::var("ARCHTOYS_TEST_SCREENS").ok()?;
    text.split(',')
        .map(|item| {
            let (name, geo) = item.trim().split_once(' ')?;
            let (size, at) = geo.split_once('+')?;
            let (w, h) = size.split_once('x')?;
            let (x, y) = at.split_once('+')?;
            Some(Screen {
                name: name.into(),
                x: x.parse().ok()?,
                y: y.parse().ok()?,
                w: w.parse().ok()?,
                h: h.parse().ok()?,
                scale: forced_scale().unwrap_or(1.0),
                monitor: None,
            })
        })
        .collect()
}

fn screens(ui: &AppWindow) -> Vec<Screen> {
    if let Some(list) = test_screens() {
        return list;
    }
    let forced = forced_scale();
    let mut list: Vec<Screen> = ui
        .window()
        .with_winit_window(|w| {
            w.available_monitors()
                .enumerate()
                .map(|(i, m)| Screen {
                    name: m.name().unwrap_or_else(|| format!("Screen {}", i + 1)),
                    x: m.position().x,
                    y: m.position().y,
                    w: m.size().width.max(1) as i32,
                    h: m.size().height.max(1) as i32,
                    scale: forced.unwrap_or(m.scale_factor()),
                    monitor: Some(m),
                })
                .collect()
        })
        .unwrap_or_default();
    if list.is_empty() && x11::session() {
        // the window was never shown (started in the tray): winit has no monitors for it yet
        list = x11::monitors()
            .into_iter()
            .map(|(name, x, y, w, h, scale)| Screen { name, x, y, w, h, scale: forced.unwrap_or(scale), monitor: None })
            .collect();
    }
    list.sort_by_key(|s| (s.x, s.y));
    // Wayland can list one output twice (KDE Plasma on a laptop showed 2 screens)
    let mut seen = Vec::new();
    list.retain(|s| {
        let key = (s.x, s.y, s.w, s.h);
        let new = !seen.iter().any(|(n, k)| n == &s.name || *k == key);
        seen.push((s.name.clone(), key));
        new
    });
    list
}

/// Any layout can go, as long as one is left.
fn deletable(s: &Settings, i: usize) -> bool {
    s.layouts.len() > 1 && i < s.layouts.len()
}

/// Takes out layout `i`: the screens that used it get the default again,
/// the ones after it keep theirs (one place further up).
fn delete_layout(s: &mut Settings, i: usize) {
    s.layouts.remove(i);
    s.screens.retain(|_, l| *l != i);
    for l in s.screens.values_mut() {
        if *l > i {
            *l -= 1;
        }
    }
}

/// The layout the open editor saves to after layout `gone` was deleted
/// from the main window (on another screen): it moved up one, or it's gone
/// and Save keeps the edit as a new layout. Saving to the old place
/// overwrote another layout.
fn slot_after_delete(slot: Option<usize>, gone: usize) -> Option<usize> {
    match slot {
        Some(i) if i == gone => None,
        Some(i) if i > gone => Some(i - 1),
        other => other,
    }
}

/// Each zone's share of the box and its gaps (previews, the editor).
fn zone_rects(l: &Layout) -> Vec<ZoneRect> {
    l.coefficients().into_iter().map(|(a, b)| ZoneRect { x: a.x, y: a.y, w: a.w, h: a.h, gx: b.x, gy: b.y, gw: b.w, gh: b.h }).collect()
}

fn zone_model(l: &Layout) -> ModelRc<ZoneRect> {
    ModelRc::new(VecModel::from(zone_rects(l)))
}

/// Zones in pixels (editor, overlay).
fn px(r: Rect) -> ZoneRect {
    ZoneRect { x: r.x, y: r.y, w: r.w, h: r.h, ..Default::default() }
}

fn layout_model(s: &Settings) -> ModelRc<ZoneLayout> {
    ModelRc::new(VecModel::from(
        s.layouts
            .iter()
            .enumerate()
            .map(|(i, l)| ZoneLayout { name: l.name.clone().into(), zones: zone_model(l), own: deletable(s, i) })
            .collect::<Vec<_>>(),
    ))
}

/// Where zones can't work, why ("" where they can).
fn note() -> String {
    if !settings().on {
        return String::new();
    }
    if x11::session() {
        return if x11::ARROWS_TAKEN.load(Ordering::Relaxed) && settings().win_arrows {
            "Your desktop already uses Win + arrow keys, so they can't move windows between zones. Free them in its keyboard settings"
                .into()
        } else {
            String::new()
        };
    }
    let kwin = KWIN.with(|k| k.borrow().clone());
    if let kde::Kwin::TooOld(version) = kwin {
        format!("Zones need Plasma 5.27 or newer. This is KWin {version}, so its tiles can't be set")
    } else if let Some(why) = ARROWS_ERROR.with(|e| e.borrow().clone()) {
        format!("FancyZones' keys couldn't be set up: {why}")
    } else if kwin == kde::Kwin::Ready {
        match TILES.with(|t| t.borrow().clone()) {
            Tiles::Failed(why) => format!("KWin didn't take the zones: {why}"),
            _ => String::new(),
        }
    } else if crate::gnome::active() {
        String::new()
    } else if crate::gnome::on_gnome() {
        "Turn on the Archtoys helper in Settings to use zones on GNOME".into()
    } else {
        "This desktop doesn't let apps move windows. Zones work on KDE Plasma, on GNOME with the Archtoys helper, and on X11".into()
    }
}

/// Fills the page from the settings and the screens.
pub fn refresh(ui: &AppWindow) {
    let s = settings();
    let list = screens(ui);
    let g = ui.global::<FancyZones>();
    let selected = (g.get_screen().max(0) as usize).min(list.len().saturating_sub(1));
    // all screens drawn at one scale: the widest one 288 wide
    let scale = 288.0 / list.iter().map(|m| m.w).max().unwrap_or(1) as f32;
    let items: Vec<ZoneScreen> = list
        .iter()
        .map(|m| {
            let (i, default) = s.layout_for(&m.name);
            ZoneScreen {
                name: m.name.clone().into(),
                size: format!("{} × {}", m.w, m.h).into(),
                layout: s.layouts[i].name.clone().into(),
                default,
                zones: zone_model(&s.layouts[i]),
                w: (m.w as f32 * scale).round(),
                h: (m.h as f32 * scale).round(),
            }
        })
        .collect();
    g.set_screens(ModelRc::new(VecModel::from(items)));
    g.set_screen(selected as i32);
    g.set_layouts(layout_model(&s));
    g.set_layout(list.get(selected).map(|m| s.layout_for(&m.name).0 as i32).unwrap_or(0));
    let kde = kde();
    g.set_key(if kde { "Shift".into() } else { s.key.clone().into() });
    g.set_key_fixed(kde);
    g.set_win_arrows(s.win_arrows);
    g.set_snap_assist(s.snap);
    g.set_cycle(s.cycle);
    // KDE Plasma on Wayland has no Snap Assistant yet (sync_desktop_with)
    // KDE Plasma (Wayland): once KWin is found to tell Shift (Plasma 6)
    g.set_snap_available(x11::session() || !kde || kde_keys::known());
    if kde && !x11::session() {
        g.set_snap_text("Snap Assistant: hold Shift while dragging a window, then drag onto the bar at the top".into());
    }
    g.set_on(s.on);
    g.set_note(note().into());
}

/// FancyZones' screens once the window is there (winit knows the monitors
/// only after it's created, a moment after `show`).
pub fn refresh_when_shown(ui: &AppWindow) {
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(200), move || {
        if let Some(ui) = weak.upgrade() {
            refresh(&ui);
        }
    });
}

/// Win + arrow keys couldn't be set up: the page says why.
fn arrows_failed(err: String) {
    eprintln!("zones: Win + arrow keys: {err}");
    ARROWS_ERROR.with(|e| *e.borrow_mut() = Some(err));
    refresh_page();
}

/// Tells the desktop what FancyZones needs now: the GNOME helper follows
/// drags and takes Super + arrows, KDE gets the Win + arrow keys script and
/// the one that follows drags.
/// `arrows_changed`: a switch was just flipped (KDE's keys are only touched then, or at the start when on).
pub(crate) fn sync_desktop_with(arrows_changed: bool) {
    let s = settings();
    ARROWS_ERROR.with(|e| e.borrow_mut().take());
    if !x11::session() && crate::gnome::active() {
        let mask = match s.key.as_str() {
            "Ctrl" => 4,
            "Alt" => 8,
            "Super" => 64 | (1 << 26),
            _ => 1,
        };
        // the screens with a layout of their own too: Archtoys' window may never have been shown (no screens known yet)
        let mut names: Vec<String> = main_window().map(|ui| screens(&ui).into_iter().map(|m| m.name).collect()).unwrap_or_default();
        names.extend(s.screens.keys().filter(|k| !names.contains(k)).cloned().collect::<Vec<_>>());
        let zones = crate::gnome::set_zones(s.on, s.on && s.win_arrows, mask, names);
        let told = zones.is_ok();
        if let Err(err) = zones {
            arrows_failed(err);
        }
        // v1.2.0: a helper from before has no such call (it's replaced at the next log in)
        match crate::gnome::set_zone_keys(s.on && s.win_arrows, s.on && s.cycle) {
            Err(err) => eprintln!("zones: Win + Ctrl keys: {err}"),
            Ok(_) if told => crate::ci_note("zones: GNOME helper has the keys"),
            Ok(_) => {}
        }
    }
    let arrows = s.on && s.win_arrows;
    let kwin = KWIN.with(|k| *k.borrow() == kde::Kwin::Ready);
    if kwin && (arrows_changed || arrows) {
        if let Err(err) = kde::arrows(arrows) {
            arrows_failed(err);
        }
    }
    let cycle = s.on && s.cycle;
    if kwin && (arrows_changed || cycle) {
        if let Err(err) = kde::cycle(cycle) {
            arrows_failed(err);
        }
    }
    // KDE Plasma on Wayland: the Snap Assistant, only while Shift is held
    // (v1.0.2): KWin's keystate tells Shift (kde_keys.rs), the drag script the
    // drags. Plasma 5 tells no Shift: nothing shows there (on X11, x11.rs
    // follows the drags)
    if kwin && !x11::session() && (arrows_changed || s.on) {
        let snap = s.on && s.snap;
        if snap {
            kde_keys::start(kde_shift_changed);
        }
        if let Err(err) = kde::follow_drags(snap) {
            eprintln!("zones: KWin won't follow window drags: {err}");
        }
    }
}

pub(crate) fn sync_desktop() {
    sync_desktop_with(false);
}

/// Fills the page again, if it's there.
fn refresh_page() {
    if let Some(ui) = main_window() {
        refresh(&ui);
    }
}

/// The screens' layouts go to KWin's tiles (KDE Plasma on Wayland). The
/// script reports back (`tiles_reported`); no answer in time counts as failed.
/// While FancyZones is off KWin's tiles are left alone, except when it's
/// just been switched off (`switched`): then they're cleared.
fn apply_with(ui: &AppWindow, switched: bool) {
    if KWIN.with(|k| *k.borrow() != kde::Kwin::Ready) || !(settings().on || switched) {
        return;
    }
    let state = match kde::apply(&settings()) {
        Ok(()) => Tiles::Waiting,
        Err(err) => Tiles::Failed(err),
    };
    let waiting = state == Tiles::Waiting;
    TILES.with(|t| *t.borrow_mut() = state);
    if !waiting {
        return refresh(ui);
    }
    let sent = SENT.with(|n| {
        n.set(n.get().wrapping_add(1));
        n.get()
    });
    slint::Timer::single_shot(TILES_WAIT, move || {
        if SENT.with(|n| n.get()) == sent && TILES.with(|t| *t.borrow() == Tiles::Waiting) {
            TILES.with(|t| *t.borrow_mut() = Tiles::Failed("it didn't answer. The script may have failed to load".into()));
            if let Some(ui) = main_window() {
                refresh(&ui);
            }
        }
    });
}

fn apply(ui: &AppWindow) {
    apply_with(ui, false);
}

/// The tiles script's answer over D-Bus: "ok" or what went wrong.
pub(crate) fn tiles_reported(result: &str) {
    let state = if result.trim() == "ok" { Tiles::Done } else { Tiles::Failed(result.trim().to_string()) };
    if state != Tiles::Done {
        eprintln!("zones: KWin tiles: {result}");
    }
    TILES.with(|t| *t.borrow_mut() = state);
    if let Some(ui) = main_window() {
        refresh(&ui);
    }
}

pub(crate) fn install(ui: &AppWindow, save: impl Fn() + 'static) {
    UI.with(|u| *u.borrow_mut() = Some(ui.as_weak()));
    if !x11::session() {
        KWIN.with(|k| *k.borrow_mut() = kde::check());
    }
    PERSIST.with(|p| *p.borrow_mut() = Some(Box::new(save)));
    let g = ui.global::<FancyZones>();
    let weak = ui.as_weak();
    g.on_screen_picked(move |i| {
        if let Some(ui) = weak.upgrade() {
            ui.global::<FancyZones>().set_screen(i);
            refresh(&ui);
        }
    });
    let weak = ui.as_weak();
    g.on_layout_picked(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let Some(m) = screens(&ui).into_iter().nth(ui.global::<FancyZones>().get_screen().max(0) as usize) else { return };
        change(|s| {
            s.screens.insert(m.name, i.max(0) as usize);
        });
        persist();
        apply(&ui);
        refresh(&ui);
    });
    let weak = ui.as_weak();
    g.on_new_layout(move || {
        if let Some(ui) = weak.upgrade() {
            let n = settings().layouts.len() + 1;
            let fresh = Layout {
                name: format!("Layout {n}"),
                root: layout::Node::Split { across: true, parts: vec![(0.5, layout::Node::Zone), (0.5, layout::Node::Zone)] },
                space: 0,
            };
            open_editor(&ui, None, fresh);
        }
    });
    let weak = ui.as_weak();
    g.on_delete_layout(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let i = i.max(0) as usize;
        if !deletable(&settings(), i) {
            return;
        }
        change(|s| delete_layout(s, i));
        EDITOR.with(|e| {
            if let Some(edit) = e.borrow_mut().as_mut() {
                edit.slot = slot_after_delete(edit.slot, i);
            }
        });
        persist();
        apply(&ui);
        refresh(&ui);
    });
    let weak = ui.as_weak();
    g.on_edit(move || {
        let Some(ui) = weak.upgrade() else { return };
        let s = settings();
        let name = screens(&ui).into_iter().nth(ui.global::<FancyZones>().get_screen().max(0) as usize).map(|m| m.name).unwrap_or_default();
        let (i, _) = s.layout_for(&name);
        open_editor(&ui, Some(i), s.layouts[i].clone());
    });
    let weak = ui.as_weak();
    g.on_change_key(move || {
        change(|s| {
            let at = KEYS.iter().position(|k| *k == s.key).unwrap_or(0);
            s.key = KEYS[(at + 1) % KEYS.len()].into();
        });
        persist();
        sync_desktop();
        if let Some(ui) = weak.upgrade() {
            refresh(&ui);
        }
    });
    let weak = ui.as_weak();
    g.on_on_changed(move |on| {
        change(|s| s.on = on);
        persist();
        TILES.with(|t| *t.borrow_mut() = Tiles::Idle);
        if let Some(ui) = weak.upgrade() {
            apply_with(&ui, true);
        }
        sync_desktop_with(true);
        if !on {
            hide_overlay();
        }
        refresh_page();
    });
    g.on_win_arrows_changed(move |on| {
        change(|s| s.win_arrows = on);
        persist();
        sync_desktop_with(true);
        refresh_page();
    });
    g.on_cycle_changed(move |on| {
        change(|s| s.cycle = on);
        persist();
        sync_desktop_with(true);
        refresh_page();
    });
    g.on_snap_assist_changed(move |on| {
        change(|s| s.snap = on);
        persist();
        if !on {
            hide_overlay();
        }
        refresh_page();
    });
    refresh(ui);
    apply(ui);
    // sync_desktop comes from main.rs once Archtoys owns its D-Bus name: the
    // GNOME helper only takes calls from the process that owns it
    if x11::session() {
        x11::start();
    }
}

// --- the editor (mockup 05) ---

struct Edit {
    window: ZoneEditorWindow,
    layout: Layout,
    /// the layout it changes (None: a new one, for `screen`)
    slot: Option<usize>,
    screen: Screen,
}

/// A line is next to a zone when it runs along one of its sides.
fn touches(line: &Line, r: Rect) -> bool {
    let e = 1e-4;
    let (lo, hi, along, along_len) = if line.vertical { (r.x, r.x + r.w, r.y, r.h) } else { (r.y, r.y + r.h, r.x, r.w) };
    ((lo - line.at).abs() < e || (hi - line.at).abs() < e) && along < line.start + line.len - e && along + along_len > line.start + e
}

/// Changes the rows in place when there are as many: a new model would make
/// the editor's lines again, and the one being dragged would let go.
fn set_rows<T: Clone + PartialEq + 'static>(current: ModelRc<T>, items: Vec<T>, set: impl FnOnce(ModelRc<T>)) {
    if let Some(rows) = current.as_any().downcast_ref::<VecModel<T>>() {
        if rows.row_count() == items.len() {
            for (i, item) in items.into_iter().enumerate() {
                if rows.row_data(i).as_ref() != Some(&item) {
                    rows.set_row_data(i, item);
                }
            }
            return;
        }
    }
    set(ModelRc::new(VecModel::from(items)));
}

/// The editor's zones' box in its window's pixels (the window less the space
/// around it), and the space between zones in them.
fn editor_area(edit: &Edit) -> (Rect, f32) {
    let k = edit.window.window().scale_factor();
    let size = edit.window.window().size();
    let g = if edit.window.get_space_on() { edit.layout.space.max(0) as f32 / edit.screen.scale as f32 } else { 0.0 };
    (Rect { x: g, y: g, w: size.width as f32 / k - 2.0 * g, h: size.height as f32 / k - 2.0 * g }, g)
}

fn fill(edit: &Edit) {
    let (w, l, m) = (&edit.window, &edit.layout, &edit.screen);
    let rects = l.rects();
    let selected = (w.get_selected().max(0) as usize).min(rects.len() - 1);
    w.set_selected(selected as i32);
    let sizes: Vec<slint::SharedString> =
        l.placed((0, 0, m.w, m.h), l.space).into_iter().map(|(_, _, zw, zh)| format!("{zw} × {zh}").into()).collect();
    let lines = l.lines();
    set_rows(w.get_bright(), lines.iter().map(|line| touches(line, rects[selected])).collect(), |m| w.set_bright(m));
    let gaps = l.lines_in(Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }, 1.0);
    let drawn = lines
        .iter()
        .zip(gaps)
        .map(|(a, b)| ZoneLine { vertical: a.vertical, at: a.at, start: a.start, len: a.len, gat: b.at, gstart: b.start, glen: b.len })
        .collect();
    set_rows(w.get_lines(), drawn, |m| w.set_lines(m));
    set_rows(w.get_sizes(), sizes, |m| w.set_sizes(m));
    set_rows(w.get_zones(), zone_rects(l), |m| w.set_zones(m));
    w.set_space(l.space.max(0) as f32 / m.scale as f32);
}

fn with_edit(f: impl FnOnce(&mut Edit)) {
    EDITOR.with(|e| {
        if let Some(edit) = e.borrow_mut().as_mut() {
            f(edit);
            fill(edit);
        }
    });
}

fn close_editor() {
    if let Some(edit) = EDITOR.with(|e| e.borrow_mut().take()) {
        let _ = edit.window.hide();
    }
}

fn open_editor(ui: &AppWindow, slot: Option<usize>, layout: Layout) {
    close_editor();
    let list = screens(ui);
    let Some(screen) = list.into_iter().nth(ui.global::<FancyZones>().get_screen().max(0) as usize) else { return };
    let window = match crate::freeze::create_on(screen.monitor.clone(), false, ZoneEditorWindow::new) {
        Ok(w) => w,
        Err(err) => return eprintln!("zones: editor window failed: {err:?}"),
    };
    window.global::<crate::Skin>().set_real_shadows(!crate::cpu_drawn());
    window.global::<crate::Skin>().set_dark_t(ui.global::<crate::Skin>().get_dark_t());
    window.global::<crate::Skin>().set_still(ui.global::<crate::Skin>().get_still());
    window.global::<crate::Skin>().set_aurora(ui.global::<crate::Skin>().get_aurora());
    let weak = window.as_weak();
    crate::follow_still(move |on| weak.upgrade().map(|w| w.global::<crate::Skin>().set_still(on)).is_some());
    window.set_name(layout.name.clone().into());
    window.set_space_on(layout.space > 0);
    if layout.space > 0 {
        window.set_space_px(layout.space.to_string().into());
    }
    window.set_screen_text(format!("{} · {} × {}", screen.name, screen.w, screen.h).into());
    window.on_split(|zone, across| with_edit(|e| e.layout.split_zone(zone.max(0) as usize, across)));
    window.on_move_line(|i, to| {
        with_edit(|e| {
            let (area, g) = editor_area(e);
            e.layout.drag_line(area, g, i.max(0) as usize, to);
        })
    });
    window.on_remove(|zone| {
        with_edit(|e| {
            if e.layout.remove_zone(zone.max(0) as usize) {
                e.window.set_selected((zone - 1).max(0));
            }
        })
    });
    window.on_merge(|a, b| {
        with_edit(|e| {
            if e.layout.merge(a.max(0) as usize, b.max(0) as usize) {
                e.window.set_selected(a.min(b));
            }
        })
    });
    window.on_changed(|| {
        with_edit(|e| {
            let name = e.window.get_name().trim().to_string();
            if !name.is_empty() {
                e.layout.name = name;
            }
            e.layout.space =
                if e.window.get_space_on() { e.window.get_space_px().trim().parse::<i32>().unwrap_or(16).clamp(0, 200) } else { 0 };
        })
    });
    window.on_cancel(close_editor);
    window.on_save(|| {
        let Some(edit) = EDITOR.with(|e| e.borrow_mut().take()) else { return };
        let _ = edit.window.hide();
        change(|s| match edit.slot {
            Some(i) if i < s.layouts.len() => s.layouts[i] = edit.layout,
            _ => {
                s.layouts.push(edit.layout);
                s.screens.insert(edit.screen.name, s.layouts.len() - 1);
            }
        });
        persist();
        if let Some(ui) = main_window() {
            apply(&ui);
            refresh(&ui);
        }
    });
    let edit = Edit { window, layout, slot, screen };
    fill(&edit);
    if let Err(err) = edit.window.show() {
        return eprintln!("zones: editor window failed: {err:?}");
    }
    // full screen once winit has made the window (as freeze.rs does)
    let (weak, monitor) = (edit.window.as_weak(), edit.screen.monitor.clone());
    let _ = slint::spawn_local(async move {
        let Some(window) = weak.upgrade() else { return };
        if let Ok(w) = window.window().winit_window().await {
            w.set_fullscreen(Some(slint::winit_030::winit::window::Fullscreen::Borderless(monitor)));
            w.focus_window();
        }
    });
    EDITOR.with(|e| *e.borrow_mut() = Some(edit));
}

// --- the zones while a window is dragged (mockups 06, 07) ---

struct Overlay {
    window: ZoneOverlayWindow,
    shown: bool,
}

/// The drag being followed: the screen the zones show on, where the window
/// goes if it's dropped now (the input's pixels), the Snap Assistant's strip.
#[derive(Default)]
struct Following {
    screen: Option<String>,
    target: Option<(i32, i32, i32, i32)>,
    snap: bool,
}

/// What to draw, in logical pixels from the screen's top left.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Shown {
    zones: Vec<[f32; 4]>,
    lit: i32,
    snap: bool,
    snap_layout: i32,
    snap_zone: i32,
    /// the work area (the screen without its panels)
    work: [f32; 4],
    key: String,
}

/// The Snap Assistant's strip (mockup 07, v1.2.0): a shelf hanging from the
/// work area's top edge (logical pixels from its top left), a card per layout
/// with padding around them, a 1px side edge each side and a 3px accent edge
/// at the bottom (ZoneOverlayWindow draws it the same way).
const STRIP_TOP: f32 = 0.0;
const STRIP_H: f32 = 125.0;
const CARD: (f32, f32) = (150.0, 90.0);
const CARD_GAP: f32 = 16.0;
/// left and right, and top
const STRIP_PAD: (f32, f32) = (24.0, 18.0);
/// a card's zones from its edge: its 2px ring and 5px inside
const CARD_INSET: f32 = 7.0;
/// The closed strip (mockup 06): a thin accent bar hanging from the top while
/// a window is dragged (logical, KDE Plasma), and how far around it a drag still reaches it.
const TAB: (f32, f32) = (160.0, 6.0);
const TAB_REACH: f32 = 24.0;
/// How long the bar takes to grow into the strip.
const GROW: std::time::Duration = std::time::Duration::from_millis(300);

/// The mockups' cubic-bezier(.2, .8, .2, 1) at `t` (0 to 1), as Slint's own easing.
fn ease(t: f32) -> f32 {
    let at = |a: f32, b: f32, s: f32| 3.0 * (1.0 - s) * (1.0 - s) * s * a + 3.0 * (1.0 - s) * s * s * b + s * s * s;
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if at(0.2, 0.2, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(0.8, 1.0, (lo + hi) / 2.0)
}

/// Whether the Snap Assistant's strip shows: switched on, and the pointer at
/// the screen's top edge, on KDE's tab, or still over the strip it opened.
fn snap_opens(on: bool, at_top: bool, on_tab: bool, over_strip: bool) -> bool {
    on && (at_top || on_tab || over_strip)
}

/// The pointer (logical, from the work area's top left) on KDE's tab, centred at the top.
fn on_tab(work_w: f32, x: f32, y: f32) -> bool {
    y <= TAB.1 + TAB_REACH && (x - work_w / 2.0).abs() <= TAB.0 / 2.0 + TAB_REACH
}

/// The strip's width for `n` layouts (logical): the cards, the gaps, the padding and the side edges.
fn strip_w(n: f32) -> f32 {
    n * CARD.0 + (n - 1.0).max(0.0) * CARD_GAP + 2.0 * STRIP_PAD.0 + 2.0
}

/// The strip's size (logical).
fn strip_size() -> (f32, f32) {
    (strip_w(layout::snap_layouts().len() as f32), STRIP_H)
}

/// The zones drawn this far apart (logical), as in the mockup.
const DRAWN_GAP: f32 = 12.0;

/// The thumb and zone of the strip under (x, y), logical pixels from the work area's top left.
fn snap_target(snaps: &[Layout], work_w: f32, x: f32, y: f32) -> Option<(usize, usize)> {
    let n = snaps.len() as f32;
    let x0 = (work_w - strip_w(n)) / 2.0 + 1.0 + STRIP_PAD.0;
    let y0 = STRIP_TOP + STRIP_PAD.1;
    let i = ((x - x0) / (CARD.0 + CARD_GAP)).floor();
    if i < 0.0 || i >= n {
        return None;
    }
    let tx = x0 + i * (CARD.0 + CARD_GAP);
    let (zw, zh) = (CARD.0 - 2.0 * CARD_INSET, CARD.1 - 2.0 * CARD_INSET);
    let (fx, fy) = ((x - tx - CARD_INSET) / zw, (y - y0 - CARD_INSET) / zh);
    let i = i as usize;
    layout::zone_at(&snaps[i].rects(), fx, fy).map(|z| (i, z))
}

/// The zones for a drag: the pointer at (x, y) on screen `m` (both in the
/// same pixels), the key `held` or not, `work` the work area if known, `tab`
/// KDE's tab at the top (dragging onto it opens the strip). None: nothing
/// shows (no key, not at the top). Keeps the drop's target.
fn follow(m: &Screen, work: Option<(i32, i32, i32, i32)>, x: i32, y: i32, held: bool, tab: bool) -> Option<Shown> {
    let s = settings();
    let (wx, wy, ww, wh) = match work {
        Some((ax, ay, aw, ah)) => {
            let (l, t) = (ax.max(m.x), ay.max(m.y));
            let (r, b) = ((ax + aw).min(m.x + m.w), (ay + ah).min(m.y + m.h));
            if r - l > 100 && b - t > 100 {
                (l, t, r - l, b - t)
            } else {
                (m.x, m.y, m.w, m.h)
            }
        }
        None => (m.x, m.y, m.w, m.h),
    };
    let k = m.scale as f32;
    let (lx, ly) = ((x - wx) as f32 / k, (y - wy) as f32 / k);
    FOLLOWING.with(|f| {
        let mut f = f.borrow_mut();
        // the Snap Assistant: at the screen's top edge, and while over the strip
        let over_strip = f.snap && f.screen.as_deref() == Some(m.name.as_str()) && ly < STRIP_TOP + STRIP_H + 48.0;
        let snap = snap_opens(s.snap, y <= m.y + 2, tab && on_tab(ww as f32 / k, lx, ly), over_strip);
        if !snap && !held {
            *f = Following::default();
            return None;
        }
        // the zones from the screen's top left, DRAWN_GAP around and between them
        let drawn = |l: &Layout| -> Vec<[f32; 4]> {
            let area = Rect {
                x: (wx - m.x) as f32 / k + DRAWN_GAP,
                y: (wy - m.y) as f32 / k + DRAWN_GAP,
                w: ww as f32 / k - 2.0 * DRAWN_GAP,
                h: wh as f32 / k - 2.0 * DRAWN_GAP,
            };
            l.spans(area, DRAWN_GAP).into_iter().map(|r| [r.x, r.y, r.w, r.h]).collect()
        };
        let work_px = (wx, wy, ww, wh);
        let (zones, lit, snap_layout, snap_zone);
        if snap {
            let snaps = layout::snap_layouts();
            let hit = snap_target(&snaps, ww as f32 / k, lx, ly);
            zones = hit.map(|(i, _)| drawn(&snaps[i])).unwrap_or_default();
            (lit, snap_layout, snap_zone) =
                (hit.map_or(-1, |h| h.1 as i32), hit.map_or(-1, |h| h.0 as i32), hit.map_or(-1, |h| h.1 as i32));
            f.target = hit.and_then(|(i, z)| snaps[i].placed(work_px, 0).get(z).copied());
        } else {
            let l = &s.layouts[s.layout_for(&m.name).0];
            let rects = l.rects();
            let hit = layout::zone_at(&rects, (x - wx) as f32 / ww as f32, (y - wy) as f32 / wh as f32);
            zones = drawn(l);
            (lit, snap_layout, snap_zone) = (hit.map_or(-1, |z| z as i32), -1, -1);
            f.target = hit.and_then(|z| l.placed(work_px, l.space).get(z).copied());
        }
        f.snap = snap;
        f.screen = Some(m.name.clone());
        SNAPPING.store(snap, Ordering::Relaxed);
        let work = [(wx - m.x) as f32 / k, (wy - m.y) as f32 / k, ww as f32 / k, wh as f32 / k];
        Some(Shown { zones, lit, snap, snap_layout, snap_zone, work, key: s.key.clone() })
    })
}

/// The drag ended: where the window goes, if on a zone.
fn drop_target() -> Option<(i32, i32, i32, i32)> {
    FOLLOWING.with(|f| std::mem::take(&mut *f.borrow_mut()).target)
}

fn hide_overlay() {
    stop_growing();
    for cell in [&OVERLAY, &KDE_TAB, &KDE_STRIP, &KDE_TARGET] {
        hide_in(cell);
    }
}

fn hide_in(cell: &'static std::thread::LocalKey<RefCell<Option<Overlay>>>) {
    cell.with(|cell| {
        if let Some(o) = cell.borrow_mut().as_mut().filter(|o| o.shown) {
            o.shown = false;
            let _ = o.window.hide();
        }
    });
}

/// The overlay window, made the first time: a layer over the screens (X11),
/// or KDE's small window (Wayland).
fn ensure_overlay(ui: &AppWindow, cell: &mut Option<Overlay>, layer: bool) {
    if let Some(overlay) = cell.as_ref() {
        // kept hidden between drags: today's theme and Reduce motion (CodeRabbit, PR #100)
        let skin = overlay.window.global::<crate::Skin>();
        skin.set_dark_t(ui.global::<crate::Skin>().get_dark_t());
        skin.set_still(ui.global::<crate::Skin>().get_still());
        return;
    }
    match crate::freeze::create_on(None, layer, ZoneOverlayWindow::new) {
        Ok(window) => {
            window.global::<crate::Skin>().set_real_shadows(!crate::cpu_drawn());
            window.global::<crate::Skin>().set_aurora(ui.global::<crate::Skin>().get_aurora());
            window.global::<crate::Skin>().set_dark_t(ui.global::<crate::Skin>().get_dark_t());
            window.global::<crate::Skin>().set_still(ui.global::<crate::Skin>().get_still());
            let thumbs: Vec<ZoneLayout> = layout::snap_layouts()
                .iter()
                .map(|l| ZoneLayout { name: l.name.clone().into(), zones: zone_model(l), own: false })
                .collect();
            window.set_layouts(ModelRc::new(VecModel::from(thumbs)));
            *cell = Some(Overlay { window, shown: false });
        }
        Err(err) => eprintln!("zones: overlay window failed: {err:?}"),
    }
}

/// KDE Plasma (Wayland): the closed bar (mockup 06), or the strip with
/// `shown`'s layout and zone under the pointer (07), in a small window the
/// drag script puts at the top of the screen. KWin moves a window at once,
/// but a resize KWin asks for waits for the app's next frame (a headless KWin
/// never got one), so the strip is a window of its own made at its full size.
/// The grow from 06 to 07 (v1.2.0): the bar's window resizes itself step by
/// step for 300 ms (the app's own resize, KWin only keeps it centred) and stays
/// as the strip once KWin says it grew (v1.3.0: the strip's own window over it
/// opened a second time, with KWin's open animation). If the grow stalls, the
/// strip's own window shows when the time is up.
fn show_compact(ui: &AppWindow, shown: Option<&Shown>) {
    let snap = shown.map(|s| (s.snap_layout, s.snap_zone));
    let strip_up = KDE_STRIP.with(|c| c.borrow().as_ref().is_some_and(|o| o.shown));
    if snap.is_none() {
        stop_growing();
        hide_in(&KDE_STRIP);
        show_small(ui, &KDE_TAB, None, TAB);
    } else if strip_up {
        show_small(ui, &KDE_STRIP, snap, strip_size());
    } else if ui.global::<crate::Skin>().get_still() {
        // Reduce motion: the strip at once, no grow (CodeRabbit, PR #100)
        hide_in(&KDE_TAB);
        show_small(ui, &KDE_STRIP, snap, strip_size());
    } else {
        show_small(ui, &KDE_TAB, snap, TAB);
        if !KDE_GROWING.with(|g| g.replace(true)) {
            let n = KDE_GROW.with(|g| {
                g.set(g.get().wrapping_add(1));
                g.get()
            });
            KDE_LANDED.with(|l| l.set(false));
            grow_step(n, std::time::Instant::now());
        }
    }
}

thread_local! {
    /// KDE: counts the grows (a stopped one's next step does nothing), one is
    /// on or done for the open strip, the bar's window isn't at its own size
    static KDE_GROW: Cell<u32> = const { Cell::new(0) };
    static KDE_GROWING: Cell<bool> = const { Cell::new(false) };
    static KDE_TAB_GROWN: Cell<bool> = const { Cell::new(false) };
    /// KWin said the bar's window grew (kde_grown)
    static KDE_LANDED: Cell<bool> = const { Cell::new(false) };
}

/// The drag script: KWin made Archtoys' bar more than half the strip's height.
pub(crate) fn kde_grown() {
    KDE_LANDED.with(|l| l.set(true));
}

/// The strip closed: no more grow steps, and a grown bar's window goes (it's
/// made again at the bar's size, never resized back).
fn stop_growing() {
    KDE_GROW.with(|g| g.set(g.get().wrapping_add(1)));
    KDE_GROWING.with(|g| g.set(false));
    if KDE_TAB_GROWN.with(|g| g.replace(false)) {
        if let Some(o) = KDE_TAB.with(|c| c.borrow_mut().take()) {
            let _ = o.window.hide();
        }
    }
}

/// A step of the bar growing into the strip (grow `n`, started at `start`).
fn grow_step(n: u32, start: std::time::Instant) {
    if KDE_GROW.with(|g| g.get()) != n {
        return;
    }
    let (to_w, to_h) = strip_size();
    let t = (start.elapsed().as_secs_f32() / GROW.as_secs_f32()).min(1.0);
    let e = ease(t);
    let size = slint::LogicalSize::new(TAB.0 + (to_w - TAB.0) * e, TAB.1 + (to_h - TAB.1) * e);
    KDE_TAB.with(|c| {
        if let Some(o) = c.borrow().as_ref().filter(|o| o.shown) {
            KDE_TAB_GROWN.with(|g| g.set(true));
            o.window.window().set_size(size);
        }
    });
    if t < 1.0 {
        slint::Timer::single_shot(std::time::Duration::from_millis(16), move || grow_step(n, start));
        return;
    }
    // KWin's word that it grew comes over D-Bus: a moment for it, else the strip's own window
    slint::Timer::single_shot(std::time::Duration::from_millis(250), move || {
        if KDE_GROW.with(|g| g.get()) != n || KDE_LANDED.with(|l| l.get()) {
            return;
        }
        let snap = KDE_TAB.with(|c| c.borrow().as_ref().map(|o| (o.window.get_snap_layout(), o.window.get_snap_zone())));
        let Some(ui) = main_window() else { return };
        show_small(&ui, &KDE_STRIP, Some(snap.unwrap_or((-1, -1))), (to_w, to_h));
        // the bar's goes after KWin's open animation
        slint::Timer::single_shot(std::time::Duration::from_millis(250), move || {
            if KDE_GROW.with(|g| g.get()) == n {
                hide_in(&KDE_TAB);
            }
        });
    });
}

/// One of KDE's small windows (`cell`): the bar, or the strip with `snap`'s
/// layout and zone lit, made at `size` (logical) when it shows.
fn show_small(ui: &AppWindow, cell: &'static std::thread::LocalKey<RefCell<Option<Overlay>>>, snap: Option<(i32, i32)>, size: (f32, f32)) {
    cell.with(|cell| {
        let mut cell = cell.borrow_mut();
        ensure_overlay(ui, &mut cell, false);
        let Some(o) = cell.as_mut() else { return };
        let w = &o.window;
        w.set_compact(true);
        set_rows(w.get_zones(), Vec::new(), |z| w.set_zones(z));
        w.set_lit(-1);
        w.set_snap(snap.is_some());
        w.set_snap_layout(snap.map_or(-1, |s| s.0));
        w.set_snap_zone(snap.map_or(-1, |s| s.1));
        if !o.shown {
            o.shown = true;
            // its size before it exists: it's made at that size (only the bar grows itself)
            w.window().set_size(slint::LogicalSize::new(size.0, size.1));
            let _ = w.show();
            // once winit has made it: the drag's pointer goes through it
            let weak = w.as_weak();
            let _ = slint::spawn_local(async move {
                let Some(window) = weak.upgrade() else { return };
                if let Ok(win) = window.window().winit_window().await {
                    let _ = win.set_cursor_hittest(false);
                }
            });
        }
    });
}

/// KDE Plasma (Wayland): the zone the window would go to (`to`, KWin's logical
/// pixels) lit on the screen, in its own window the drag script places over it
/// and makes see-through (KWin's own tile outline can't show it: KWin draws its
/// tile under the pointer there while Shift is held, v1.1.0).
fn show_target(ui: &AppWindow, to: Option<(i32, i32, i32, i32)>) {
    let Some((_, _, w, h)) = to.filter(|t| t.2 > 0 && t.3 > 0) else {
        hide_in(&KDE_TARGET);
        return;
    };
    KDE_TARGET.with(|cell| {
        let mut cell = cell.borrow_mut();
        if KDE_TARGET_SIZE.with(|s| s.replace((w, h))) != (w, h) {
            // another size: a new window (dropping the old one closes it)
            if let Some(o) = cell.take() {
                let _ = o.window.hide();
            }
        }
        ensure_overlay(ui, &mut cell, false);
        let Some(o) = cell.as_mut() else { return };
        if o.shown {
            return;
        }
        o.shown = true;
        let win = &o.window;
        // before it's shown: KWin's script knows it by its title
        win.set_target(true);
        win.set_compact(false);
        win.set_snap(false);
        win.window().set_size(slint::LogicalSize::new(w as f32, h as f32));
        let _ = win.show();
        let weak = win.as_weak();
        let _ = slint::spawn_local(async move {
            let Some(window) = weak.upgrade() else { return };
            if let Ok(win) = window.window().winit_window().await {
                let _ = win.set_cursor_hittest(false);
            }
        });
    });
}

/// X11: draws `shown` over screen `m` in the overlay window.
fn show_overlay(ui: &AppWindow, m: &Screen, shown: &Shown) {
    OVERLAY.with(|cell| {
        let mut cell = cell.borrow_mut();
        ensure_overlay(ui, &mut cell, true);
        let Some(o) = cell.as_mut() else { return };
        let w = &o.window;
        let zones: Vec<ZoneRect> = shown.zones.iter().map(|z| px(Rect { x: z[0], y: z[1], w: z[2], h: z[3] })).collect();
        set_rows(w.get_zones(), zones, |z| w.set_zones(z));
        w.set_lit(shown.lit);
        w.set_snap(shown.snap);
        w.set_snap_layout(shown.snap_layout);
        w.set_snap_zone(shown.snap_zone);
        w.set_key(shown.key.clone().into());
        w.set_work_x(shown.work[0]);
        w.set_work_y(shown.work[1]);
        w.set_work_w(shown.work[2]);
        w.set_work_h(shown.work[3]);
        let size = slint::PhysicalSize::new(m.w as u32, m.h as u32);
        let place = slint::PhysicalPosition::new(m.x, m.y);
        if !o.shown || w.window().position() != place || w.window().size() != size {
            o.shown = true;
            w.window().set_position(place);
            w.window().set_size(size);
            let _ = w.show();
            // once winit has made it: clicks go through, and x11.rs keeps it under the dragged window
            let weak = w.as_weak();
            let _ = slint::spawn_local(async move {
                use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
                let Some(window) = weak.upgrade() else { return };
                let Ok(win) = window.window().winit_window().await else { return };
                let _ = win.set_cursor_hittest(false);
                let xid = match win.window_handle().map(|h| h.as_raw()) {
                    Ok(RawWindowHandle::Xlib(h)) => h.window as u32,
                    Ok(RawWindowHandle::Xcb(h)) => h.window.get(),
                    _ => 0,
                };
                OVERLAY_XID.store(xid, Ordering::Relaxed);
            });
        }
    });
}

/// X11: a window is being dragged, the pointer at (x, y) (physical pixels of
/// the desktop), the key `held` or not; `work` is the desktop's work area.
pub(crate) fn dragged(x: i32, y: i32, held: bool, work: Option<(i32, i32, i32, i32)>) {
    let Some(ui) = main_window().filter(|_| settings().on) else { return };
    let Some(m) = screens(&ui).into_iter().find(|m| m.contains(x, y)) else { return };
    match follow(&m, work, x, y, held, false) {
        Some(shown) => show_overlay(&ui, &m, &shown),
        None => hide_overlay(),
    }
}

/// X11: the window was dropped: where it goes (physical pixels), if on a zone.
pub(crate) fn dropped() -> Option<(i32, i32, i32, i32)> {
    hide_overlay();
    drop_target()
}

/// The zones for a screen in its own pixels (Win + arrow keys).
fn zones_on(name: &str, work: (i32, i32, i32, i32)) -> Vec<(i32, i32, i32, i32)> {
    let s = settings();
    let l = &s.layouts[s.layout_for(name).0];
    l.placed(work, l.space)
}

/// X11: the zones of the screen under the middle of `frame` (physical pixels), in its work area.
fn zones_under(frame: (i32, i32, i32, i32), work: Option<(i32, i32, i32, i32)>) -> Vec<(i32, i32, i32, i32)> {
    let Some(ui) = main_window() else { return Vec::new() };
    let (cx, cy) = (frame.0 + frame.2 / 2, frame.1 + frame.3 / 2);
    let list = screens(&ui);
    let Some(m) = list.iter().find(|m| m.contains(cx, cy)).or(list.first()) else { return Vec::new() };
    let area = work
        .map(|(ax, ay, aw, ah)| (ax.max(m.x), ay.max(m.y), (ax + aw).min(m.x + m.w) - ax.max(m.x), (ay + ah).min(m.y + m.h) - ay.max(m.y)));
    let area = area.filter(|a| a.2 > 100 && a.3 > 100).unwrap_or((m.x, m.y, m.w, m.h));
    zones_on(&m.name, area)
}

/// X11: Win + an arrow key on `window` (its frame at `frame`, physical pixels).
pub(crate) fn arrow(window: u32, frame: (i32, i32, i32, i32), dir: layout::Dir, work: Option<(i32, i32, i32, i32)>) {
    let zones = zones_under(frame, work);
    if let Some(i) = layout::next_zone(&zones, frame, dir) {
        if let Err(err) = x11::move_window(window, zones[i]) {
            eprintln!("zones: couldn't move the window: {err}");
        }
    }
}

/// X11: Win + Ctrl + a number (v1.2.0): `window` to zone `n` (1, 2, 3 as the
/// zones are numbered) of its screen's layout.
pub(crate) fn to_zone(window: u32, frame: (i32, i32, i32, i32), n: usize, work: Option<(i32, i32, i32, i32)>) {
    let zones = zones_under(frame, work);
    let Some(&to) = n.checked_sub(1).and_then(|i| zones.get(i)) else {
        return crate::ci_note(&format!("zones: no zone {n}"));
    };
    if let Err(err) = x11::move_window(window, to) {
        eprintln!("zones: couldn't move the window: {err}");
    }
}

// --- GNOME (Wayland): the helper extension follows the drags and draws the zones ---

/// The helper: a window is dragged on monitor `connector` (its geometry and
/// work area in GNOME's logical pixels), the pointer at (x, y), the key held or not.
/// A screen or work area that can be real (KWin's and the GNOME helper's
/// steps): a garbage one, 2^31 px wide, made a target window that size.
pub(crate) fn on_screen(x: i32, y: i32, w: i32, h: i32) -> bool {
    const MOST: i32 = 1 << 16;
    (1..=MOST).contains(&w) && (1..=MOST).contains(&h) && (-MOST..=MOST).contains(&x) && (-MOST..=MOST).contains(&y)
}

pub(crate) fn gnome_dragged(connector: &str, monitor: (i32, i32, i32, i32), work: (i32, i32, i32, i32), x: i32, y: i32, held: bool) {
    let m = Screen { name: connector.to_string(), x: monitor.0, y: monitor.1, w: monitor.2, h: monitor.3, scale: 1.0, monitor: None };
    let shown = follow(&m, Some(work), x, y, held, false);
    let json = match shown {
        Some(shown) => {
            let thumbs: Vec<Vec<[f32; 8]>> = layout::snap_layouts()
                .iter()
                .map(|l| l.coefficients().into_iter().map(|(a, b)| [a.x, a.y, a.w, a.h, b.x, b.y, b.w, b.h]).collect())
                .collect();
            let accent =
                main_window().map(|ui| ui.global::<crate::Skin>().get_aurora_accent()).unwrap_or(slint::Color::from_rgb_u8(255, 92, 138));
            serde_json::json!({
                "monitor": [m.x, m.y, m.w, m.h],
                "shown": shown,
                "thumbs": thumbs,
                "accent": format!("#{:02x}{:02x}{:02x}", accent.red(), accent.green(), accent.blue()),
            })
            .to_string()
        }
        None => String::new(),
    };
    if GNOME_SHOWN.with(|g| g.replace(json.clone())) != json {
        crate::gnome::show_zones(&json);
    }
}

/// The helper: the drag ended. The window goes to its zone, if on one.
pub(crate) fn gnome_dropped() {
    if !GNOME_SHOWN.with(|g| g.take()).is_empty() {
        crate::gnome::show_zones("");
    }
    let moved = match drop_target() {
        Some(to) => crate::gnome::move_window(to, false),
        // dragged out of a zone: its size back (v1.2.0)
        None => crate::gnome::unzone_window(),
    };
    if let Err(err) = moved {
        eprintln!("zones: GNOME didn't move the window: {err}");
    }
}

/// The helper: Win + an arrow key on the focused window (frame and work area in logical pixels).
pub(crate) fn gnome_arrow(connector: &str, dir: layout::Dir, frame: (i32, i32, i32, i32), work: (i32, i32, i32, i32)) {
    let zones = zones_on(connector, work);
    if let Some(i) = layout::next_zone(&zones, frame, dir) {
        if let Err(err) = crate::gnome::move_window(zones[i], true) {
            eprintln!("zones: GNOME didn't move the window: {err}");
        }
    }
}

/// The helper: Win + Ctrl + a number on the focused window (v1.2.0), on
/// monitor `connector` with that work area (logical pixels).
pub(crate) fn gnome_zone(connector: &str, n: usize, work: (i32, i32, i32, i32)) {
    let zones = zones_on(connector, work);
    let Some(&to) = n.checked_sub(1).and_then(|i| zones.get(i)) else {
        return crate::ci_note(&format!("zones: no zone {n}"));
    };
    if let Err(err) = crate::gnome::move_window(to, true) {
        eprintln!("zones: GNOME didn't move the window: {err}");
    }
}

// --- KDE Plasma (Wayland): a KWin script follows the drags (kde.rs), Archtoys draws the Snap Assistant ---

pub(crate) use kde::parse_drag as kde_drag;

/// The drag script: a window is moved on screen `name` (KWin's logical
/// pixels). Only the Snap Assistant shows here: KWin's own Shift-drag shows
/// the zones.
pub(crate) fn kde_dragged(drag: kde::Drag) -> String {
    KDE_DRAG.with(|d| *d.borrow_mut() = Some(drag.clone()));
    let (name, (x, y, w, h), work, (px, py)) = drag;
    let Some(ui) = main_window().filter(|_| settings().on && settings().snap) else {
        hide_overlay();
        return String::new();
    };
    // Plasma 5's scripts don't know the screens' names (it sends its number):
    // then the screen at the pointer, or the first
    let list = screens(&ui);
    let at = |s: &&Screen| s.contains((f64::from(px) * s.scale) as i32, (f64::from(py) * s.scale) as i32);
    let found = list.iter().find(|s| s.name == name).or_else(|| list.iter().find(at)).or(list.first());
    let (name, monitor) = found.map_or((name, None), |s| (s.name.clone(), s.monitor.clone()));
    let m = Screen { name, x, y, w, h, scale: 1.0, monitor };
    // only while Shift is held (v1.0.2): a plain drag is KWin's own, as without
    // Archtoys. Once the strip is open Shift may go (v1.2.0): KWin then leaves
    // its tile mode and its own outline under the pointer goes, and the strip
    // stays while the pointer is on it (follow's over_strip)
    let open = kde_keys::shift() || FOLLOWING.with(|f| f.borrow().snap);
    let shown = if open { follow(&m, Some(work), px, py, false, true) } else { None };
    // the strip where the overlay draws it (snap_target's maths), or the tab;
    // always said, so the window is put right when Shift shows it
    let (pw, ph) = if shown.is_some() { strip_size() } else { TAB };
    let panel = (work.0 + (work.2 - pw as i32) / 2, work.1 + STRIP_TOP as i32, pw as i32, ph as i32);
    if shown.is_some() || kde_keys::shift() {
        show_compact(&ui, shown.as_ref());
    } else {
        FOLLOWING.with(|f| *f.borrow_mut() = Following::default());
        hide_overlay();
    }
    let target = FOLLOWING.with(|f| f.borrow().target);
    show_target(&ui, target.filter(|_| shown.is_some()));
    kde_reply(target, panel, shown.is_some())
}

/// What the drag script gets back: where the window would go ("" nowhere),
/// where the small window goes, and whether the strip shows ("1": then the
/// first is lit on the screen, see show_target), "x,y,w,h;x,y,w,h;1".
fn kde_reply(outline: Option<(i32, i32, i32, i32)>, panel: (i32, i32, i32, i32), strip: bool) -> String {
    let rect = |(x, y, w, h): (i32, i32, i32, i32)| format!("{x},{y},{w},{h}");
    format!("{};{};{}", outline.map(rect).unwrap_or_default(), rect(panel), u8::from(strip))
}

thread_local! {
    /// KDE: the drag's last step, for when Shift goes down or up without a move.
    static KDE_DRAG: RefCell<Option<kde::Drag>> = const { RefCell::new(None) };
}

/// Shift went down or up (kde_keys.rs): the tab shows or goes now, not at the
/// next move (the open strip stays while the pointer is on it).
fn kde_shift_changed() {
    if let Some(drag) = KDE_DRAG.with(|d| d.borrow().clone()) {
        kde_dragged(drag);
    }
}

/// The window was dropped, at `drag` (its last step, so the target is where it ended).
pub(crate) fn kde_dropped(drag: Option<kde::Drag>) -> String {
    if let Some(drag) = drag {
        kde_dragged(drag);
    }
    KDE_DRAG.with(|d| d.borrow_mut().take());
    hide_overlay();
    drop_target().map(|(x, y, w, h)| format!("{x},{y},{w},{h}")).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_a_layout_while_editing_another_no_longer_overwrites_a_third() {
        // editing layout 2, layout 0 deleted on the main window: Save goes to the same layout, now 1
        assert_eq!(slot_after_delete(Some(2), 0), Some(1));
        // the one being edited was deleted: Save keeps the edit as a new layout
        assert_eq!(slot_after_delete(Some(2), 2), None);
        assert_eq!(slot_after_delete(Some(1), 3), Some(1));
        assert_eq!(slot_after_delete(None, 0), None);
    }

    #[test]
    fn deleting_a_layout_keeps_the_other_screens_layouts() {
        let mut s = Settings::default();
        let n = s.layouts.len();
        let mut mine = s.layouts[0].clone();
        mine.name = "Mine".into();
        s.layouts.extend([mine.clone(), mine]);
        s.screens.insert("A".into(), n);
        s.screens.insert("B".into(), n + 1);
        s.screens.insert("C".into(), 1);
        assert!(deletable(&s, 0) && deletable(&s, n) && !deletable(&s, n + 2));
        delete_layout(&mut s, n);
        assert_eq!(s.layouts.len(), n + 1);
        assert_eq!(s.layout_for("A"), (0, true));
        assert_eq!(s.layout_for("B"), (n, false));
        assert_eq!(s.layout_for("C"), (1, false));
        // down to one: that one stays
        while s.layouts.len() > 1 {
            delete_layout(&mut s, 0);
        }
        assert!(!deletable(&s, 0));
    }

    #[test]
    fn a_screen_without_a_layout_uses_the_first() {
        let mut s = Settings::default();
        assert_eq!(s.layout_for("DP-1"), (0, true));
        s.screens.insert("DP-1".into(), 2);
        s.screens.insert("HDMI-1".into(), 9);
        assert_eq!(s.layout_for("DP-1"), (2, false));
        assert_eq!(s.layout_for("HDMI-1"), (0, true));
        let back: Settings = serde_json::from_str("{\"key\": \"Alt\"}").unwrap();
        assert_eq!(back.layouts.len(), 4);
        assert_eq!(back.key, "Alt");
    }

    #[test]
    fn the_snap_assistant_can_be_switched_off() {
        assert!(snap_opens(true, true, false, false));
        assert!(snap_opens(true, false, true, false) && snap_opens(true, false, false, true));
        assert!(!snap_opens(false, true, true, true));
        assert!(!snap_opens(true, false, false, false));
        // configs from before v1.0.1 have no switch: it's on
        let old: Settings = serde_json::from_str(r#"{"on": true}"#).unwrap();
        assert!(old.snap);
    }

    #[test]
    fn kde_tab_is_reached_around_the_top_middle() {
        // a 1600 wide work area: the bar 160 wide in the middle, 6 tall
        assert!(on_tab(1600.0, 800.0, 0.0) && on_tab(1600.0, 800.0 - 80.0 - 20.0, 25.0));
        assert!(!on_tab(1600.0, 800.0, 40.0) && !on_tab(1600.0, 500.0, 0.0));
        assert_eq!(kde_reply(Some((0, 30, 800, 970)), (451, 30, 698, 125), true), "0,30,800,970;451,30,698,125;1");
        assert_eq!(kde_reply(None, (720, 30, 160, 6), false), ";720,30,160,6;0");
    }

    #[test]
    fn the_strip_is_the_mockups_size_and_grows_as_they_do() {
        assert_eq!(strip_size(), (698.0, 125.0));
        assert!(ease(0.0).abs() < 1e-3 && (ease(1.0) - 1.0).abs() < 1e-3);
        // cubic-bezier(.2, .8, .2, 1): most of the way in the first half
        assert!((ease(0.5) - 0.946).abs() < 0.01 && ease(0.1) < ease(0.25));
    }

    #[test]
    fn the_strip_finds_the_layout_and_zone_under_the_pointer() {
        let snaps = layout::snap_layouts();
        // 4 layouts: strip 698 wide, centred in 1280 from 291: cards from 291 + 1 + 24
        let first = 316.0;
        // two columns, the right one
        assert_eq!(snap_target(&snaps, 1280.0, first + 120.0, 18.0 + 40.0), Some((0, 1)));
        // Main + side (third), its big zone
        assert_eq!(snap_target(&snaps, 1280.0, first + 2.0 * 166.0 + 20.0, 18.0 + 40.0), Some((2, 0)));
        // the gap between two cards, and beside the strip
        assert_eq!(snap_target(&snaps, 1280.0, first + 158.0, 18.0 + 40.0), None);
        assert_eq!(snap_target(&snaps, 1280.0, 100.0, 60.0), None);
    }

    #[test]
    fn lines_light_up_beside_the_selected_zone() {
        let main = &layout::presets()[2];
        let (rects, lines) = (main.rects(), main.lines());
        // the big zone: the line right of it, not the one between 2 and 3
        assert!(touches(&lines[0], rects[0]) && !touches(&lines[1], rects[0]));
        assert!(touches(&lines[0], rects[1]) && touches(&lines[1], rects[1]));
    }
}
