//! KDE Plasma (Wayland): the layouts become KWin's own custom tiles, so
//! KWin's Shift-drag shows them and puts windows in them. KWin's own tiles
//! stay until a layout is picked or edited on the page, then every screen
//! gets its layout (the default one included).
//! KWin is found on D-Bus (not from the environment), and the script calls
//! `ZonesTiles` on Archtoys when it's done, so the page can say if it failed.

use super::layout::Node;
use super::Settings;
use zbus::blocking::{Connection, Proxy};

const PLUGIN: &str = "archtoys-zones";

/// Custom tiles scripts can build (tilingForScreen, split, resizeByPixels) came in Plasma 5.27.
const OLDEST: (u32, u32) = (5, 27);

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kwin {
    /// no KWin scripting service on the session bus
    Absent,
    /// KWin is there but older than 5.27 (its version)
    TooOld(String),
    Ready,
}

/// "5.27.10" from KWin's support information ("KWin version: 5.27.10").
fn version_in(info: &str) -> Option<(String, (u32, u32))> {
    let line = info.lines().find(|l| l.trim_start().to_ascii_lowercase().starts_with("kwin version:"))?;
    let text = line.split_once(':')?.1.trim().to_string();
    let mut parts = text.split('.').map(|p| p.trim().parse::<u32>().ok());
    let (major, minor) = (parts.next()??, parts.next().flatten().unwrap_or(0));
    Some((text, (major, minor)))
}

/// Asks the session bus for KWin's scripting service and KWin's version.
pub(super) fn check() -> Kwin {
    let Ok(conn) = Connection::session() else { return Kwin::Absent };
    let scripting = Proxy::new(&conn, "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting");
    if scripting.and_then(|p| p.call::<_, _, bool>("isScriptLoaded", &(PLUGIN,))).is_err() {
        return Kwin::Absent;
    }
    let info: Option<String> =
        Proxy::new(&conn, "org.kde.KWin", "/KWin", "org.kde.KWin").and_then(|p| p.call("supportInformation", &())).ok();
    match info.as_deref().and_then(version_in) {
        Some((text, v)) if v < OLDEST => Kwin::TooOld(text),
        // an unknown version gets a try: the script reports if it fails
        _ => Kwin::Ready,
    }
}

/// A layout as JavaScript: `[across, [[share, child], ...]]`, a zone is `null`.
fn node_js(node: &Node) -> String {
    match node {
        Node::Zone => "null".into(),
        Node::Split { across, parts } => {
            let parts: Vec<String> = parts.iter().map(|(share, child)| format!("[{share}, {}]", node_js(child))).collect();
            format!("[{across}, [{}]]", parts.join(", "))
        }
    }
}

/// The script: for each screen, its tiles cleared and built again from its
/// tree (`others`: the screens not named, the default layout). Splitting a tile without children makes two; splitting the last
/// child again the same way adds a sibling. Then each line is dragged to its
/// place (`resizeByPixels` on the right or bottom edge, Qt: 4 and 8).
fn script(screens: &[(String, String, i32)], (others, others_space): (&str, i32)) -> String {
    let list: Vec<String> = screens.iter().map(|(name, tree, space)| format!("[{:?}, {tree}, {space}]", name)).collect();
    format!(
        r#"const wanted = [{}];
const others = [{others}, {others_space}];
function tilesOf(screen) {{
    let t = null;
    try {{ t = workspace.tilingForScreen(screen); }} catch (e) {{}}
    if (!t) try {{ t = workspace.tilingForScreen(screen.name); }} catch (e) {{}}
    return t;
}}
function build(tile, node) {{
    if (!node) return;
    const across = node[0], parts = node[1];
    tile.split(across ? 1 : 2);
    while (tile.tiles.length < parts.length) tile.tiles[tile.tiles.length - 1].split(across ? 1 : 2);
    const g = tile.absoluteGeometry;
    let at = across ? g.x : g.y;
    const size = across ? g.width : g.height;
    for (let i = 0; i < parts.length - 1; i++) {{
        at += parts[i][0] * size;
        const k = tile.tiles[i].absoluteGeometry;
        const edge = across ? k.x + k.width : k.y + k.height;
        tile.tiles[i].resizeByPixels(at - edge, across ? 4 : 8);
    }}
    for (let i = 0; i < parts.length; i++) build(tile.tiles[i], parts[i][1]);
}}
let report = "ok";
try {{
    const screens = workspace.screens || [];
    const missed = [];
    for (const screen of screens) {{
        const named = wanted.find(w => w[0] === screen.name);
        const [tree, space] = named ? [named[1], named[2]] : others;
        const tiling = tilesOf(screen);
        if (!tiling) {{ missed.push(screen.name); continue; }}
        const root = tiling.rootTile;
        while (root.tiles.length > 0) root.tiles[root.tiles.length - 1].remove();
        root.padding = space;
        build(root, tree);
    }}
    if (missed.length > 0) report = "no tiles for " + missed.join(", ");
}} catch (e) {{
    report = String(e);
}}
callDBus("io.github.Mujtaba1i.Archtoys", "/io/github/Mujtaba1i/Archtoys", "io.github.Mujtaba1i.Archtoys", "ZonesTiles", report);
"#,
        list.join(", ")
    )
}

