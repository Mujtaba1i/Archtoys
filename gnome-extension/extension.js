// The Archtoys helper for GNOME Shell (v0.9.4).
//
// On KDE, Archtoys loads small KWin scripts into the desktop. GNOME only runs
// JavaScript extensions, so this is the same thing for GNOME: the hands.
// Archtoys (the app) decides everything and calls these methods over D-Bus:
//
//   SetOpacity   the Archtoys window fades out during a capture, in place
//   Raise        brings the Archtoys window to the front (Wayland apps can't)
//   Remember     the window comes back where it was closed (apps can't place
//                their windows on Wayland); moves are sent back with SaveGeometry
//   Screenshot   a picture of every screen, without the mouse pointer: a PNG
//                in the user's runtime folder, its path given back
//   SetTray      the tray icon, shown only while no AppIndicator host runs
//   SetZones     FancyZones (v1.0.0): follow window drags (ZoneDrag, ZoneDropAt / ZoneDrop
//                back to Archtoys) and take Super + arrow keys (ZoneArrow)
//   ShowZones    draws the zones Archtoys worked out over the screen
//   MoveWindow   puts the dropped (or focused) window in its zone
//
// Only Archtoys may call them (checked below), so the screenshot is not open
// to every app on the session bus.
//
// Written for Archtoys, with ideas from Tiling Shell and domferr's
// Linux-PowerToys (credited in the README). MIT, like Archtoys.

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import St from 'gi://St';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

Gio._promisify(Shell.Screenshot.prototype, 'screenshot', 'screenshot_finish');

const APP = 'io.github.Mujtaba1i.Archtoys';
const APP_PATH = '/io/github/Mujtaba1i/Archtoys';
const PATH = '/io/github/Mujtaba1i/Archtoys/Shell';
const WATCHER = 'org.kde.StatusNotifierWatcher';

const IFACE = `<node>
  <interface name="io.github.Mujtaba1i.Archtoys.Shell">
    <method name="Version"><arg type="s" direction="out"/></method>
    <method name="SetOpacity"><arg type="d" name="opacity" direction="in"/></method>
    <method name="Raise"/>
    <method name="Remember"><arg type="ai" name="geometry" direction="in"/></method>
    <method name="Screenshot">
      <arg type="b" name="cursor" direction="in"/>
      <arg type="s" name="path" direction="out"/>
    </method>
    <method name="SetTray">
      <arg type="s" name="icon" direction="in"/>
      <arg type="s" name="awake" direction="in"/>
      <arg type="b" name="screen" direction="in"/>
    </method>
    <method name="SetZones">
      <arg type="b" name="follow" direction="in"/>
      <arg type="b" name="arrows" direction="in"/>
      <arg type="u" name="mask" direction="in"/>
      <arg type="as" name="connectors" direction="in"/>
    </method>
    <method name="ShowZones"><arg type="s" name="json" direction="in"/></method>
    <method name="MoveWindow">
      <arg type="ai" name="frame" direction="in"/>
      <arg type="b" name="focused" direction="in"/>
    </method>
  </interface>
</node>`;

const LENGTHS = ['15 minutes', '30 minutes', '1 hour', '2 hours', '4 hours', '8 hours', 'Until turned off'];

function isMain(win) {
    return win && win.get_wm_class() === 'archtoys' && win.get_title() === 'Archtoys';
}

function mainWindow() {
    return global.get_window_actors().map(a => a.meta_window).find(isMain) ?? null;
}

// `failed`: called when the call didn't work (an older Archtoys without the method)
function callApp(method, args = null, failed = null) {
    Gio.DBus.session.call(APP, APP_PATH, APP, method, args, null, Gio.DBusCallFlags.NONE, 2000, null, (conn, res) => {
        try {
            conn.call_finish(res);
        } catch (e) {
            console.debug(`Archtoys helper: ${method}: ${e.message}`);
            failed?.();
        }
    });
}

// The caller is Archtoys: the process that owns Archtoys' bus name (it may
// call on another of its connections), and its program file is named
// archtoys (.deb, RPM, AUR, AppImage, tarball).
async function fromArchtoys(sender) {
    const ask = (method, arg) => new Promise((resolve, reject) => {
        Gio.DBus.session.call('org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus', method,
            new GLib.Variant('(s)', [arg]), null, Gio.DBusCallFlags.NONE, 1000, null, (conn, res) => {
                try {
                    resolve(conn.call_finish(res).deep_unpack()[0]);
                } catch (e) {
                    reject(e);
                }
            });
    });
    try {
        const owner = await ask('GetNameOwner', APP);
        const pid = await ask('GetConnectionUnixProcessID', sender);
        if (await ask('GetConnectionUnixProcessID', owner) !== pid)
            return false;
        return GLib.path_get_basename(GLib.file_read_link(`/proc/${pid}/exe`)) === 'archtoys';
    } catch (e) {
        return false;
    }
}

