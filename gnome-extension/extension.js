// The Archtoys helper for GNOME Shell.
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
//   SetZones     FancyZones: follow window drags (ZoneDrag, ZoneDropAt / ZoneDrop
//                back to Archtoys) and take Super + arrow keys (ZoneArrow)
//   SetZoneKeys  FancyZones: take Super + Ctrl + 1 to 9 (ZoneNumber) and
//                Super + Ctrl + Page Down (the next window in the focused one's zone)
//   ShowZones    draws the zones Archtoys worked out over the screen
//   MoveWindow   puts the dropped (or focused) window in its zone
//   SetAwakeTile Awake's Quick Settings tile next to the Caffeine
//                extension: shown or not (without Caffeine it always is)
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
import * as QuickSettings from 'resource:///org/gnome/shell/ui/quickSettings.js';

Gio._promisify(Shell.Screenshot.prototype, 'screenshot', 'screenshot_finish');

const APP = 'io.github.Mujtaba1i.Archtoys';
const APP_PATH = '/io/github/Mujtaba1i/Archtoys';
const PATH = '/io/github/Mujtaba1i/Archtoys/Shell';
const WATCHER = 'org.kde.StatusNotifierWatcher';
const CAFFEINE = 'caffeine@patapon.info';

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
    <method name="SetZoneKeys">
      <arg type="b" name="numbers" direction="in"/>
      <arg type="b" name="cycle" direction="in"/>
    </method>
    <method name="ShowZones"><arg type="s" name="json" direction="in"/></method>
    <method name="SetAwakeTile"><arg type="b" name="shown" direction="in"/></method>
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
        // updated by the package manager while it runs: "/usr/bin/archtoys (deleted)"
        return GLib.path_get_basename(GLib.file_read_link(`/proc/${pid}/exe`)).replace(/ \(deleted\)$/, '') === 'archtoys';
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

// --- Awake in Quick Settings: a tile that turns Awake on (until turned off) or off while
// Archtoys runs. Next to Caffeine's own tile it's hidden unless Archtoys says it's wanted
// (a setting there). Archtoys is told whether Caffeine is installed, at start and on change. ---

class AwakeTile {
    constructor(iconPath) {
        this._icon = Gio.FileIcon.new(Gio.File.new_for_path(iconPath));
        this._indicator = null;
        this._toggle = null;
        this._appRunning = false;
        this._awake = '';
        this._wanted = false;
        this._caffeine = this._hasCaffeine();
        this._idle = 0;
        this._watch = Gio.bus_watch_name(Gio.BusType.SESSION, APP, Gio.BusNameWatcherFlags.NONE,
            () => this._running(true), () => this._running(false));
        // installed or removed while the session runs: looked at once the change is done
        // (a removed extension is still listed while the signal is sent)
        this._changed = Main.extensionManager.connect('extension-state-changed', (manager, extension) => {
            if (extension.uuid !== CAFFEINE || this._idle)
                return;
            this._idle = GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
                this._idle = 0;
                const has = this._hasCaffeine();
                if (has !== this._caffeine) {
                    this._caffeine = has;
                    this._tell();
                    this._sync();
                }
                return GLib.SOURCE_REMOVE;
            });
        });
    }

    _hasCaffeine() {
        return Main.extensionManager.lookup(CAFFEINE) !== undefined;
    }

    _tell() {
        if (this._appRunning)
            callApp('TrayAction', new GLib.Variant('(si)', ['caffeine', this._caffeine ? 1 : 0]));
    }

    _running(on) {
        this._appRunning = on;
        if (on)
            this._tell();
        else
            this._awake = '';
        this._sync();
    }

    // Awake's time left ("1:25 left", "On"), '' when it's off (what SetTray gets)
    setAwake(awake) {
        this._awake = awake;
        this._sync();
    }

    setWanted(wanted) {
        this._wanted = wanted;
        this._sync();
    }

    _sync() {
        if (!this._appRunning || (this._caffeine && !this._wanted)) {
            this._remove();
            return;
        }
        if (!this._indicator) {
            this._toggle = new QuickSettings.QuickToggle({title: 'Awake', gicon: this._icon, toggleMode: false});
            // on: until turned off (the last length), as Caffeine does
            this._toggle.connect('clicked', () => callApp('TrayAction', new GLib.Variant('(si)',
                this._awake !== '' ? ['awake-stop', 0] : ['awake-start', LENGTHS.length - 1])));
            this._indicator = new QuickSettings.SystemIndicator();
            this._indicator.quickSettingsItems.push(this._toggle);
            Main.panel.statusArea.quickSettings.addExternalIndicator(this._indicator);
        }
        this._toggle.checked = this._awake !== '';
        this._toggle.subtitle = this._awake !== '' && this._awake !== 'On' ? this._awake : null;
    }

    _remove() {
        this._indicator?.quickSettingsItems.forEach(item => item.destroy());
        this._indicator?.destroy();
        this._indicator = null;
        this._toggle = null;
    }

    destroy() {
        Gio.bus_unwatch_name(this._watch);
        Main.extensionManager.disconnect(this._changed);
        if (this._idle)
            GLib.source_remove(this._idle);
        this._remove();
    }
}