/// Sends the layouts to KWin, every screen's (FancyZones off: no tiles). The
/// script's report comes later (`tiles_reported`).
pub(super) fn apply(s: &Settings) -> Result<(), String> {
    if !s.on {
        return crate::kwin::run(PLUGIN, "tiles", &script(&[], (&node_js(&Node::Zone), 0)));
    }
    let wanted: Vec<(String, String, i32)> = s
        .screens
        .keys()
        .map(|name| {
            let l = &s.layouts[s.layout_for(name).0];
            (name.clone(), node_js(&l.root), l.space.max(0))
        })
        .collect();
    let first = &s.layouts[0];
    crate::kwin::run(PLUGIN, "tiles", &script(&wanted, (&node_js(&first.root), first.space.max(0))))
}

/// The script that gives Win + arrow keys to FancyZones (kept loaded while the switch is on).
const ARROWS_PLUGIN: &str = "archtoys-zone-keys";

/// KWin's own Meta + arrow shortcuts (Quick Tile), freed while FancyZones has the keys.
const KWIN_KEYS: [(&str, &str); 4] = [
    ("Window Quick Tile Left", "Quick Tile Window to the Left"),
    ("Window Quick Tile Right", "Quick Tile Window to the Right"),
    ("Window Quick Tile Top", "Quick Tile Window to the Top"),
    ("Window Quick Tile Bottom", "Quick Tile Window to the Bottom"),
];

/// FancyZones' own shortcuts (the script registers them), with Qt's key codes for Meta + the arrow.
const OUR_KEYS: [(&str, &str, &str, i32); 4] = [
    ("Archtoys zone left", "Archtoys: move the window to the zone on the left", "left", 0x1100_0012),
    ("Archtoys zone right", "Archtoys: move the window to the zone on the right", "right", 0x1100_0014),
    ("Archtoys zone up", "Archtoys: move the window to the zone above", "up", 0x1100_0013),
    ("Archtoys zone down", "Archtoys: move the window to the zone below", "down", 0x1100_0015),
];

/// FancyZones' shortcuts with Qt's key codes: Meta + the arrows, and (v1.2.0)
/// Meta + Ctrl + 1 to 9, each the zone with that number.
fn our_keys() -> Vec<(String, String, i32)> {
    let mut keys: Vec<(String, String, i32)> =
        OUR_KEYS.iter().map(|(name, text, _, key)| (name.to_string(), text.to_string(), *key)).collect();
    keys.extend((1..=9).map(|n| (format!("Archtoys zone {n}"), format!("Archtoys: move the window to zone {n}"), 0x1400_0030 + n)));
    keys
}

/// A shortcut's keys as kglobalaccel sends them over D-Bus (each key sequence is 4 key codes).
type Keys = Vec<(Vec<i32>,)>;

fn accel(conn: &Connection) -> Result<Proxy<'_>, String> {
    Proxy::new(conn, "org.kde.kglobalaccel", "/kglobalaccel", "org.kde.KGlobalAccel").map_err(|err| format!("kglobalaccel: {err}"))
}