class Tray {
    constructor(uuid) {
        this._uuid = uuid;
        this._button = null;
        this._icon = '';
        this._awake = '';
        this._screen = true;
        this._appRunning = false;
        this._watcherRunning = false;
        this._watches = [
            Gio.bus_watch_name(Gio.BusType.SESSION, APP, Gio.BusNameWatcherFlags.NONE,
                () => this._running(true), () => this._running(false)),
            Gio.bus_watch_name(Gio.BusType.SESSION, WATCHER, Gio.BusNameWatcherFlags.NONE,
                () => this._host(true), () => this._host(false)),
        ];
    }

    _running(on) {
        this._appRunning = on;
        // Archtoys (re)started: it sends its icon and the window's place again
        if (on)
            callApp('TrayAction', new GLib.Variant('(si)', ['hello', 0]));
        else
            this._icon = '';
        this._sync();
    }

    _host(on) {
        this._watcherRunning = on;
        this._sync();
    }

    set(icon, awake, screen) {
        this._icon = icon;
        this._awake = awake;
        this._screen = screen;
        this._sync();
    }

    // Archtoys' own icon only where no AppIndicator host shows it: never two
    _sync() {
        const show = this._appRunning && !this._watcherRunning && this._icon !== '';
        if (!show) {
            this._button?.destroy();
            this._button = null;
            return;
        }
        if (!this._button) {
            this._button = new PanelMenu.Button(0.0, 'Archtoys', false);
            this._image = new St.Icon({style_class: 'system-status-icon'});
            this._button.add_child(this._image);
            // a change while the menu is open waits for it to close
            this._button.menu.connect('open-state-changed', (menu, open) => {
                if (!open && this._stale)
                    this._fillMenu();
            });
            Main.panel.addToStatusArea(this._uuid, this._button);
        }
        this._image.gicon = Gio.FileIcon.new(Gio.File.new_for_path(this._icon));
        if (this._button.menu.isOpen)
            this._stale = true;
        else
            this._fillMenu();
    }

    _fillMenu() {
        this._stale = false;
        const menu = this._button.menu;
        menu.removeAll();
        const action = (name, value = 0) => () => callApp('TrayAction', new GLib.Variant('(si)', [name, value]));
        const item = (label, act) => {
            const it = new PopupMenu.PopupMenuItem(label);
            it.connect('activate', act);
            menu.addMenuItem(it);
        };
        item('Open', action('open'));
        item('Extract text', action('extract'));
        menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        if (this._awake !== '') {
            const line = new PopupMenu.PopupMenuItem(`Awake: ${this._awake}`, {reactive: false});
            menu.addMenuItem(line);
        }
        const keep = new PopupMenu.PopupSubMenuMenuItem('Keep awake');
        LENGTHS.forEach((label, i) => keep.menu.addAction(label, action('awake-start', i)));
        menu.addMenuItem(keep);
        if (this._awake !== '') {
            item('Add 15 minutes', action('awake-add', 15));
            item('Stop keeping awake', action('awake-stop'));
        }
        const screen = new PopupMenu.PopupSwitchMenuItem('Keep the screen on', this._screen);
        screen.connect('toggled', (it, on) => callApp('TrayAction', new GLib.Variant('(si)', ['awake-screen', on ? 1 : 0])));
        menu.addMenuItem(screen);
        menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        item('Quit', action('quit'));
    }

    destroy() {
        this._watches.forEach(id => Gio.bus_unwatch_name(id));
        this._button?.destroy();
        this._button = null;
    }
}

// --- FancyZones (v1.0.0): Archtoys works out the zones, this follows the
// drags, draws what it's told (mockups 06 and 07) and moves the windows ---

// Super + arrows in GNOME, taken while Win + arrow keys is on in Archtoys
const ARROW_KEYS = {'toggle-tiled-left': 'left', 'toggle-tiled-right': 'right', 'maximize': 'up', 'unmaximize': 'down'};

function isMove(op) {
    const moves = [Meta.GrabOp.MOVING, Meta.GrabOp.KEYBOARD_MOVING, Meta.GrabOp.MOVING_UNCONSTRAINED].filter(o => o !== undefined);
    return moves.includes(op);
}

function monitorAt(x, y) {
    for (let i = 0; i < global.display.get_n_monitors(); i++) {
        const m = global.display.get_monitor_geometry(i);
        if (x >= m.x && x < m.x + m.width && y >= m.y && y < m.y + m.height)
            return i;
    }
    return global.display.get_primary_monitor();
}