// --- FancyZones: Archtoys works out the zones, this follows the drags, draws what it's
// told (mockups 06 and 07) and moves the windows ---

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

// The mockups' cubic-bezier(.2, .8, .2, 1) at `t` (0 to 1), as zones/mod.rs ease()
function ease(t) {
    const at = (a, b, s) => 3 * (1 - s) * (1 - s) * s * a + 3 * (1 - s) * s * s * b + s * s * s;
    let lo = 0, hi = 1;
    for (let i = 0; i < 24; i++) {
        const mid = (lo + hi) / 2;
        if (at(0.2, 0.2, mid) < t)
            lo = mid;
        else
            hi = mid;
    }
    return at(0.8, 1, (lo + hi) / 2);
}

// `hex` ('#rrggbb') moved `t` of the way to `to`, at alpha `alpha`
function mix(hex, to, t, alpha = 1) {
    const rgb = h => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16));
    const [a, b] = [rgb(hex), rgb(to)];
    return `rgba(${a.map((v, i) => Math.round(v + (b[i] - v) * t)).join(', ')}, ${alpha})`;
}

// How long the closed bar takes to grow into the strip (mockups 06 and 07)
const GROW_MS = 300;

// an app's own window: the desktop's icons, a dock or a panel never go in a zone
function normal(win) {
    return win?.get_window_type() === Meta.WindowType.NORMAL;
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
        this._before = new WeakMap();
        // what Archtoys sent, when the strip opened, and the grow's timer
        this._text = '';
        this._openedAt = 0;
        this._growing = 0;
        this._begin = global.display.connect('grab-op-begin', (d, win, op) => {
            if (this._follow && win && isMove(op))
                this._start(win);
        });
        this._end = global.display.connect('grab-op-end', () => this._stop());
        // Super + Ctrl keys: each grabbed accelerator's action and what it does
        this._grabs = new Map();
        // GNOME's own key bindings taken over (setKeys)
        this._taken = [];
        this._accel = global.display.connect('accelerator-activated', (d, action) => this._grabs.get(action)?.());
        // Archtoys quit or crashed: Super + arrows and the keys go back to GNOME
        // (they did nothing until it ran again). Its "hello" sends them again.
        this._watch = Gio.bus_watch_name(Gio.BusType.SESSION, APP, Gio.BusNameWatcherFlags.NONE, null, () => {
            this.set(false, false, 0, []);
            this.setKeys(false, false);
            this._stopTimer();
            this.show('');
        });
    }

    destroy() {
        Gio.bus_unwatch_name(this._watch);
        global.display.disconnect(this._begin);
        global.display.disconnect(this._end);
        global.display.disconnect(this._accel);
        this._ungrab();
        this._stopTimer();
        this.show('');
        if (this._growing)
            GLib.source_remove(this._growing);
        this._growing = 0;
        this._setArrows(false);
    }

    set(follow, arrows, mask, connectors) {
        this._follow = follow;
        this._mask = mask || Clutter.ModifierType.SHIFT_MASK;
        this._connectors = connectors;
        this._setArrows(arrows);
    }

    // Super + Ctrl + 1 to 9 (`numbers`, with Super + arrows in Archtoys) and
    // Super + Ctrl + Page Down (`cycle`, its own switch), taken while they're on
    setKeys(numbers, cycle) {
        this._ungrab();
        const want = [];
        if (numbers) {
            for (let n = 1; n <= 9; n++)
                want.push([`<Super><Control>${n}`, () => this._toZone(n), n]);
        }
        if (cycle)
            want.push(['<Super><Control>Page_Down', () => this._cycle()]);
        for (const [accel, act, n] of want) {
            const action = global.display.grab_accelerator(accel, Meta.KeyBindingFlags.NONE);
            // GNOME 46 has its own Super + Ctrl + 1 to 9 (a new window of the dock's Nth app): taken over while on, as Super + arrows are
            if (action === Meta.KeyBindingAction.NONE && n && Main.wm.setCustomKeybindingHandler) {
                const name = `open-new-window-application-${n}`;
                if (Meta.keybindings_set_custom_handler(name, null)) {
                    Main.wm.setCustomKeybindingHandler(name, Shell.ActionMode.NORMAL, act);
                    this._taken.push(name);
                    continue;
                }
            }
            if (action === Meta.KeyBindingAction.NONE) {
                console.warn(`Archtoys helper: ${accel} is taken`);
                continue;
            }
            Main.wm.allowKeybinding(Meta.external_binding_name_for_action(action), Shell.ActionMode.NORMAL);
            this._grabs.set(action, act);
        }
    }

    _ungrab() {
        for (const action of this._grabs.keys()) {
            global.display.ungrab_accelerator(action);
            Main.wm.allowKeybinding(Meta.external_binding_name_for_action(action), Shell.ActionMode.NONE);
        }
        this._grabs.clear();
        // GNOME's own handler back (what windowManager.js gave it)
        const own = Main.wm._openNewApplicationWindow?.bind(Main.wm);
        for (const name of this._taken) {
            if (own)
                Main.wm.setCustomKeybindingHandler(name, Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW, own);
            else
                Meta.keybindings_set_custom_handler(name, null);
        }
        this._taken = [];
    }

    // Archtoys knows the zones: it answers with MoveWindow on the focused window
    _toZone(n) {
        const win = global.display.focus_window;
        if (!normal(win))
            return;
        const index = win.get_monitor();
        const [, work] = this._area(index);
        callApp('ZoneNumber', new GLib.Variant('(siai)', [this._connector(index), n, work]));
    }

    // the lowest other window in the focused one's place (its zone) on this
    // workspace comes up, so pressing again goes through them all
    _cycle() {
        const win = global.display.focus_window;
        if (!win)
            return;
        const f = win.get_frame_rect();
        const same = r => Math.abs(r.x - f.x) <= 4 && Math.abs(r.y - f.y) <= 4 && Math.abs(r.width - f.width) <= 4 && Math.abs(r.height - f.height) <= 4;
        const windows = global.workspace_manager.get_active_workspace().list_windows();
        const next = global.display.sort_windows_by_stacking(windows)
            .find(w => w !== win && !w.minimized && w.get_window_type() === Meta.WindowType.NORMAL && same(w.get_frame_rect()));
        if (next)
            Main.activateWindow(next);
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

    // the drop says where the pointer ended (the last 40 ms step may not have been sent, so the
    // window went to the zone it had left), as KDE's drag script does. Archtoys before 1.1.0 has
    // only ZoneDrop.
    // The key as it was when the button came up: GNOME reads input on its own thread, so a key let
    // go right after the button can already be up when this runs (the drop missed its zone).
    // grab-op-end comes while GNOME handles that release, so it is the current event.
    _stop() {
        if (!this._timer)
            return;
        this._stopTimer();
        const now = this._now();
        const ev = Clutter.get_current_event();
        if (ev && ev.type() === Clutter.EventType.BUTTON_RELEASE)
            now[5] = (ev.get_state() & this._mask) !== 0;
        callApp('ZoneDropAt', new GLib.Variant('(saiaiiib)', now), () => callApp('ZoneDrop'));
    }

    _setArrows(on) {
        if (on === this._arrows)
            return;
        this._arrows = on;
        for (const [name, dir] of Object.entries(ARROW_KEYS)) {
            if (on) {
                Main.wm.setCustomKeybindingHandler(name, Shell.ActionMode.NORMAL, (display, window) => {
                    const win = window ?? global.display.focus_window;
                    if (!normal(win))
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

    // `frame` empty: the window was dropped on no zone
    move(frame, focused) {
        const win = focused ? global.display.focus_window : this._win;
        if (!win)
            return;
        if (frame.length === 0) {
            this._restore(win);
            return;
        }
        if (frame.length !== 4)
            return;
        // its size before the first zone, and the zone's
        const f = win.get_frame_rect();
        const was = this._before.get(win);
        this._before.set(win, [was ? was[0] : f.width, was ? was[1] : f.height, frame[2], frame[3]]);
        if (win.get_maximized && win.get_maximized())
            win.unmaximize(Meta.MaximizeFlags.BOTH);
        win.move_resize_frame(true, frame[0], frame[1], frame[2], frame[3]);
    }

    // Dragged out of a zone Archtoys put it in: its size back (as KWin does for
    // its tiles), the pointer as far into it as before. Not when it was resized since.
    _restore(win) {
        const was = this._before.get(win);
        this._before.delete(win);
        if (!was || (win.get_maximized && win.get_maximized()))
            return;
        const f = win.get_frame_rect();
        if (Math.abs(f.width - was[2]) > 2 || Math.abs(f.height - was[3]) > 2)
            return;
        const [px] = global.get_pointer();
        const x = Math.round(px - (px - f.x) * was[0] / Math.max(1, f.width));
        win.move_resize_frame(true, x, f.y, was[0], was[1]);
    }

    // `text`: what Archtoys sends (zones.rs gnome_dragged), '' hides it. The strip grows from
    // the closed bar for 300 ms when it opens.
    show(text) {
        this._text = text;
        const snap = text !== '' && JSON.parse(text).shown.snap;
        if (!snap)
            this._openedAt = 0;
        else if (!this._openedAt)
            this._openedAt = GLib.get_monotonic_time() / 1000;
        this._draw();
        if (snap && !this._growing) {
            this._growing = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 16, () => {
                this._draw();
                if (this._grown() < 1)
                    return GLib.SOURCE_CONTINUE;
                this._growing = 0;
                return GLib.SOURCE_REMOVE;
            });
        }
    }

    // how far the strip has grown (0 to 1, eased)
    _grown() {
        if (!this._openedAt)
            return 1;
        return ease(Math.min(1, (GLib.get_monotonic_time() / 1000 - this._openedAt) / GROW_MS));
    }

    _draw() {
        this._actor?.destroy();
        this._actor = null;
        const text = this._text;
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
            // a shelf hanging from the top edge (mockup 07) that grows from a thin
            // accent bar (06): 150 x 90 cards 16 apart, padding 18 24 14, a 1px side
            // edge each side and a 3px accent edge at the bottom
            const n = all.thumbs.length;
            const g = this._grown();
            const sw = 160 + (n * 166 + 34 - 160) * g, sh = 6 + 119 * g;
            const shadow = `0 ${Math.round(18 * g)}px ${Math.round(14 + 36 * g)}px ${mix(accent, '#000000', g, 1 - 0.55 * g)}`;
            const strip = box(wx + (ww - sw) / 2, wy, sw, sh, `background-color: ${mix(accent, '#1b1c20', g)}; box-shadow: ${shadow};`);
            // the cards cut at the strip's edge while it grows (the shadow is the strip's own, outside it)
            const inside = box(0, 0, sw, sh, '');
            inside.clip_to_allocation = true;
            const side = `background-color: rgba(236, 237, 240, ${0.1 * g});`;
            inside.add_child(box(0, 0, 1, sh - 3, side));
            inside.add_child(box(sw - 1, 0, 1, sh - 3, side));
            inside.add_child(box(0, sh - 3, sw, 3, `background-color: ${accent};`));
            all.thumbs.forEach((zones, i) => {
                const on = i === s.snap_layout;
                const card = box(25 + i * 166, 18, 150, 90, `border-radius: 10px; background-color: ${on ? '#2a2c31' : '#232428'}; ` +
                    `border: 2px solid ${on ? accent : 'rgba(236, 237, 240, 0.1)'};`);
                card.opacity = Math.round(255 * g);
                zones.forEach((c, j) => {
                    const lit = on && j === s.snap_zone;
                    card.add_child(box(10 + c[0] * 136, 10 + c[1] * 76, c[2] * 136 - 6, c[3] * 76 - 6,
                        `border-radius: 4px; background-color: ${lit ? accent : 'rgba(236, 237, 240, 0.06)'}; ` +
                        `border: 1.5px solid ${lit ? accent : 'rgba(236, 237, 240, 0.22)'};`));
                });
                inside.add_child(card);
            });
            strip.add_child(inside);
            root.add_child(strip);
        }
        // the hint at the bottom left, its line in the accent color
        const hint = new St.BoxLayout({style: 'spacing: 8px; padding: 0 16px; height: 44px;', y_align: Clutter.ActorAlign.CENTER});
        if (!s.snap)
            hint.add_child(new St.Label({text: s.key, y_align: Clutter.ActorAlign.CENTER,
                style: 'font-family: monospace; font-size: 12px; color: #ecedf0; background-color: #232428; border-radius: 6px; padding: 3px 8px;'}));
        hint.add_child(new St.Label({text: s.snap ? 'Drag a window to the top of the screen, then onto a zone of a layout' : 'held, drop the window on a zone',
            y_align: Clutter.ActorAlign.CENTER, style: 'font-size: 14px; color: #ecedf0;'}));
        const toast = new St.BoxLayout({
            style: 'border-radius: 12px; background-color: rgba(26, 27, 30, 0.96); border: 1px solid rgba(236, 237, 240, 0.12);'});
        // GNOME 51 removed St.BoxLayout's vertical, its layout manager's orientation works on 46 to 51
        toast.layout_manager.orientation = Clutter.Orientation.VERTICAL;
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
    constructor(version, uuid, path) {
        this._version = version;
        this._saved = null;
        this._hooked = new Map();
        this._tray = new Tray(uuid);
        this._tile = new AwakeTile(GLib.build_filenamev([path, 'awake-symbolic.svg']));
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
        this._tile.destroy();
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
            } catch (e) {
                // Archtoys never gets the path of a failed one to delete it
                stream.close(null);
                Gio.File.new_for_path(path).delete(null);
                throw e;
            }
            stream.close(null);
            return new GLib.Variant('(s)', [path]);
        });
    }

    SetTrayAsync(params, invocation) {
        this._guard(params, invocation, ([icon, awake, screen]) => {
            this._tray.set(icon, awake, screen);
            this._tile.setAwake(awake);
            return null;
        });
    }

    SetZonesAsync(params, invocation) {
        this._guard(params, invocation, ([follow, arrows, mask, connectors]) => {
            this._zones.set(follow, arrows, mask, connectors);
            return null;
        });
    }

    SetZoneKeysAsync(params, invocation) {
        this._guard(params, invocation, ([numbers, cycle]) => {
            this._zones.setKeys(numbers, cycle);
            return null;
        });
    }

    ShowZonesAsync(params, invocation) {
        this._guard(params, invocation, ([json]) => {
            this._zones.show(json);
            return null;
        });
    }

    SetAwakeTileAsync(params, invocation) {
        this._guard(params, invocation, ([shown]) => {
            this._tile.setWanted(shown);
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
        this._helper = new Helper(this.metadata['version-name'] ?? '', this.uuid, this.path);
    }

    disable() {
        this._helper?.destroy();
        this._helper = null;
    }
}