fn set_keys(accel: &Proxy, id: [&str; 4], keys: Keys) -> Result<(), String> {
    let id: Vec<String> = id.iter().map(|s| s.to_string()).collect();
    accel.call::<_, _, ()>("setForeignShortcutKeys", &(id, keys)).map_err(|err| format!("kglobalaccel: {err}"))
}

/// The Win + arrow keys script: each key moves the active window to the
/// nearest of KWin's tiles that way (into the one under its middle first).
/// Win + Ctrl + a number puts it in that tile (v1.2.0: the zones in order).
fn arrows_script() -> String {
    let keys: Vec<String> = OUR_KEYS.iter().map(|(name, text, dir, _)| format!("[{name:?}, {text:?}, {dir:?}]")).collect();
    let numbers: Vec<String> = our_keys()[OUR_KEYS.len()..].iter().map(|(name, text, _)| format!("[{name:?}, {text:?}]")).collect();
    format!(
        r#"const keys = [{}];
const numbers = [{}];
function tilesOf(w) {{
    const output = w.output || (workspace.screens ? workspace.screens[w.screen] : null);
    let t = null;
    try {{ t = workspace.tilingForScreen(output); }} catch (e) {{}}
    if (!t && output) try {{ t = workspace.tilingForScreen(output.name); }} catch (e) {{}}
    return t;
}}
function leaves(tile, out) {{
    if (tile.tiles.length === 0) out.push(tile); else for (const t of tile.tiles) leaves(t, out);
    return out;
}}
function next(zones, f, dir) {{
    const mid = r => [r.x + r.width / 2, r.y + r.height / 2];
    const near = (a, b, d) => Math.abs(a - b) <= d;
    const now = zones.findIndex(z => near(z.x, f.x, 24) && near(z.y, f.y, 24) && near(z.width, f.width, 48) && near(z.height, f.height, 48));
    const [fx, fy] = mid(f);
    if (now < 0) return zones.findIndex(z => fx >= z.x && fx < z.x + z.width && fy >= z.y && fy < z.y + z.height);
    const r = zones[now], [cx, cy] = mid(r);
    let best = -1, bestKey = null;
    zones.forEach((z, i) => {{
        if (i === now) return;
        const [zx, zy] = mid(z);
        const side = dir === "left" || dir === "right";
        const ahead = {{left: cx - zx, right: zx - cx, up: cy - zy, down: zy - cy}}[dir];
        const across = side ? Math.abs(zy - cy) : Math.abs(zx - cx);
        const shares = side ? z.y < r.y + r.height && z.y + z.height > r.y : z.x < r.x + r.width && z.x + z.width > r.x;
        if (ahead <= 1) return;
        const key = [shares ? 0 : 1, ahead + across / 4];
        if (!bestKey || key[0] < bestKey[0] || (key[0] === bestKey[0] && key[1] < bestKey[1])) {{ best = i; bestKey = key; }}
    }});
    return best;
}}
function move(dir) {{
    const w = workspace.activeWindow || workspace.activeClient;
    if (!w || !w.moveable || w.fullScreen) return;
    const tiling = tilesOf(w);
    if (!tiling) return;
    const tiles = leaves(tiling.rootTile, []);
    const zones = tiles.map(t => t.windowGeometry || t.absoluteGeometry);
    const i = next(zones, w.frameGeometry, dir);
    if (i < 0) return;
    if (w.setMaximize) w.setMaximize(false, false);
    if ("tile" in w) {{
        try {{ w.tile = tiles[i]; return; }} catch (e) {{}}
    }}
    const g = zones[i];
    w.frameGeometry = {{x: g.x, y: g.y, width: g.width, height: g.height}};
}}
function moveTo(n) {{
    const w = workspace.activeWindow || workspace.activeClient;
    if (!w || !w.moveable || w.fullScreen) return;
    const tiling = tilesOf(w);
    if (!tiling) return;
    const tiles = leaves(tiling.rootTile, []);
    if (n > tiles.length) return;
    if (w.setMaximize) w.setMaximize(false, false);
    if ("tile" in w) {{
        try {{ w.tile = tiles[n - 1]; return; }} catch (e) {{}}
    }}
    const g = tiles[n - 1].windowGeometry || tiles[n - 1].absoluteGeometry;
    w.frameGeometry = {{x: g.x, y: g.y, width: g.width, height: g.height}};
}}
for (const [name, text, dir] of keys) registerShortcut(name, text, "Meta+" + {{left: "Left", right: "Right", up: "Up", down: "Down"}}[dir], () => move(dir));
numbers.forEach(([name, text], i) => registerShortcut(name, text, "Meta+Ctrl+" + (i + 1), () => moveTo(i + 1)));
"#,
        keys.join(", "),
        numbers.join(", ")
    )
}