function rgba(hex, alpha) {
    const n = parseInt(hex.slice(1), 16);
    return `rgba(${n >> 16 & 255}, ${n >> 8 & 255}, ${n & 255}, ${alpha})`;
}

function box(x, y, w, h, style) {
    const actor = new St.Widget({style, x: Math.round(x), y: Math.round(y), width: Math.round(w), height: Math.round(h)});
    return actor;
}

class Zones {
    constructor() {
        this._follow = false;
        this._arrows = false;
        this._mask = Clutter.ModifierType.SHIFT_MASK;
        this._connectors = [];
        this._timer = 0;
        this._win = null;
        this._actor = null;
        this._begin = global.display.connect('grab-op-begin', (d, win, op) => {
            if (this._follow && win && isMove(op))
                this._start(win);
        });
        this._end = global.display.connect('grab-op-end', () => this._stop());
    }

    destroy() {
        global.display.disconnect(this._begin);
        global.display.disconnect(this._end);
        this._stopTimer();
        this.show('');
        this._setArrows(false);
    }

    set(follow, arrows, mask, connectors) {
        this._follow = follow;
        this._mask = mask || Clutter.ModifierType.SHIFT_MASK;
        this._connectors = connectors;
        this._setArrows(arrows);
    }

    _connector(index) {
        const manager = global.backend.get_monitor_manager();
        return this._connectors.find(c => manager.get_monitor_for_connector(c) === index) ?? '';
    }

    _area(index) {
        const m = global.display.get_monitor_geometry(index);
        const w = Main.layoutManager.getWorkAreaForMonitor(index);
        return [[m.x, m.y, m.width, m.height], [w.x, w.y, w.width, w.height]];
    }

