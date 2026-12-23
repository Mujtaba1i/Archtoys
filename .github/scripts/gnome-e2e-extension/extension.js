// CI only, never shipped: unsafe mode so the e2e test can drive windows with org.gnome.Shell.Eval.
import GLib from 'gi://GLib';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

export default class ArchtoysCi extends Extension {
    enable() {
        global.context.unsafe_mode = true;
        // the overview opens at startup's end, on a slow machine after the test's own hide: hide it again
        if (Main.layoutManager._startingUp) {
            this._startup = Main.layoutManager.connect('startup-complete', () => {
                GLib.idle_add(GLib.PRIORITY_DEFAULT, () => {
                    Main.overview.hide();
                    return GLib.SOURCE_REMOVE;
                });
            });
        }
    }

    disable() {
        if (this._startup)
            Main.layoutManager.disconnect(this._startup);
        this._startup = null;
        global.context.unsafe_mode = false;
    }
}