/// The script for Win + Ctrl + Page Down (v1.2.0, its own switch on the page):
/// the next window in the active window's zone comes up (the windows whose
/// frame is in its place, on this desktop). The lowest one comes up, so
/// pressing again goes through them all.
const CYCLE_PLUGIN: &str = "archtoys-zone-cycle";
const CYCLE_KEY: (&str, &str, i32) = ("Archtoys zone next window", "Archtoys: the next window in the zone", 0x1500_0017);

fn cycle_script() -> String {
    format!(
        r#"function same(a, b) {{
    return Math.abs(a.x - b.x) <= 4 && Math.abs(a.y - b.y) <= 4 && Math.abs(a.width - b.width) <= 4 && Math.abs(a.height - b.height) <= 4;
}}
function here(w) {{
    if (w.onAllDesktops) return true;
    const now = workspace.currentDesktop;
    return w.desktops ? w.desktops.some(d => d.id === now.id) : w.desktop === now;
}}
function next() {{
    const w = workspace.activeWindow || workspace.activeClient;
    if (!w) return;
    const f = w.frameGeometry;
    const found = workspace.stackingOrder.find(o => o !== w && o.normalWindow && !o.minimized && here(o) && same(o.frameGeometry, f));
    if (!found) return;
    if ("activeWindow" in workspace) workspace.activeWindow = found; else workspace.activeClient = found;
}}
registerShortcut({:?}, {:?}, "Meta+Ctrl+PgDown", next);
"#,
        CYCLE_KEY.0, CYCLE_KEY.1
    )
}

/// Win + Ctrl + Page Down for FancyZones (`on`), or off.
pub(super) fn cycle(on: bool) -> Result<(), String> {
    shortcuts(CYCLE_PLUGIN, "zone-cycle", &cycle_script(), vec![(CYCLE_KEY.0.into(), CYCLE_KEY.1.into(), CYCLE_KEY.2)], on)
}

/// Loads `script` as `plugin` and gives its shortcuts (`ours`, each with its
/// key) their keys once KWin runs it, or takes their keys away and unloads it.
fn shortcuts(plugin: &str, name: &str, script: &str, ours: Vec<(String, String, i32)>, on: bool) -> Result<(), String> {
    let conn = Connection::session().map_err(|err| format!("session bus: {err}"))?;
    let proxy = accel(&conn)?;
    if on {
        crate::kwin::run(plugin, name, script)?;
        // KWin runs the script a moment later. A shortcut once switched off keeps
        // its empty keys when registered again: set them once it's there
        slint::Timer::single_shot(std::time::Duration::from_millis(800), move || {
            let set = || -> Result<(), String> {
                let conn = Connection::session().map_err(|err| format!("session bus: {err}"))?;
                let accel = accel(&conn)?;
                for (name, text, key) in &ours {
                    set_keys(&accel, ["kwin", name.as_str(), "KWin", text.as_str()], vec![(vec![*key, 0, 0, 0],)])?;
                }
                Ok(())
            };
            if let Err(err) = set() {
                super::arrows_failed(err);
            }
        });
        return Ok(());
    }
    for (name, text, _) in &ours {
        set_keys(&proxy, ["kwin", name.as_str(), "KWin", text.as_str()], Vec::new())?;
    }
    crate::kwin::unload(plugin);
    Ok(())
}

