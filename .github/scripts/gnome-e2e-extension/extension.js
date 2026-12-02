// CI only (never shipped): GNOME Shell's unsafe mode, so the end-to-end test
// can use org.gnome.Shell.Eval to find, move and close windows, the way it
// uses KWin scripts on KDE. A test session runs nothing else.
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

export default class ArchtoysCi extends Extension {
    enable() {
        global.context.unsafe_mode = true;
    }

    disable() {
        global.context.unsafe_mode = false;
    }
}
