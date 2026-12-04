//! Picking a color from the screen.
//!
//! * **X11**: live. We read only the few pixels under the cursor (`x11.rs`).
//! * **Wayland**: "freeze frame". We take one screenshot through the portal,
//!   show it fullscreen, and the user picks from it (`frozen.rs`, on the
//!   shared frozen screen in `freeze.rs`). If that is not possible we fall
//!   back to KDE's / the portal's own picker (`wayland.rs`).
//!
//! While hovering, the main window shows the hovered color. Esc (or right
//! click) puts back the color that was shown before picking started.

mod frozen;
pub(crate) mod page;
mod wayland;
mod x11;

use crate::color::Rgb;
use crate::config::HistoryStore;
use crate::diagnostics;
use crate::ui_state::{apply_selected_color, current_rgb, hide_window, show_window, update_ui_colors};
use crate::AppWindow;
use slint::ComponentHandle;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) static PICKER_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(crate) static PICKER_CANCELLED: AtomicBool = AtomicBool::new(false);
/// Captures leave the mouse pointer out (a setting, v0.9.4). Read off the UI thread.
pub(crate) static NO_CURSOR: AtomicBool = AtomicBool::new(true);

/// Where leaving the pointer out needs doing and can be done: KDE (Wayland)
/// with a packaged Archtoys, GNOME (Wayland) with the helper. X11 captures
/// never had it in them.
pub(crate) fn no_cursor_possible() -> bool {
    crate::kwin::capture_possible() || (on_wayland() && crate::gnome::active())
}