/// Win + arrow keys for FancyZones (`on`), or back to KWin's own Quick Tile shortcuts.
pub(super) fn arrows(on: bool) -> Result<(), String> {
    let conn = Connection::session().map_err(|err| format!("session bus: {err}"))?;
    let proxy = accel(&conn)?;
    if on {
        for (action, text) in KWIN_KEYS {
            set_keys(&proxy, ["kwin", action, "KWin", text], Vec::new())?;
        }
        return shortcuts(ARROWS_PLUGIN, "zone-keys", &arrows_script(), our_keys(), true);
    }
    shortcuts(ARROWS_PLUGIN, "zone-keys", &arrows_script(), our_keys(), false)?;
    for (action, text) in KWIN_KEYS {
        let id: Vec<String> = ["kwin", action, "KWin", text].iter().map(|s| s.to_string()).collect();
        let defaults: Keys = proxy.call("defaultShortcutKeys", &(id,)).map_err(|err| format!("kglobalaccel: {err}"))?;
        set_keys(&proxy, ["kwin", action, "KWin", text], defaults)?;
    }
    Ok(())
}

/// The script that follows window drags for the Snap Assistant (v1.0.1:
/// before, KDE Plasma only had KWin's Shift-drag tiles, so dragging a window
/// to the top of the screen showed nothing). Kept loaded while FancyZones is on.
const DRAG_PLUGIN: &str = "archtoys-zone-drag";