    _start(win) {
        this._stopTimer();
        this._win = win;
        this._last = '';
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 40, () => {
            const now = this._now();
            const key = now.slice(3).join(',');
            if (key !== this._last) {
                this._last = key;
                callApp('ZoneDrag', new GLib.Variant('(saiaiiib)', now));
            }
            return GLib.SOURCE_CONTINUE;
        });
    }

    // the screen, its area and work area, the pointer and the key, as ZoneDrag sends them
    _now() {
        const [x, y, mods] = global.get_pointer();
        const index = monitorAt(x, y);
        const [monitor, work] = this._area(index);
        return [this._connector(index), monitor, work, x, y, (mods & this._mask) !== 0];
    }

    _stopTimer() {
        if (this._timer) {
            GLib.source_remove(this._timer);
            this._timer = 0;
        }
    }

    // v1.1.0: the drop says where the pointer ended (the last 40 ms step may
    // not have been sent: the window went to the zone it had left), as KDE's
    // drag script does. Archtoys before 1.1.0 has only ZoneDrop.
    _stop() {
        if (!this._timer)
            return;
        this._stopTimer();
        callApp('ZoneDropAt', new GLib.Variant('(saiaiiib)', this._now()), () => callApp('ZoneDrop'));
    }

    _setArrows(on) {
        if (on === this._arrows)
            return;
        this._arrows = on;
        for (const [name, dir] of Object.entries(ARROW_KEYS)) {
            if (on) {
                Main.wm.setCustomKeybindingHandler(name, Shell.ActionMode.NORMAL, (display, window) => {
                    const win = window ?? global.display.focus_window;
                    if (!win)
                        return;
                    const f = win.get_frame_rect();
                    const index = win.get_monitor();
                    const [, work] = this._area(index);
                    callApp('ZoneArrow', new GLib.Variant('(ssaiai)', [this._connector(index), dir, [f.x, f.y, f.width, f.height], work]));
                });
            } else {
                // GNOME's own handling again
                Meta.keybindings_set_custom_handler(name, null);
            }
        }
    }

    move(frame, focused) {
        const win = focused ? global.display.focus_window : this._win;
        if (!win || frame.length !== 4)
            return;
        if (win.get_maximized && win.get_maximized())
            win.unmaximize(Meta.MaximizeFlags.BOTH);
        win.move_resize_frame(true, frame[0], frame[1], frame[2], frame[3]);
    }

    // `text`: what Archtoys sends (zones.rs gnome_dragged), '' hides it
    show(text) {
        this._actor?.destroy();
        this._actor = null;
        if (!text)
            return;
        const all = JSON.parse(text);
        const [mx, my, mw, mh] = all.monitor;
        const s = all.shown;
        const accent = all.accent;
        const root = new St.Widget({name: 'archtoys-zones', x: mx, y: my, width: mw, height: mh, reactive: false});
        s.zones.forEach((z, i) => {
            const lit = i === s.lit;
            const zone = box(z[0], z[1], z[2], z[3], lit
                ? `border-radius: 12px; background-color: ${rgba(accent, 0.2)}; border: 2px solid ${accent};`
                : 'border-radius: 12px; background-color: rgba(18, 19, 21, 0.28); border: 1px solid rgba(236, 237, 240, 0.22);');
            if (!s.snap) {
                const number = new St.Label({
                    text: `${i + 1}`,
                    style: `font-size: 48px; font-weight: 500; color: ${lit ? '#ffffff' : 'rgba(236, 237, 240, 0.45)'};`,
                    x_align: Clutter.ActorAlign.CENTER, y_align: Clutter.ActorAlign.CENTER, x_expand: true, y_expand: true,
                });
                zone.layout_manager = new Clutter.BinLayout();
                zone.add_child(number);
            }
            root.add_child(zone);
        });
        const [wx, wy, ww, wh] = s.work;
        if (s.snap) {
            const n = all.thumbs.length;
            const sw = n * 144 + 12;
            const strip = box(wx + (ww - sw) / 2, wy + 16, sw, 100,
                'border-radius: 16px; background-color: rgba(18, 19, 21, 0.88); border: 1px solid rgba(236, 237, 240, 0.1);');
            all.thumbs.forEach((zones, i) => {
                const on = i === s.snap_layout;
                const thumb = box(12 + i * 144, 12, 132, 76, on
                    ? 'border-radius: 10px; background-color: #26282c; border: 1px solid rgba(236, 237, 240, 0.16);'
                    : 'border-radius: 10px; background-color: #1e1f23;');
                zones.forEach((c, j) => {
                    const color = on && j === s.snap_zone ? accent : on ? '#3e4047' : '#34363c';
                    thumb.add_child(box(6 + c[0] * 120 + c[4] * 4, 6 + c[1] * 64 + c[5] * 4, c[2] * 120 + c[6] * 4, c[3] * 64 + c[7] * 4,
                        `border-radius: 4px; background-color: ${color};`));
                });
                strip.add_child(thumb);
            });
            root.add_child(strip);
        }
        // the hint at the bottom left, its line in the accent color
        const hint = new St.BoxLayout({style: 'spacing: 8px; padding: 0 16px; height: 44px;', y_align: Clutter.ActorAlign.CENTER});
        if (!s.snap)
            hint.add_child(new St.Label({text: s.key, y_align: Clutter.ActorAlign.CENTER,
                style: 'font-family: monospace; font-size: 12px; color: #ecedf0; background-color: #232428; border-radius: 6px; padding: 3px 8px;'}));
        hint.add_child(new St.Label({text: s.snap ? 'Drag a window to the top of the screen, then onto a zone of a layout' : 'held, drop the window on a zone',
            y_align: Clutter.ActorAlign.CENTER, style: 'font-size: 14px; color: #ecedf0;'}));
        const toast = new St.BoxLayout({vertical: true,
            style: 'border-radius: 12px; background-color: rgba(26, 27, 30, 0.96); border: 1px solid rgba(236, 237, 240, 0.12);'});
        toast.add_child(hint);
        toast.add_child(new St.Widget({style: `height: 2px; background-color: ${accent};`}));
        toast.set_position(wx + 24, wy + wh - 46 - 28);
        root.add_child(toast);
        // under the dragged window (06), the Snap Assistant's strip over it (07)
        global.window_group.add_child(root);
        const dragged = this._win?.get_compositor_private();
        if (!s.snap && dragged && dragged.get_parent() === global.window_group)
            global.window_group.set_child_below_sibling(root, dragged);
        this._actor = root;
    }
}

class Helper {
    constructor(version, uuid) {
        this._version = version;
        this._saved = null;
        this._hooked = new Map();
        this._tray = new Tray(uuid);
        this._zones = new Zones();
        this._allowed = new Set();
        this._dbus = Gio.DBusExportedObject.wrapJSObject(IFACE, this);
        this._dbus.export(Gio.DBus.session, PATH);
        // a Wayland window gets its title and app id after it is created: it is
        // known for sure once it is shown (placed by GNOME, not drawn yet)
        this._created = global.display.connect('window-created', (d, win) => {
            const shown = win.connect('shown', () => {
                win.disconnect(shown);
                if (!this._gone)
                    this._hook(win, true);
            });
        });
        this._grabEnd = global.display.connect('grab-op-end', (d, win) => {
            if (isMain(win))
                this._remember(win);
        });
        global.get_window_actors().forEach(a => this._hook(a.meta_window, false));
    }

