// CI only (never shipped): GNOME Shell's unsafe mode, so the end-to-end test
// can use org.gnome.Shell.Eval to find, move and close windows, the way it
// uses KWin scripts on KDE. A test session runs nothing else.
import GLib from 'gi://GLib';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

export default class ArchtoysCi extends Extension {
    enable() {
        global.context.unsafe_mode = true;
        // GNOME opens the overview when its startup is done. On a slow machine
        // that came after the test's own hide, and the clicks went to the
        // overview instead of Archtoys (v1.0.2): hidden again right then.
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