/// Each step of a window move: the screen (its name, geometry and work area)
/// and the pointer go to Archtoys (`KdeZoneDrag`, "DP-1;x,y,w,h;x,y,w,h;x,y"),
/// which draws the strip (and says whether it shows). The drop asks Archtoys where the window goes
/// (`KdeZoneDrop`: "x,y,w,h", or "" for nowhere). Text both ways: KWin sends
/// JavaScript numbers as doubles. Plasma 6 and 5 name the signals and lists
/// differently. The overlay Archtoys draws stays on top and out of the taskbar.
const DRAG_JS: &str = r#"const svc = ["io.github.Mujtaba1i.Archtoys", "/io/github/Mujtaba1i/Archtoys", "io.github.Mujtaba1i.Archtoys"];
const rect = g => [g.x, g.y, g.width, g.height].map(Math.round).join(",");
const nums = t => { const n = String(t || "").split(",").map(Number); return n.length === 4 && n[2] > 0 ? n : null; };
let dragged = null;
// Archtoys' small window (the bar, or the strip), and where its last answer put it.
// v1.3.0: all of them, newest last: a quick drag can close one after the next opened,
// and the one showing must stay placed
let zones = null;
let smalls = [];
let panel = null;
let panelText = "";
// at most ~30 steps a second (v1.0.2: one D-Bus round trip per move made dragging heavy)
let sent = 0;
// moved only, never resized: KWin moves a window at once, a resize waits for
// the app's next frame (Archtoys makes the bar and the strip at their sizes).
// Centred on the place: the bar grows itself into the strip (v1.2.0)
function placeZones() {
    if (!zones || !panel) return;
    const g = zones.frameGeometry;
    zones.frameGeometry = {x: Math.round(panel[0] + (panel[2] - g.width) / 2), y: panel[1], width: g.width, height: g.height};
}
// v1.1.0: the zone the window would go to, lit: Archtoys' window of that size,
// put there and made see-through (KWin's own outline shows its tile there)
let target = null;
let lit = null;
function placeTarget() {
    if (target && lit) target.frameGeometry = {x: lit[0], y: lit[1], width: target.frameGeometry.width, height: target.frameGeometry.height};
}
// "screen;its area;its work area;pointer", as Archtoys reads it (kde.rs parse_drag)
function where(w) {
    const output = w.output || (workspace.screens ? workspace.screens[w.screen] : null);
    const name = output && output.name ? output.name : String(w.screen);
    const p = workspace.cursorPos;
    return [name, rect(workspace.clientArea(KWin.ScreenArea, w)), rect(workspace.clientArea(KWin.MaximizeArea, w)),
        Math.round(p.x) + "," + Math.round(p.y)].join(";");
}
function step(w) {
    if (dragged !== w) return;
    const now = Date.now();
    if (now - sent < 33) return;
    sent = now;
    callDBus(svc[0], svc[1], svc[2], "KdeZoneDrag", where(w), function (text) {
        if (dragged !== w) return;
        const answer = String(text || "").split(";");
        lit = answer[2] === "1" ? nums(answer[0]) : null;
        placeTarget();
        // moved only when its place changes
        if (answer[1] === panelText) return;
        panelText = answer[1];
        panel = nums(answer[1]);
        placeZones();
    });
}
// v1.2.0: the windows put in a zone here, their size before the first one and
// the zone's (KWin gives a window its size back when it leaves one of its own
// tiles, not a size a script set)
const before = new Map();
// dragged out of its zone (dropped on none): its size back, the pointer as far
// into it as before. Not when KWin tiled or maximized it, or it was resized since
function restore(w) {
    const was = before.get(String(w.internalId));
    before.delete(String(w.internalId));
    const f = w.frameGeometry;
    if (!was || w.tile || Math.abs(f.width - was[2]) > 2 || Math.abs(f.height - was[3]) > 2) return;
    const px = workspace.cursorPos.x;
    const x = Math.round(px - (px - f.x) * was[0] / Math.max(1, f.width));
    w.frameGeometry = {x: x, y: f.y, width: was[0], height: was[1]};
}
function dropped(w) {
    if (dragged !== w) return;
    dragged = null;
    panel = null;
    panelText = "";
    lit = null;
    // where it ended: the last step may have been one of those left out
    callDBus(svc[0], svc[1], svc[2], "KdeZoneDrop", where(w), function (text) {
        const to = String(text || "").split(",").map(Number);
        if (to.length !== 4 || !(to[2] > 0)) { restore(w); return; }
        print("Archtoys FancyZones: dropped in zone " + to.join(","));
        const f = w.frameGeometry, was = before.get(String(w.internalId));
        before.set(String(w.internalId), [was ? was[0] : f.width, was ? was[1] : f.height, to[2], to[3]]);
        if (w.setMaximize) w.setMaximize(false, false);
        try { if (w.tile) w.tile = null; } catch (e) {}
        w.frameGeometry = {x: to[0], y: to[1], width: to[2], height: to[3]};
    });
}
function watch(w) {
    if (w.caption === "Archtoys Zone Target" && w.resourceClass === "archtoys") {
        w.keepAbove = true;
        w.skipTaskbar = true;
        w.skipSwitcher = true;
        w.skipPager = true;
        w.opacity = 0.35;
        target = w;
        placeTarget();
        // the strip stays over it
        if (zones && workspace.raiseWindow) workspace.raiseWindow(zones);
        return;
    }
    if (w.caption === "Archtoys Zones" && w.resourceClass === "archtoys") {
        w.keepAbove = true;
        w.skipTaskbar = true;
        w.skipSwitcher = true;
        w.skipPager = true;
        smalls.push(w);
        zones = w;
        placeZones();
        w.frameGeometryChanged.connect(() => {
            if (w !== zones) return;
            placeZones();
            // v1.3.0: the bar grew (past half the strip): Archtoys keeps it as the strip
            if (w.frameGeometry.height > 60) callDBus(svc[0], svc[1], svc[2], "KdeZonesGrown");
        });
        return;
    }
    if (!w.normalWindow) return;
    const started = w.interactiveMoveResizeStarted || w.clientStartUserMovedResized;
    const stepped = w.interactiveMoveResizeStepped || w.clientStepUserMovedResized;
    const finished = w.interactiveMoveResizeFinished || w.clientFinishUserMovedResized;
    if (!started || !stepped || !finished) return;
    started.connect(() => { if (w.move) dragged = w; });
    stepped.connect(() => step(w));
    finished.connect(() => dropped(w));
}
(workspace.windowList ? workspace.windowList() : workspace.clientList()).forEach(watch);
(workspace.windowAdded || workspace.clientAdded).connect(watch);
(workspace.windowRemoved || workspace.clientRemoved).connect(w => {
    smalls = smalls.filter(o => o !== w);
    if (w === zones) {
        zones = smalls.length ? smalls[smalls.length - 1] : null;
        placeZones();
    }
    if (w === target) target = null;
    before.delete(String(w.internalId));
});
// the pointer, also when the window doesn't move: with Shift held KWin 6 drags
// into its own tiles, and then sends no more steps (v1.0.2)
if (workspace.cursorPosChanged) workspace.cursorPosChanged.connect(() => { if (dragged) step(dragged); });
"#;