    destroy() {
        this._gone = true; // windows still waiting to be shown leave it alone
        this._dbus.unexport();
        global.display.disconnect(this._created);
        global.display.disconnect(this._grabEnd);
        for (const [win, id] of this._hooked)
            win.disconnect(id);
        this._hooked.clear();
        this._tray.destroy();
        this._zones.destroy();
    }

    // --- the window's place (what kwin.rs's remember script does on KDE) ---

    _onScreen(g) {
        const cx = g[0] + g[2] / 2, cy = g[1] + g[3] / 2;
        for (let i = 0; i < global.display.get_n_monitors(); i++) {
            const m = global.display.get_monitor_geometry(i);
            if (cx >= m.x && cx < m.x + m.width && cy >= m.y && cy < m.y + m.height)
                return true;
        }
        return false;
    }

    _hook(win, fresh) {
        if (!isMain(win) || this._hooked.has(win))
            return;
        this._hooked.set(win, win.connect('unmanaging', () => {
            this._remember(win);
            this._hooked.delete(win);
        }));
        const saved = this._saved;
        if (fresh && saved && this._onScreen(saved))
            win.move_frame(true, saved[0], saved[1]);
    }

    _remember(win) {
        const r = win.get_frame_rect();
        this._saved = [r.x, r.y, r.width, r.height];
        callApp('SaveGeometry', new GLib.Variant('(s)', [this._saved.join(',')]));
    }

    // --- D-Bus ---

    async _guard(params, invocation, work) {
        // a connection's unique name is never used again: checked once each
        const sender = invocation.get_sender();
        if (!this._allowed.has(sender) && !await fromArchtoys(sender)) {
            invocation.return_dbus_error('org.freedesktop.DBus.Error.AccessDenied', 'Only Archtoys may call this');
            return;
        }
        this._allowed.add(sender);
        try {
            invocation.return_value(await work(params)); // GJS hands the arguments unpacked
        } catch (e) {
            invocation.return_dbus_error('org.freedesktop.DBus.Error.Failed', e.message);
        }
    }

    VersionAsync(params, invocation) {
        invocation.return_value(new GLib.Variant('(s)', [this._version]));
    }

    SetOpacityAsync(params, invocation) {
        this._guard(params, invocation, ([opacity]) => {
            const actor = mainWindow()?.get_compositor_private();
            if (actor)
                actor.opacity = Math.round(Math.min(Math.max(opacity, 0), 1) * 255);
            return null;
        });
    }

    RaiseAsync(params, invocation) {
        this._guard(params, invocation, () => {
            const win = mainWindow();
            if (win) {
                const actor = win.get_compositor_private();
                if (actor)
                    actor.opacity = 255;
                win.unminimize();
                Main.activateWindow(win);
            }
            return null;
        });
    }

    RememberAsync(params, invocation) {
        this._guard(params, invocation, ([g]) => {
            this._saved = g.length === 4 && g[2] >= 100 && g[3] >= 100 ? g : null;
            return null;
        });
    }

    ScreenshotAsync(params, invocation) {
        this._guard(params, invocation, async ([cursor]) => {
            // in the user's private runtime folder, readable by the user only; Archtoys deletes it
            const path = GLib.build_filenamev([GLib.get_user_runtime_dir(), `archtoys-shot-${GLib.uuid_string_random()}.png`]);
            const stream = Gio.File.new_for_path(path).replace(null, false, Gio.FileCreateFlags.PRIVATE, null);
            try {
                await new Shell.Screenshot().screenshot(cursor, stream);
            } finally {
                stream.close(null);
            }
            return new GLib.Variant('(s)', [path]);
        });
    }

    SetTrayAsync(params, invocation) {
        this._guard(params, invocation, ([icon, awake, screen]) => {
            this._tray.set(icon, awake, screen);
            return null;
        });
    }

    SetZonesAsync(params, invocation) {
        this._guard(params, invocation, ([follow, arrows, mask, connectors]) => {
            this._zones.set(follow, arrows, mask, connectors);
            return null;
        });
    }

    ShowZonesAsync(params, invocation) {
        this._guard(params, invocation, ([json]) => {
            this._zones.show(json);
            return null;
        });
    }

    MoveWindowAsync(params, invocation) {
        this._guard(params, invocation, ([frame, focused]) => {
            this._zones.move(frame, focused);
            return null;
        });
    }
}

export default class ArchtoysHelper extends Extension {
    enable() {
        this._helper = new Helper(this.metadata['version-name'] ?? '', this.uuid);
    }

    disable() {
        this._helper?.destroy();
        this._helper = null;
    }
}