/// Half the magnifier size: 5 → an 11×11 pixel area around the cursor.
pub(crate) const MAGNIFIER_RADIUS: i32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerSource {
    Hotkey,
    Button,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PickerContext {
    source: PickerSource,
    was_visible_before_trigger: bool,
    /// Shown again if the user cancels.
    previous: Rgb,
    /// "Minimize on Pick" made the window transparent through KWin instead of
    /// hiding it (KDE Wayland), so it keeps its place.
    faded: bool,
    /// The color goes to the color editor's compare half, not the selected color.
    to_editor: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum PickOutcome {
    Picked(Rgb),
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionType {
    X11,
    Wayland,
    Unknown,
}

fn detect_session_type() -> SessionType {
    match std::env::var("XDG_SESSION_TYPE").unwrap_or_default().to_ascii_lowercase().as_str() {
        "x11" => SessionType::X11,
        "wayland" => SessionType::Wayland,
        _ => SessionType::Unknown,
    }
}

/// Starts picking. Call on the UI thread.
pub fn start_picker(ui: &AppWindow, history_store: HistoryStore, source: PickerSource) {
    if PICKER_ACTIVE.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return;
    }
    PICKER_CANCELLED.store(false, Ordering::SeqCst);

    let was_visible = ui.window().is_visible();
    // On KDE Wayland, fade the window out instead of hiding it: a hidden window
    // is destroyed there and comes back wherever the desktop puts it.
    let faded = ui.get_setting_minimize()
        && was_visible
        && crate::kwin::available()
        && crate::kwin::set_main_window_opacity(0.0)
            .map_err(|err| eprintln!("picker: couldn't fade the window ({err}), hiding it"))
            .is_ok();
    if ui.get_setting_minimize() && !faded {
        hide_window(ui);
    }

    let context = PickerContext {
        source,
        was_visible_before_trigger: was_visible,
        previous: current_rgb(ui),
        faded,
        to_editor: crate::editor::begin_pick(ui),
    };
    let ui_weak = ui.as_weak();
    // Give the compositor a moment to remove our window before a screenshot.
    let hid_window = was_visible && ui.get_setting_minimize();

    // ARCHTOYS_PICKER=freeze uses the freeze frame on X11 too (for testing);
    // ARCHTOYS_PICKER=system uses the desktop's own picker on Wayland.
    let mode = std::env::var("ARCHTOYS_PICKER").unwrap_or_default().to_ascii_lowercase();
    let force_freeze = mode == "freeze";
    let force_system = mode == "system";

    match detect_session_type() {
        SessionType::Wayland if force_system => wayland::start_system(ui_weak, history_store, context),
        SessionType::Wayland => {
            diagnostics::set_picker("freeze frame (Wayland)");
            wayland::start(ui_weak, history_store, context, hid_window)
        }
        SessionType::X11 | SessionType::Unknown if force_freeze => {
            diagnostics::set_picker("freeze frame (X11)");
            x11::start_freeze(ui_weak, history_store, context, hid_window)
        }
        SessionType::X11 | SessionType::Unknown => {
            diagnostics::set_picker("live (X11)");
            x11::start(ui_weak, history_store, context)
        }
    }
}

/// On Wayland (else X11, or unknown: treated as X11).
pub(crate) fn on_wayland() -> bool {
    detect_session_type() == SessionType::Wayland
}

/// One screenshot of every monitor, for the frozen screen (Text Extractor's
/// capture). Blocking: call it off the UI thread.
pub(crate) fn take_screenshot(wayland: bool) -> Result<crate::freeze::Screenshot, String> {
    if wayland {
        wayland::screenshot()
    } else {
        x11::capture_screen_to_png().and_then(|path| crate::freeze::load_png(&path))
    }
}

/// Cancels the current pick (Esc pressed in the main window).
pub fn cancel_picker() {
    PICKER_CANCELLED.store(true, Ordering::SeqCst); // X11 live picker
    crate::freeze::cancel_active(); // freeze frame
}

/// Arrow keys in the main window during a freeze-frame pick: moves the pick
/// point by one pixel. (The X11 live picker gets its keys from the X server.)
pub fn nudge_picker(dx: i32, dy: i32) {
    crate::freeze::nudge_active(dx, dy);
}

/// Enter in the main window during a freeze-frame pick: picks the point.
pub fn pick_point() {
    crate::freeze::enter_active();
}

/// The value next to the pick cursor: the first format, without its wrapper.
pub(crate) fn preview_text(rgb: Rgb) -> slint::SharedString {
    crate::color::format_bare(crate::ui_state::formats().auto_copy_field(), rgb).into()
}

/// Live preview while hovering: swatch, shades and all four values.
pub(crate) fn show_hover(ui: &AppWindow, rgb: Rgb) {
    if !crate::editor::preview_pick(ui, rgb) {
        update_ui_colors(ui, rgb);
    }
}

/// Ends picking. Safe to call from any thread.
pub(crate) fn finish_picker(ui_weak: slint::Weak<AppWindow>, history_store: HistoryStore, context: PickerContext, outcome: PickOutcome) {
    let result = slint::invoke_from_event_loop(move || {
        x11::release_windows();
        crate::freeze::release_window();
        if let Some(ui) = ui_weak.upgrade() {
            frozen::end_main_window_raise(&ui);
            let selected = match outcome {
                PickOutcome::Picked(rgb) if context.to_editor => {
                    crate::editor::end_pick(&ui, Some(rgb));
                    true
                }
                PickOutcome::Picked(rgb) => {
                    apply_selected_color(&ui, &history_store, rgb);
                    crate::editor::settle(&ui, rgb);
                    true
                }
                PickOutcome::Cancelled if context.to_editor => {
                    crate::editor::end_pick(&ui, None);
                    false
                }
                PickOutcome::Cancelled => {
                    update_ui_colors(&ui, context.previous);
                    false
                }
            };

            let stealth =
                selected && context.source == PickerSource::Hotkey && !context.was_visible_before_trigger && ui.get_setting_autocopy();

            if context.faded {
                if let Err(err) = crate::kwin::set_main_window_opacity(1.0) {
                    eprintln!("picker: couldn't fade the window back in ({err})");
                }
            } else if ui.get_setting_minimize() && !stealth {
                show_window(&ui);
            }
        }

        PICKER_ACTIVE.store(false, Ordering::SeqCst);
        // the freeze frame's screenshot and windows are gone by then
        slint::Timer::single_shot(std::time::Duration::from_millis(500), crate::ui_state::return_free_memory);
    });
    if let Err(err) = result {
        eprintln!("finish_picker: invoke_from_event_loop error: {err:?}");
        PICKER_ACTIVE.store(false, Ordering::SeqCst);
    }
}

/// Copies an `(2r+1)²` area centred on (cx, cy) out of an RGBA image, as RGBA.
/// Pixels outside the image are black.
pub(crate) fn crop_rgba(rgba: &[u8], width: u32, height: u32, cx: i32, cy: i32, radius: i32) -> Vec<u8> {
    let size = (2 * radius + 1) as usize;
    let mut out = vec![0u8; size * size * 4];
    for dy in 0..size as i32 {
        for dx in 0..size as i32 {
            let x = cx.saturating_sub(radius).saturating_add(dx);
            let y = cy.saturating_sub(radius).saturating_add(dy);
            let o = (dy as usize * size + dx as usize) * 4;
            if x >= 0 && y >= 0 && (x as u32) < width && (y as u32) < height {
                let i = (y as usize * width as usize + x as usize) * 4;
                out[o..o + 3].copy_from_slice(&rgba[i..i + 3]);
            }
            out[o + 3] = 255;
        }
    }
    out
}

/// The center pixel of a square RGBA area made by `crop_rgba`.
pub(crate) fn center_rgb(area: &[u8], radius: i32) -> Rgb {
    let size = (2 * radius + 1) as usize;
    let i = (radius as usize * size + radius as usize) * 4;
    (area[i], area[i + 1], area[i + 2])
}

/// How much the magnifier enlarges: each pixel a block this many pixels wide
/// (10: 110 px for 11 pixels). The scroll wheel changes it while picking,
/// the middle button sets it back (v1.0.0); the preview stays between 66
/// and 220 px. Remembered in config.json (picker_zoom).
pub(crate) const MAGNIFIER_ZOOM: i32 = 16;
pub(crate) const ZOOM_MIN: i32 = 6;
pub(crate) const ZOOM_MAX: i32 = 24;
pub(crate) const ZOOM_STEP: i32 = 2;
static ZOOM: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(MAGNIFIER_ZOOM);

pub(crate) fn zoom() -> i32 {
    ZOOM.load(Ordering::Relaxed)
}

/// Sets the zoom (kept within its limits); 0 sets it back to the default.
pub(crate) fn set_zoom(zoom: i32) {
    let z = if zoom == 0 { MAGNIFIER_ZOOM } else { zoom.clamp(ZOOM_MIN, ZOOM_MAX) };
    ZOOM.store(z, Ordering::Relaxed);
}

/// The wheel: up (+1) enlarges, down (-1) shrinks, one step at a time.
pub(crate) fn step_zoom(direction: i32) {
    set_zoom(zoom() + direction.signum() * ZOOM_STEP);
}

/// The area already enlarged, each pixel a whole block: Slint's own scaling
/// of a tiny image drifts (its blocks came out 11, 10, ... 7 wide), which put
/// the marker 2 px off the pixel it picks.
pub(crate) fn magnifier_image(area: &[u8], radius: i32) -> slint::Image {
    magnifier_image_at(area, radius, zoom() as usize)
}

fn magnifier_image_at(area: &[u8], radius: i32, zoom: usize) -> slint::Image {
    let size = (2 * radius + 1) as usize;
    let big = size * zoom;
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(big as u32, big as u32);
    for (i, px) in buffer.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i % big) / zoom, (i / big) / zoom);
        let k = (y * size + x) * 4;
        *px = slint::Rgba8Pixel { r: area[k], g: area[k + 1], b: area[k + 2], a: area[k + 3] };
    }
    slint::Image::from_rgba8(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_fills_outside_with_black_and_finds_center() {
        // 2x1 image: red, green
        let img = [255, 0, 0, 255, 0, 255, 0, 255];
        let area = crop_rgba(&img, 2, 1, 1, 0, 1);
        assert_eq!(area.len(), 3 * 3 * 4);
        assert_eq!(center_rgb(&area, 1), (0, 255, 0));
        // left neighbour of the center is red, top row is outside → black
        assert_eq!(&area[12..16], &[255, 0, 0, 255]);
        assert_eq!(&area[0..4], &[0, 0, 0, 255]);
    }

    #[test]
    fn the_zoom_stays_within_its_limits_and_resets() {
        set_zoom(10);
        step_zoom(1);
        assert_eq!(zoom(), 12);
        for _ in 0..20 {
            step_zoom(1);
        }
        assert_eq!(zoom(), ZOOM_MAX);
        for _ in 0..20 {
            step_zoom(-1);
        }
        assert_eq!(zoom(), ZOOM_MIN);
        set_zoom(0);
        assert_eq!(zoom(), MAGNIFIER_ZOOM);
        set_zoom(99);
        assert_eq!(zoom(), ZOOM_MAX);
        set_zoom(MAGNIFIER_ZOOM);
        // bigger blocks, a bigger preview: 11 pixels at 14 px is 154 px
        let area = vec![80u8; 11 * 11 * 4];
        assert_eq!(magnifier_image_at(&area, 5, 14).size().width, 154);
    }

    #[test]
    fn the_magnifier_is_whole_blocks() {
        // 3x3: the center pixel white, the rest gray
        let mut area = vec![80u8; 3 * 3 * 4];
        area[16..20].copy_from_slice(&[255, 255, 255, 255]);
        let img = magnifier_image_at(&area, 1, 10);
        let buf = img.to_rgba8().unwrap();
        assert_eq!((buf.width(), buf.height()), (30, 30));
        let at = |x: usize, y: usize| buf.as_slice()[y * 30 + x].r;
        // the center block is exactly x 10..19, y 10..19
        assert_eq!((at(9, 15), at(10, 15), at(19, 15), at(20, 15)), (80, 255, 255, 80));
        assert_eq!((at(15, 9), at(15, 10), at(15, 19), at(15, 20)), (80, 255, 255, 80));
    }
}

#[cfg(test)]
mod hunt_tests {
    #[test]
    fn the_magnifier_survives_any_point() {
        let mut rng = crate::hunt::Rng::new(3);
        for (w, h) in [(1u32, 1u32), (2, 3), (40, 40)] {
            let rgba = rng.bytes((w * h * 4) as usize);
            for (x, y) in [(0, 0), (-100, -100), (i32::MAX, i32::MAX), (w as i32, h as i32)] {
                for radius in [0, 1, 7, 60] {
                    let area = super::crop_rgba(&rgba, w, h, x, y, radius);
                    let _ = super::center_rgb(&area, radius);
                }
            }
        }
    }
}