/// A step of the drag script: the screen's name, its geometry and work area,
/// and the pointer (KWin's logical pixels).
pub(crate) type Drag = (String, (i32, i32, i32, i32), (i32, i32, i32, i32), (i32, i32));

pub(crate) fn parse_drag(text: &str) -> Option<Drag> {
    let mut parts = text.split(';');
    let name = parts.next()?.to_string();
    let mut nums =
        || -> Option<Vec<i32>> { parts.next()?.split(',').map(|n| n.trim().parse::<f64>().ok().map(|v| v.round() as i32)).collect() };
    let (screen, work, at) = (nums()?, nums()?, nums()?);
    match (screen.as_slice(), work.as_slice(), at.as_slice()) {
        (&[x, y, w, h], &[ax, ay, aw, ah], &[px, py]) if super::on_screen(x, y, w, h) && super::on_screen(ax, ay, aw, ah) => {
            Some((name, (x, y, w, h), (ax, ay, aw, ah), (px, py)))
        }
        _ => None,
    }
}

/// Follows window drags for the Snap Assistant (`on`), or stops.
pub(super) fn follow_drags(on: bool) -> Result<(), String> {
    if on {
        return crate::kwin::run(DRAG_PLUGIN, "zone-drag", DRAG_JS);
    }
    crate::kwin::unload(DRAG_PLUGIN);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_becomes_a_tree_kwin_can_build() {
        let main = &super::super::layout::presets()[2];
        let js = node_js(&main.root);
        assert!(js.starts_with("[true, [[0.6666667, null], [0.33333334, [false, [[0.5, null], [0.5, null]]]]]]"), "{js}");
        let s = script(&[("DP-1".into(), js, 8)], ("null", 0));
        assert!(s.contains("[\"DP-1\", [true,") && s.contains(", 8]];"));
        assert!(s.contains("const others = [null, 0];"));
        assert!(s.contains("resizeByPixels") && s.contains("root.padding = space"));
        assert!(s.contains("\"ZonesTiles\", report);"));
    }

    #[test]
    fn the_arrow_keys_script_registers_four_shortcuts_and_nine_zones() {
        let js = arrows_script();
        assert_eq!(js.matches("Archtoys: move the window").count(), 4 + 9);
        assert!(js.contains("registerShortcut(name, text, \"Meta+\"") && js.contains("w.frameGeometry ="));
        // v1.2.0: Meta + Ctrl + 1 is the first zone, named as kglobalaccel gets its keys
        assert!(js.contains("[\"Archtoys zone 1\", \"Archtoys: move the window to zone 1\"]") && js.contains("\"Meta+Ctrl+\" + (i + 1)"));
        let keys = our_keys();
        assert_eq!(keys.len(), 13);
        assert_eq!(keys[4], ("Archtoys zone 1".to_string(), "Archtoys: move the window to zone 1".to_string(), 0x1400_0031));
        assert_eq!(keys[12].2, 0x1400_0039);
        // the cycle key: Meta + Ctrl + Page Down
        let cycle = cycle_script();
        assert!(cycle.contains("registerShortcut(\"Archtoys zone next window\", ") && cycle.contains("\"Meta+Ctrl+PgDown\", next);"));
    }

    #[test]
    fn a_drag_step_is_read() {
        let d = parse_drag("DP-1;0,0,2560,1440;0,0,2560,1396.5;812,0").unwrap();
        assert_eq!(d, ("DP-1".into(), (0, 0, 2560, 1440), (0, 0, 2560, 1397), (812, 0)));
        assert_eq!(parse_drag("DP-1;0,0,1,1;0,0,1"), None);
        assert_eq!(parse_drag(""), None);
    }

    #[test]
    fn a_garbage_screen_from_kwin_no_longer_makes_a_huge_window() {
        // the target window took the work area's size: 2^31 px wide
        for bad in ["0,0,2147483647,1080", "0,0,inf,1080", "0,0,-1920,1080", "0,0,0,0", "1e12,0,1920,1080"] {
            assert_eq!(parse_drag(&format!("DP-1;0,0,1920,1080;{bad};5,5")), None, "{bad}");
            assert_eq!(parse_drag(&format!("DP-1;{bad};0,0,1920,1080;5,5")), None, "{bad}");
        }
        // two 8K screens side by side, one left of the first, are still read
        assert!(parse_drag("DP-2;-7680,0,7680,4320;-7680,0,7680,4280;5,5").is_some());
    }

    #[test]
    fn the_drag_script_reports_to_archtoys_on_plasma_6_and_5() {
        assert!(
            DRAG_JS.contains("\"KdeZoneDrag\", where(w), function (text)")
                && DRAG_JS.contains("\"KdeZoneDrop\", where(w), function (text)")
        );
        // v1.0.2: light while dragging, ~30 steps a second, the small window moved only when its place changes
        assert!(DRAG_JS.contains("if (now - sent < 33) return;") && DRAG_JS.contains("if (answer[1] === panelText) return;"));
        // never KWin's outline: it's the one KWin's own tiles and edge previews use (v1.0.1)
        assert!(!DRAG_JS.contains("showOutline"));
        // nor hidden (v1.1.0: hiding it made KWin show it again, animated, at each move):
        // the zone is lit by Archtoys' own see-through window
        assert!(!DRAG_JS.contains("hideOutline"));
        assert!(DRAG_JS.contains("lit = answer[2] === \"1\" ? nums(answer[0]) : null;") && DRAG_JS.contains("w.opacity = 0.35;"));
        assert!(DRAG_JS.contains("zones = w;") && DRAG_JS.contains("smalls = smalls.filter(o => o !== w);"));
        assert!(DRAG_JS.contains("workspace.cursorPosChanged.connect(() => { if (dragged) step(dragged); })"));
        assert!(DRAG_JS.contains("interactiveMoveResizeStepped || w.clientStepUserMovedResized"));
        assert!(DRAG_JS.contains("w.caption === \"Archtoys Zones\""));
        // v1.2.0: the bar grows into the strip, kept centred
        assert!(DRAG_JS.contains("w.frameGeometryChanged.connect(() => {") && DRAG_JS.contains("\"KdeZonesGrown\");"));
        // v1.3.0: one closed after the next opened leaves the open one placed
        assert!(DRAG_JS.contains("zones = smalls.length ? smalls[smalls.length - 1] : null;"));
        // v1.2.0: a window dropped in a zone here gets its size back when it's dropped on none
        assert!(DRAG_JS.contains("{ restore(w); return; }") && DRAG_JS.contains("before.set(String(w.internalId)"));
    }

    #[test]
    fn the_kwin_version_is_read_from_its_support_information() {
        let info = "Version\n=======\nKWin version: 5.27.10\nQt Version: 5.15.12\n";
        assert_eq!(version_in(info), Some(("5.27.10".into(), (5, 27))));
        assert!(version_in("KWin version: 5.26.5").unwrap().1 < OLDEST);
        assert!(version_in("  kwin version: 6.2.4").unwrap().1 >= OLDEST);
        assert_eq!(version_in("Qt Version: 6.8"), None);
    }
}

#[cfg(test)]
mod hunt_tests {
    use super::*;
    use crate::hunt;

    #[test]
    fn kwin_answers_and_layouts_survive_garbage() {
        for t in hunt::texts() {
            let _ = (parse_drag(&t), version_in(&t));
            let _ = version_in(&format!("KWin version: {t}"));
            let _ = parse_drag(&format!("{t};1e40,-1e40,NaN,inf;{t};0,0"));
        }
        assert_eq!(parse_drag("DP-1;1e40,-1e40,NaN,0;0,0,1,1;5,5"), None);
        // a layout from a damaged config, as the script gets it: numbers only, never inf or NaN
        for json in hunt::json_values() {
            let Ok(node) = serde_json::from_str::<Node>(&format!(
                "{{\"Split\": {{\"across\": true, \"parts\": [[{json}, \"Zone\"], [1, \"Zone\"]]}}}}"
            )) else {
                continue;
            };
            let js = node_js(&super::super::layout::tidy(node));
            assert!(!js.contains("inf") && !js.contains("NaN"), "{js}");
        }
    }
}
