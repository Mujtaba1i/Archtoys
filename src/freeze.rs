//! The frozen screen: one screenshot shown fullscreen in our own windows, one per monitor, as only
//! our own window may read the mouse on Wayland. Lays the windows out and tells the toy (`Toy`).
//! Monitor position from winit, size from its fullscreen window. If it doesn't add up, the fallback runs.

use crate::{AppWindow, FreezePickerWindow};
use slint::winit_030::winit::monitor::MonitorHandle;
use slint::winit_030::winit::window::{Fullscreen, WindowAttributes};
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, SharedPixelBuffer};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::{Rc, Weak};
use std::time::Duration;

pub(crate) struct Screenshot {
    pub(crate) rgba: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// A monitor's place in the desktop layout, in the layout's own units:
/// logical pixels on Wayland, physical pixels on X11.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

impl Rect {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// Where the screenshot sits: the layout point (x, y) is its top-left pixel,
/// and one layout unit is (sx, sy) screenshot pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    x: f32,
    y: f32,
    sx: f32,
    sy: f32,
}

/// The screenshot covers the monitors' bounding box, scaled the same way
/// across and down (within 3%). None if it doesn't (e.g. a monitor is missing).
fn fit(rects: &[Rect], img_w: u32, img_h: u32) -> Option<Fit> {
    let x0 = rects.iter().map(|r| r.x).fold(f32::INFINITY, f32::min);
    let y0 = rects.iter().map(|r| r.y).fold(f32::INFINITY, f32::min);
    let x1 = rects.iter().map(|r| r.x + r.w).fold(f32::NEG_INFINITY, f32::max);
    let y1 = rects.iter().map(|r| r.y + r.h).fold(f32::NEG_INFINITY, f32::max);
    let (w, h) = (x1 - x0, y1 - y0);
    if rects.is_empty() || !(w >= 2.0 && h >= 2.0) || img_w == 0 || img_h == 0 {
        return None;
    }
    let (sx, sy) = (img_w as f32 / w, img_h as f32 / h);
    ((sx - sy).abs() / sx < 0.03).then_some(Fit { x: x0, y: y0, sx, sy })
}

/// One monitor: its window, its place, layout units per logical pixel of the
/// window, its window scale, and how many screenshot pixels one of its screen pixels is (`step`;
/// not a whole number when the monitors have different scales).
pub(crate) struct Screen {
    pub(crate) rect: Rect,
    pub(crate) unit: f32,
    /// the window's scale factor (1.0 at 100 %, 1.25 at 125 %)
    pub(crate) scale: f32,
    pub(crate) step: f32,
}

pub(crate) struct Layout {
    fit: Fit,
    pub(crate) screens: Vec<Screen>,
    /// the highest window scale: a monitor below it has more screenshot pixels than its screen
    pub(crate) top_scale: f32,
}

impl Layout {
    fn new(mut fit: Fit, rects: &[Rect], units: &[f32], scales: &[f32]) -> Self {
        // the screenshot is whole pixels: a layout 5054.69 wide at 200 % gives 10109, not 10109.4,
        // and 10109 / 5054.69 = 1.99992 moved picks a pixel. Within 2 pixels of the top monitor's
        // own scale, it's that scale, and the fraction falls off the far edge (v1.3.6)
        if let Some(top) = (0..scales.len().min(units.len())).max_by(|&a, &b| scales[a].total_cmp(&scales[b])) {
            let own = scales[top] / units[top].max(0.01);
            let x0 = rects.iter().map(|r| r.x).fold(f32::INFINITY, f32::min);
            let y0 = rects.iter().map(|r| r.y).fold(f32::INFINITY, f32::min);
            let x1 = rects.iter().map(|r| r.x + r.w).fold(f32::NEG_INFINITY, f32::max);
            let y1 = rects.iter().map(|r| r.y + r.h).fold(f32::NEG_INFINITY, f32::max);
            if ((fit.sx - own) * (x1 - x0)).abs() <= 2.0 {
                fit.sx = own;
            }
            if ((fit.sy - own) * (y1 - y0)).abs() <= 2.0 {
                fit.sy = own;
            }
        }
        let screens = rects
            .iter()
            .zip(units)
            .zip(scales)
            .map(|((&rect, &unit), &scale)| Screen {
                rect,
                unit,
                scale,
                // step is a ratio, not a count: a monitor at 1.0 beside one at 1.225 has 1.225
                // screenshot pixels per screen pixel. Rounding it to 1 made every size measured
                // on it 22.5 % too big.
                step: (fit.sx * unit / scale.max(0.1)).max(0.01),
            })
            .collect();
        let top_scale = scales.iter().copied().fold(0.0f32, f32::max);
        Self { fit, screens, top_scale }
    }

    /// A point in monitor `i`'s window (logical pixels) → screenshot pixel for the pointer. On
    /// a monitor below the top scale that is the shared pixel in the middle of its own pixel
    /// (see `shared_pixel`), clamped to monitor `i`; a rectangle's corner can lie past its edge
    /// and uses `corner`.
    pub(crate) fn pixel(&self, i: usize, x: f32, y: f32, img_w: u32, img_h: u32) -> (i32, i32) {
        let s = &self.screens[i];
        if s.scale < self.top_scale {
            // This monitor has more screenshot pixels than its screen has: rounding the shared
            // position down and up again picks the pixel left of or above the pointer's (one
            // shared pixel can hold parts of two screen pixels). Its own pixel first, then the
            // shared pixel whose middle is in it.
            let (nx, ny) = self.native_pixel(i, x, y);
            let (ix, iy) = self.shared_pixel(i, nx, ny);
            return (ix.clamp(0, img_w as i32 - 1), iy.clamp(0, img_h as i32 - 1));
        }
        // a corner may lie past the monitor, the pointer may not: only the shared pixels whose
        // middle is on it. Where it starts inside one (4096 x 5/3 = 6826.67) that one's middle is
        // on the neighbour, at 2726.5 the first one's middle is on its edge and it is its own (v1.3.6)
        let (ix, iy) = self.corner(i, x, y, img_w, img_h);
        let (l, t, r, b) = self.bounds(i, img_w, img_h);
        (ix.clamp(l, r), iy.clamp(t, b))
    }

    /// A rectangle's corner at a point in monitor `i`'s window (logical pixels): the shared
    /// screenshot pixel there, clamped only to the screenshot - a corner may lie on or past the
    /// monitor's edge, on the monitor beside it. Up to the screenshot's width and height: a
    /// box's right and bottom corners are exclusive, or a box at the far edge loses a column
    /// (CodeRabbit, PR #95).
    pub(crate) fn corner(&self, i: usize, x: f32, y: f32, img_w: u32, img_h: u32) -> (i32, i32) {
        let s = &self.screens[i];
        let gx = s.rect.x + x * s.unit;
        let gy = s.rect.y + y * s.unit;
        let ix = ((gx - self.fit.x) * self.fit.sx).floor() as i32;
        let iy = ((gy - self.fit.y) * self.fit.sy).floor() as i32;
        (ix.clamp(0, img_w as i32), iy.clamp(0, img_h as i32))
    }

    /// Monitor `i`'s top-left in the shared screenshot, not rounded: where its own pixels start.
    fn origin(&self, i: usize) -> (f32, f32) {
        let s = &self.screens[i];
        ((s.rect.x - self.fit.x) * self.fit.sx, (s.rect.y - self.fit.y) * self.fit.sy)
    }

    /// The monitor's own pixel at a point in its window (logical pixels).
    pub(crate) fn native_pixel(&self, i: usize, x: f32, y: f32) -> (i32, i32) {
        let s = &self.screens[i];
        let (w, h) = self.pixels(i);
        let nx = (x * s.scale).floor() as i32;
        let ny = (y * s.scale).floor() as i32;
        (nx.clamp(0, w as i32 - 1), ny.clamp(0, h as i32 - 1))
    }

    /// The shared screenshot pixel whose middle is in one of monitor `i`'s own pixels. With
    /// `at`, which also goes by the shared pixel's middle, the two round-trip at any fractional
    /// step (ceil(n * step) / step can come out a hair under n in f32, and pick the column left).
    pub(crate) fn shared_pixel(&self, i: usize, nx: i32, ny: i32) -> (i32, i32) {
        let s = &self.screens[i];
        let (ox, oy) = self.origin(i);
        // ties and f32: see to_shared
        (to_shared(ox, s.step, nx), to_shared(oy, s.step, ny))
    }

    /// Where monitor `i`'s own pixel (nx, ny) starts in the shared screenshot (no rounding).
    pub(crate) fn native_to_shared(&self, i: usize, nx: i32, ny: i32) -> (f32, f32) {
        let s = &self.screens[i];
        let (ox, oy) = self.origin(i);
        (ox + nx as f32 * s.step, oy + ny as f32 * s.step)
    }

    /// The monitor's own pixels under a rectangle in its window (logical pixels): its left and
    /// top pixel, and its right and bottom edge (exclusive, may be its width or height). None
    /// when the rectangle isn't all on this monitor: the Text Extractor's arrow keys can move it
    /// over to the next one, and that part is only in the shared screenshot.
    pub(crate) fn native_rect(&self, i: usize, x: f32, y: f32, w: f32, h: f32) -> Option<(i32, i32, i32, i32)> {
        let s = &self.screens[i];
        let (sw, sh) = self.pixels(i);
        let (lw, lh) = (s.rect.w / s.unit, s.rect.h / s.unit);
        if x < 0.0 || y < 0.0 || x + w > lw + 0.01 || y + h > lh + 0.01 {
            return None;
        }
        let x0 = (x * s.scale).floor() as i32;
        let y0 = (y * s.scale).floor() as i32;
        let x1 = (((x + w) * s.scale).ceil() as i32).min(sw as i32);
        let y1 = (((y + h) * s.scale).ceil() as i32).min(sh as i32);
        (x0 >= 0 && y0 >= 0 && x0 < sw as i32 && y0 < sh as i32 && x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
    }

    /// Monitor `i`'s size in its own screen pixels, at any scaling: its logical size times its
    /// scale, what CaptureScreen gives. Not from the shared screenshot's ratios: its height
    /// rounds on its own and can come out a row taller, and then the monitor's own screenshot
    /// wouldn't match (CodeRabbit, PR #95).
    pub(crate) fn pixels(&self, i: usize) -> (u32, u32) {
        let s = &self.screens[i];
        let px = |len: f32| (len / s.unit * s.scale).round().max(0.0) as u32;
        (px(s.rect.w), px(s.rect.h))
    }

    /// A screenshot pixel → monitor `i`'s own pixel (its screen pixels), by where the shared
    /// pixel's middle is: the screenshot can have more pixels than the screen when this
    /// monitor's scale is below the highest one. `shared_pixel` picks the shared pixels this
    /// gives back exactly.
    pub(crate) fn at(&self, i: usize, ix: i32, iy: i32) -> (i32, i32) {
        let s = &self.screens[i];
        let (w, h) = self.pixels(i);
        let (ox, oy) = self.origin(i);
        // the own pixel `shared_pixel` sends to this shared pixel, when one near does: the two
        // always agree, whatever f32 does at 236.00001 (CodeRabbit, PR #100)
        let own = |p: i32, o: f32, size: u32| {
            let n = ((p as f32 + 0.5 - o) / s.step).floor() as i32;
            let n = [n, n - 1, n + 1].into_iter().find(|&c| to_shared(o, s.step, c) == p).unwrap_or(n);
            n.clamp(0, (size as i32 - 1).max(0))
        };
        (own(ix, ox, w), own(iy, oy, h))
    }

    /// Monitor `i`'s part of the screenshot: (left, top, right, bottom), inclusive: the shared
    /// pixels whose middle is on it (a little room for f32). The pointer, the frozen picture and
    /// the ruler all use this one: at a start of 2726.5 the first row is 2726, at 6826.67 it's
    /// 6827, not the neighbour's (v1.3.6, CodeRabbit on PR #100)
    pub(crate) fn bounds(&self, i: usize, img_w: u32, img_h: u32) -> (i32, i32, i32, i32) {
        let s = &self.screens[i];
        let span = |from: f32, len: f32, k: f32, size: u32| {
            let (a, b) = (from * k, (from + len) * k);
            let hi = ((b - 0.501).ceil() as i32 - 1).min(size as i32 - 1).max(0);
            (((a - 0.501).ceil() as i32).max(0).min(hi), hi)
        };
        let (l, r) = span(s.rect.x - self.fit.x, s.rect.w, self.fit.sx, img_w);
        let (t, b) = span(s.rect.y - self.fit.y, s.rect.h, self.fit.sy, img_h);
        (l, t, r, b)
    }

    /// Whether shared pixel (ix, iy) is one of monitor `i`'s, by `bounds` (no image edge here)
    fn owns(&self, i: usize, ix: i32, iy: i32) -> bool {
        let (l, t, r, b) = self.bounds(i, i32::MAX as u32, i32::MAX as u32);
        (l..=r).contains(&ix) && (t..=b).contains(&iy)
    }

    /// Screenshot pixel → (monitor, logical point in its window). None in a
    /// gap between monitors of different sizes.
    pub(crate) fn place(&self, ix: i32, iy: i32) -> Option<(usize, f32, f32)> {
        let gx = self.fit.x + (ix as f32 + 0.5) / self.fit.sx;
        let gy = self.fit.y + (iy as f32 + 0.5) / self.fit.sy;
        // a pixel's middle a hair outside in f32 (107.5 % at y 100: 99.999992) is still its
        // monitor's, as `bounds` says (CodeRabbit, PR #100)
        let i = (self.screens.iter().position(|s| s.rect.contains(gx, gy)))
            .or_else(|| (0..self.screens.len()).find(|&i| self.owns(i, ix, iy)))?;
        let s = &self.screens[i];
        Some((i, (gx - s.rect.x) / s.unit, (gy - s.rect.y) / s.unit))
    }

    /// Screenshot pixel → a point in monitor `i`'s window, even outside it
    /// (a word box that crosses the monitor's edge).
    pub(crate) fn to_window(&self, i: usize, ix: f32, iy: f32) -> (f32, f32) {
        let s = &self.screens[i];
        let gx = self.fit.x + ix / self.fit.sx;
        let gy = self.fit.y + iy / self.fit.sy;
        ((gx - s.rect.x) / s.unit, (gy - s.rect.y) / s.unit)
    }

    /// The pixel one screen pixel away in the direction (dx, dy), or None at
    /// the outer edge of the desktop.
    pub(crate) fn nudge(&self, (ix, iy): (i32, i32), dx: i32, dy: i32, img_w: u32, img_h: u32) -> Option<(i32, i32)> {
        let (i, _, _) = self.place(ix, iy)?;
        let (w, h) = self.pixels(i);
        // one of the monitor's own pixels over: a rounded share of the step can land on the same
        // pixel again or skip one when the step isn't a whole number
        let (px, py) = self.at(i, ix, iy);
        let (ax, ay) = (px + dx, py + dy);
        if ax >= 0 && ay >= 0 && ax < w as i32 && ay < h as i32 {
            let (nx, ny) = self.shared_pixel(i, ax, ay);
            // only the axis that moves: the other one stays on its shared pixel, or a monitor
            // crossing there and back would drift a row (CodeRabbit, PR #95)
            let (nx, ny) = (if dx == 0 { ix } else { nx }, if dy == 0 { iy } else { ny });
            return self.place(nx, ny).map(|_| (nx, ny));
        }
        // Off this monitor: no step arithmetic here - a point sits in the middle of its own
        // pixel, so the step rounded would reach this monitor again or skip the first pixel of
        // the next one. Walk the screenshot in that direction to the first pixel on another
        // monitor; a real gap or the desktop's edge stops it. A sliver under 2 logical pixels
        // doesn't: KWin puts monitors on whole pixels, so 137.5 % leaves one (v1.3.6)
        let sliver = (2.0 * self.fit.sx.max(self.fit.sy)).ceil() as i32;
        let mut empty = 0;
        let (sx, sy) = (dx.signum(), dy.signum());
        // the own pixels moved before the edge (Shift+Arrow moves 10): they count too
        let before = |d: i32, p: i32, size: u32| match d.signum() {
            1 => size as i32 - 1 - p,
            -1 => p,
            _ => 0,
        };
        let (bx, by) = (before(dx, px, w), before(dy, py, h));
        let (mut nx, mut ny) = (ix, iy);
        loop {
            nx += sx;
            ny += sy;
            if nx < 0 || ny < 0 || nx >= img_w as i32 || ny >= img_h as i32 {
                return None;
            }
            match self.place(nx, ny) {
                None => {
                    empty += 1;
                    if empty > sliver {
                        return None;
                    }
                }
                Some((j, _, _)) if j != i => {
                    // up to the edge and one more onto this monitor: whatever the step has
                    // left goes in the next monitor's own pixels
                    let (rx, ry) = (dx - sx * (bx + 1), dy - sy * (by + 1));
                    if rx != 0 || ry != 0 {
                        return self.nudge((nx, ny), rx, ry, img_w, img_h);
                    }
                    // that own pixel's own shared pixel (the one `shared_pixel` picks), on the axis
                    // that moved: the first raw one can be another, so Right then Left came back to
                    // the same own pixel but another shared pixel, maybe another color (v1.3.6)
                    let (ox, oy) = self.at(j, nx, ny);
                    let (cx, cy) = self.shared_pixel(j, ox, oy);
                    let c = (if dx != 0 { cx } else { nx }, if dy != 0 { cy } else { ny });
                    return Some(if self.place(c.0, c.1).is_some_and(|p| p.0 == j) { c } else { (nx, ny) });
                }
                Some(_) => empty = 0,
            }
        }
    }
}

/// Each window only sends what its overlay uses. A toy ends the frozen screen itself
/// (`Session::end`), but Esc, a right click or a closed window end it through `cancelled`.
pub(crate) trait Toy {
    /// Picks which overlay window `i` shows.
    fn window_created(&self, _window: &FreezePickerWindow, _i: usize) {}
    /// Once per event-loop turn, and once laid out if the mouse was already over a window.
    fn pointer(&self, _s: &Rc<Session>, _point: (i32, i32)) {}
    /// A click in window `i` (logical pixels).
    fn click(&self, _s: &Rc<Session>, _i: usize, _x: f32, _y: f32) {}
    /// An arrow key: one screen pixel that way.
    fn nudge(&self, _s: &Rc<Session>, _dx: i32, _dy: i32) {}
    fn enter(&self, _s: &Rc<Session>) {}
    /// Text Extractor: a new selection started, or the old one moved.
    fn region_started(&self, _s: &Rc<Session>) {}
    fn region_done(&self, _s: &Rc<Session>, _i: usize, _x: f32, _y: f32, _w: f32, _h: f32) {}
    /// Text Extractor: a toolbar button ("copy", "line", "open").
    fn tool(&self, _s: &Rc<Session>, _action: &str) {}
    /// Esc, a right click or a closed window ended it (exactly once).
    fn cancelled(&self, s: &Rc<Session>);
    /// The windows are gone and the fallback runs next: undo what the toy changed.
    fn gave_up(&self, _s: &Rc<Session>) {}
    /// The windows have been up for 150 ms and it hasn't ended.
    fn shown(&self, _s: &Rc<Session>) {}
    /// QRunner reads the codes on this frozen screen: the pill's title and hint, and
    /// whether the highlights fade (from another toy) or stay (QRunner's own scan).
    fn reads_codes(&self) -> Option<(&'static str, &'static str, bool)> {
        None
    }
}

/// A monitor's own screenshot: its screen's pixels, not the shared screenshot's resampled ones.
pub(crate) struct Native {
    pub(crate) shot: Screenshot,
}

/// The desktop as the frozen screen gets it: the shared screenshot of every monitor, and on KDE
/// Plasma each monitor's own screenshot too (by KWin's output name), taken while the desktop was
/// still uncovered - before the frozen screen's windows go up, so they are the same moment and
/// the caller's own windows are in both (issue #54).
pub(crate) struct Captured {
    pub(crate) shot: Screenshot,
    pub(crate) screens: Vec<(String, Screenshot)>,
}

impl Captured {
    /// The shared screenshot only: no monitor has its own (X11, GNOME, the portal).
    pub(crate) fn whole(shot: Screenshot) -> Self {
        Self { shot, screens: Vec::new() }
    }
}

pub(crate) struct Session {
    /// tells a late answer (QRunner's scan) from an older frozen screen
    pub(crate) serial: u64,
    pub(crate) shot: Screenshot,
    image: slint::Image,
    pub(crate) ui_weak: slint::Weak<AppWindow>,
    toy: Rc<dyn Toy>,
    /// Each window's monitor (None: just one window).
    pub(crate) windows: RefCell<Vec<(FreezePickerWindow, Option<MonitorHandle>)>>,
    pub(crate) layout: RefCell<Option<Layout>>,
    /// Each monitor's own screenshot where the shared one has more pixels than its screen
    /// (a lower scale than the highest one): set once the monitors are laid out.
    pub(crate) native: RefCell<Vec<Option<Native>>>,
    /// KWin's own screenshot of each output, by output name, taken with the shared screenshot.
    screens: RefCell<Vec<(String, Screenshot)>>,
    /// The newest mouse position, not handled yet.
    latest: Cell<Option<(usize, f32, f32)>>,
    /// the last pointer place used: the same one again isn't a move
    moved: Cell<Option<(usize, f32, f32)>>,
    /// The desktop reports the mouse before the layout: shown once laid out, so the magnifier is there at once.
    early: Cell<Option<(usize, f32, f32)>>,
    done: Cell<bool>,
    fallback: RefCell<Option<Box<dyn FnOnce()>>>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Rc<Session>>> = const { RefCell::new(None) };
}

/// UI thread only.
pub(crate) fn active() -> Option<Rc<Session>> {
    ACTIVE.with(|a| a.borrow().clone())
}

/// UI thread only.
pub(crate) fn cancel_active() {
    if let Some(session) = active() {
        session.cancel();
    }
}

/// Arrow keys pressed in the main window. UI thread only.
pub(crate) fn nudge_active(dx: i32, dy: i32) {
    if let Some(session) = active() {
        session.toy.clone().nudge(&session, dx, dy);
    }
}

/// Enter pressed in the main window. UI thread only.
pub(crate) fn enter_active() {
    if let Some(session) = active() {
        session.toy.clone().enter(&session);
    }
}

/// Drops the windows and the screenshot. UI thread only.
pub(crate) fn release_window() {
    if let Some(session) = ACTIVE.with(|a| a.borrow_mut().take()) {
        session.hide_all();
    }
}

/// A toy that reads the screen (Screen Ruler) moves the main window aside first:
/// see-through on KDE (it keeps its place), else hidden.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Aside {
    hidden: bool,
    faded: bool,
}

/// Also returns whether it was on screen (then the desktop needs a moment before the screenshot).
/// UI thread only.
pub(crate) fn step_aside(ui: &AppWindow) -> (Aside, bool) {
    let visible = ui.window().is_visible() && !ui.window().is_minimized();
    let faded = visible
        && crate::kwin::available()
        && crate::kwin::set_main_window_opacity(0.0)
            .map_err(|err| eprintln!("frozen screen: couldn't fade the window ({err}), hiding it"))
            .is_ok();
    if visible && !faded {
        crate::ui_state::hide_window(ui);
    }
    (Aside { hidden: visible && !faded, faded }, visible)
}

/// Ends the frozen screen and brings the main window back. Safe from any thread.
pub(crate) fn come_back(ui_weak: slint::Weak<AppWindow>, aside: Aside) {
    let result = slint::invoke_from_event_loop(move || {
        release_window();
        if aside.faded {
            if let Err(err) = crate::kwin::set_main_window_opacity(1.0) {
                eprintln!("frozen screen: couldn't bring the window back ({err})");
            }
        } else if aside.hidden {
            if let Some(ui) = ui_weak.upgrade() {
                crate::ui_state::show_window(&ui);
            }
        }
        crate::picker::PICKER_ACTIVE.store(false, std::sync::atomic::Ordering::SeqCst);
        slint::Timer::single_shot(Duration::from_millis(500), crate::ui_state::return_free_memory);
    });
    if result.is_err() {
        crate::picker::PICKER_ACTIVE.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Own pixel `n` of a monitor starting at shared `o`, `step` shared pixels each → the shared pixel
/// whose middle is in it. One shared pixel each and a start on half of one (1558 x 1.75 = 2726.5,
/// or 107.500008 in f32): each own pixel's middle is on a line between two, so the one before,
/// whose middle is inside: the start's pixel + n, the same for every row, not a float test per
/// row (v1.3.6, CodeRabbit on PR #100)
fn to_shared(o: f32, step: f32, n: i32) -> i32 {
    if (step - 1.0).abs() < 1e-4 && (o - o.floor() - 0.5).abs() < 1e-3 {
        o.floor() as i32 + n
    } else {
        (o + (n as f32 + 0.5) * step).floor() as i32
    }
}

/// A fullscreen window's length (logical) → the monitor's, when the window is within 2 screen
/// pixels of one of its sides: KWin gives windows whole logical sizes, so at 137.5 % a 1080 pixel
/// monitor gets a 1079 pixel window, and the last column would be left off the layout (v1.3.6).
/// Either side: a rotated monitor may report its mode unturned.
fn own_length(len: f32, scale: f32, sides: [u32; 2]) -> f32 {
    let px = len * scale;
    sides.iter().map(|&s| s as f32).find(|s| (px - s).abs() <= 2.0).map_or(len, |s| s / scale)
}

/// Deletes the file right away.
pub(crate) fn load_png(path: &Path) -> Result<Screenshot, String> {
    let loaded = image::open(path);
    if let Err(err) = std::fs::remove_file(path) {
        eprintln!("freeze picker: could not delete {}: {err}", path.display());
    }
    let img = loaded.map_err(|err| format!("reading screenshot {}: {err}", path.display()))?.into_rgba8();
    let (width, height) = img.dimensions();
    Ok(Screenshot { rgba: img.into_raw(), width, height })
}

/// A pixel of a screenshot, clamped to its edges.
fn shared_px(shot: &Screenshot, ix: i32, iy: i32) -> [u8; 4] {
    if shot.width == 0 || shot.height == 0 {
        return [0, 0, 0, 255];
    }
    let x = ix.clamp(0, shot.width as i32 - 1) as u32;
    let y = iy.clamp(0, shot.height as i32 - 1) as u32;
    let k = ((y * shot.width + x) * 4) as usize;
    [shot.rgba[k], shot.rgba[k + 1], shot.rgba[k + 2], shot.rgba[k + 3]]
}

fn logical_size(w: &FreezePickerWindow) -> (f32, f32, f32) {
    let size = w.window().size();
    let scale = w.window().scale_factor();
    (size.width as f32 / scale, size.height as f32 / scale, scale)
}

/// winit can list a monitor twice (KDE Wayland: eDP-1 twice), and mirrored screens share a place.
/// Two windows stacked on one place hide the preview: it is drawn on the lower one.
pub(crate) fn one_per_place<T, K: PartialEq>(items: Vec<T>, key: impl Fn(&T) -> K) -> Vec<T> {
    let mut seen = Vec::new();
    items
        .into_iter()
        .filter(|item| {
            let k = key(item);
            let new = !seen.contains(&k);
            if new {
                seen.push(k);
            }
            new
        })
        .collect()
}

/// Each monitor's place, its layout units per logical pixel, and its scale.
type Measured = (Vec<Rect>, Vec<f32>, Vec<f32>);

thread_local! {
    /// The monitor the next picker window opens full screen on (`window_attributes`).
    static NEXT_MONITOR: RefCell<Option<MonitorHandle>> = const { RefCell::new(None) };
    /// The next window is a layer over the screens (FancyZones' zones): no window manager frame or focus.
    static NEXT_LAYER: Cell<bool> = const { Cell::new(false) };
}

/// Makes a window with `make` that opens full screen on `monitor`, or (`layer`)
/// a layer the window manager leaves alone, placed by the app (X11).
pub(crate) fn create_on<T>(monitor: Option<MonitorHandle>, layer: bool, make: impl FnOnce() -> T) -> T {
    NEXT_MONITOR.with(|m| *m.borrow_mut() = monitor);
    NEXT_LAYER.with(|l| l.set(layer));
    let made = make();
    NEXT_MONITOR.with(|m| m.borrow_mut().take());
    NEXT_LAYER.with(|l| l.set(false));
    made
}

/// Slint's hook for every new window: a picker window asks for its monitor at creation, else KWin opens it
/// over another picker window, whose third redraw then waits forever (a covered window gets no frames).
pub(crate) fn window_attributes(attrs: WindowAttributes) -> WindowAttributes {
    if NEXT_LAYER.with(|l| l.replace(false)) {
        use slint::winit_030::winit::platform::x11::WindowAttributesExtX11;
        return attrs.with_override_redirect(true).with_decorations(false);
    }
    match NEXT_MONITOR.with(|m| m.borrow_mut().take()) {
        Some(monitor) => attrs.with_fullscreen(Some(Fullscreen::Borderless(Some(monitor)))),
        None => attrs,
    }
}

/// Makes the window fullscreen on `monitor`, once winit has created it.
fn put_on(window: &FreezePickerWindow, monitor: MonitorHandle) {
    let weak = window.as_weak();
    let started = slint::spawn_local(async move {
        let Some(window) = weak.upgrade() else { return };
        if let Ok(w) = window.window().winit_window().await {
            w.set_fullscreen(Some(Fullscreen::Borderless(Some(monitor))));
        }
    });
    if let Err(err) = started {
        eprintln!("freeze picker: couldn't move a window to its monitor: {err:?}");
    }
}

fn is_wayland(w: &FreezePickerWindow) -> bool {
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    w.window()
        .with_winit_window(|window| window.window_handle().is_ok_and(|handle| matches!(handle.as_raw(), RawWindowHandle::Wayland(..))))
        .unwrap_or(false)
}

impl Session {
    /// Ends the frozen screen: true the first time only, so the toy finishes
    /// (and puts the main window back) exactly once.
    pub(crate) fn end(&self) -> bool {
        !self.done.replace(true)
    }

    pub(crate) fn running(&self) -> bool {
        !self.done.get()
    }

    /// Esc, a right click or a closed window.
    fn cancel(self: &Rc<Self>) {
        if self.end() {
            self.toy.clone().cancelled(self);
        }
    }

    fn hide_all(&self) {
        for (window, _) in self.windows.borrow().iter() {
            window.hide().ok();
        }
    }

    /// The screenshot can't be used: hide everything and use the fallback.
    fn give_up(self: &Rc<Self>) {
        self.done.set(true);
        release_window();
        self.hide_all();
        self.toy.clone().gave_up(self);
        if let Some(fallback) = self.fallback.borrow_mut().take() {
            fallback();
        }
    }

    /// A point in window `i` (logical pixels) → screenshot pixel, once laid out.
    pub(crate) fn pixel(&self, i: usize, x: f32, y: f32) -> Option<(i32, i32)> {
        let layout = self.layout.borrow();
        let layout = layout.as_ref()?;
        Some(layout.pixel(i, x, y, self.shot.width, self.shot.height))
    }

    /// The monitor whose own screenshot holds this point, and the pixel in it.
    pub(crate) fn at_native(&self, ix: i32, iy: i32) -> Option<(usize, i32, i32)> {
        let layout = self.layout.borrow();
        let layout = layout.as_ref()?;
        let (i, _, _) = layout.place(ix, iy)?;
        let native = self.native.borrow();
        native.get(i)?.as_ref()?;
        let (nx, ny) = layout.at(i, ix, iy);
        drop(native);
        Some((i, nx, ny))
    }

    /// The pixel at a screenshot point: the monitor's own screenshot where it has one (mixed
    /// scaling), else the shared screenshot.
    pub(crate) fn px(&self, ix: i32, iy: i32) -> [u8; 4] {
        if let Some((i, nx, ny)) = self.at_native(ix, iy) {
            let native = self.native.borrow();
            let shot = &native[i].as_ref().expect("at_native found one").shot;
            let k = ((ny as u32 * shot.width + nx as u32) * 4) as usize;
            return [shot.rgba[k], shot.rgba[k + 1], shot.rgba[k + 2], shot.rgba[k + 3]];
        }
        shared_px(&self.shot, ix, iy)
    }

    /// A `(2r+1)²` RGBA area around a screenshot point, from the same source, the point in the
    /// middle: in the monitor's own pixels when it has its own screenshot.
    pub(crate) fn crop(&self, ix: i32, iy: i32, radius: i32) -> Vec<u8> {
        if let Some((i, nx, ny)) = self.at_native(ix, iy) {
            let native = self.native.borrow();
            let shot = &native[i].as_ref().expect("at_native found one").shot;
            return crate::picker::crop_rgba(&shot.rgba, shot.width, shot.height, nx, ny, radius);
        }
        crate::picker::crop_rgba(&self.shot.rgba, self.shot.width, self.shot.height, ix, iy, radius)
    }

    /// This window's monitor's own screenshot, when the shared screenshot has more pixels than
    /// the screen there (the monitor's scale is below the highest one) and the capture has one
    /// of the right size. None: the shared screenshot is used (exact when the scales are equal).
    fn own_screenshot(&self, layout: &Layout, i: usize, window: &FreezePickerWindow) -> Option<Native> {
        let screen = layout.screens.get(i)?;
        if screen.scale >= layout.top_scale {
            return None;
        }
        let name = window.window().with_winit_window(|win| win.current_monitor()).flatten().and_then(|m| m.name())?;
        let (w, h) = layout.pixels(i);
        let mut screens = self.screens.borrow_mut();
        let at = screens.iter().position(|(n, shot)| *n == name && shot.width == w && shot.height == h)?;
        Some(Native { shot: screens.remove(at).1 })
    }

    /// Moves come in bursts: keep the newest and update once per event-loop turn,
    /// so the work never piles up (that made hovering choppy).
    fn pointer_moved(self: &Rc<Self>, i: usize, x: f32, y: f32) {
        self.debug_pointer("pointer event", Some((i, x, y)));
        if self.latest.replace(Some((i, x, y))).is_some() {
            return; // already scheduled
        }
        let weak = Rc::downgrade(self);
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(session) = weak.upgrade() {
                session.apply_pointer();
            }
        });
    }

    /// The mouse's latest place, not yet used (pointer_moved waits a tick to skip the ones in
    /// between). A key or a click uses it first: a move then at once Return picked the old spot
    /// when the key came before that tick (v1.3.6)
    fn apply_pointer(self: &Rc<Self>) {
        let Some((i, x, y)) = self.latest.take() else { return };
        // the mouse didn't move: GNOME says where it is again when the arrow keys take the pick
        // onto another monitor's window, and that put the pick back under the mouse (v1.3.6)
        if self.moved.get() == Some((i, x, y)) {
            return;
        }
        if let Some(point) = self.pixel(i, x, y) {
            self.moved.set(Some((i, x, y)));
            self.toy.clone().pointer(self, point);
        } else {
            self.early.set(Some((i, x, y)));
        }
    }

    /// CI (ARCHTOYS_DEBUG_POINTER): a pointer place with its window's size at that moment, to see
    /// whether one from before a window took its fullscreen size was used (v1.3.6)
    fn debug_pointer(&self, what: &str, place: Option<(usize, f32, f32)>) {
        if std::env::var_os("ARCHTOYS_DEBUG_POINTER").is_none() {
            return;
        }
        let Some((i, x, y)) = place else {
            eprintln!("freeze picker: {what}: none");
            return;
        };
        let size = self.windows.borrow().get(i).map(|(w, _)| w.window().size());
        eprintln!(
            "freeze picker: {what}: window {i} at ({x:.2}, {y:.2}), window size {size:?}, laid out {}",
            self.layout.borrow().is_some()
        );
    }

    fn add_window(self: &Rc<Self>, monitor: Option<MonitorHandle>) -> Result<(), String> {
        NEXT_MONITOR.with(|m| *m.borrow_mut() = monitor.clone());
        let window = FreezePickerWindow::new();
        NEXT_MONITOR.with(|m| m.borrow_mut().take());
        let window = window.map_err(|err| format!("window failed: {err:?}"))?;
        window.global::<crate::Skin>().set_real_shadows(!crate::cpu_drawn());
        // the app's theme: the toolbars and the preview card follow it (each window has its own Skin)
        if let Some(ui) = self.ui_weak.upgrade() {
            window.global::<crate::Skin>().set_dark_t(ui.global::<crate::Skin>().get_dark_t());
            window.global::<crate::Skin>().set_still(ui.global::<crate::Skin>().get_still());
            window.global::<crate::Skin>().set_aurora(ui.global::<crate::Skin>().get_aurora());
        }
        window.set_screenshot_image(self.image.clone());
        let i = self.windows.borrow().len();
        self.toy.window_created(&window, i);
        let weak: Weak<Session> = Rc::downgrade(self);
        {
            let weak = weak.clone();
            window.on_region_started(move || {
                if let Some(s) = weak.upgrade() {
                    s.toy.clone().region_started(&s);
                }
            });
        }
        {
            let weak = weak.clone();
            window.on_region_done(move |x, y, w, h| {
                if let Some(s) = weak.upgrade() {
                    s.toy.clone().region_done(&s, i, x, y, w, h);
                }
            });
        }
        {
            let weak = weak.clone();
            window.on_tool(move |action| {
                if let Some(s) = weak.upgrade() {
                    s.toy.clone().tool(&s, &action);
                }
            });
        }
        {
            let weak = weak.clone();
            window.on_pointer_moved(move |x, y| {
                if let Some(s) = weak.upgrade() {
                    s.pointer_moved(i, x, y);
                }
            });
        }
        {
            let weak = weak.clone();
            window.on_pick_at(move |x, y| {
                if let Some(s) = weak.upgrade() {
                    s.apply_pointer();
                    s.toy.clone().click(&s, i, x, y);
                }
            });
        }
        {
            let weak = weak.clone();
            window.on_cancel_pick(move || {
                if let Some(s) = weak.upgrade() {
                    s.cancel();
                }
            });
        }
        {
            let weak = weak.clone();
            window.on_nudge(move |dx, dy| {
                if let Some(s) = weak.upgrade() {
                    s.apply_pointer();
                    s.toy.clone().nudge(&s, dx, dy);
                }
            });
        }
        {
            let weak = weak.clone();
            window.on_pick_point(move || {
                if let Some(s) = weak.upgrade() {
                    s.apply_pointer();
                    s.toy.clone().enter(&s);
                }
            });
        }
        window.on_qr_open(|text| crate::qrunner::frozen::open(&text));
        window.on_qr_copy(|text| crate::ui_state::copy_text_async(text.to_string()));
        window.window().on_close_requested(move || {
            if let Some(s) = weak.upgrade() {
                s.cancel();
            }
            slint::CloseRequestResponse::HideWindow
        });
        window.show().map_err(|err| format!("show failed: {err:?}"))?;
        self.windows.borrow_mut().push((window, monitor));
        Ok(())
    }

    /// The first window keeps the monitor KWin opened it on, one more opens on each other one
    /// (see `window_attributes`). Waits up to ~300 ms to learn that monitor.
    fn cover_all_monitors(self: &Rc<Self>, tries: u32) {
        let (monitors, current) = {
            let windows = self.windows.borrow();
            let Some((first, _)) = windows.first() else { return };
            first.window().with_winit_window(|w| (w.available_monitors().collect::<Vec<_>>(), w.current_monitor())).unwrap_or_default()
        };
        let monitors = one_per_place(monitors, |m| (m.position(), m.size()));
        if monitors.len() < 2 {
            self.clone().lay_out(0, None);
            return;
        }
        let Some(here) = current.clone().filter(|c| monitors.contains(c)).or_else(|| (tries >= 20).then(|| monitors[0].clone())) else {
            let s = self.clone();
            slint::Timer::single_shot(Duration::from_millis(15), move || {
                if !s.done.get() {
                    s.cover_all_monitors(tries + 1);
                }
            });
            return;
        };
        if let Some((first, slot)) = self.windows.borrow_mut().first_mut() {
            if current.as_ref() != Some(&here) {
                put_on(first, here.clone());
            }
            *slot = Some(here.clone());
        }
        for monitor in monitors.into_iter().filter(|m| *m != here) {
            if let Err(err) = self.add_window(Some(monitor)) {
                eprintln!("freeze picker: {err}");
                self.give_up();
                return;
            }
        }
        self.clone().lay_out(0, None);
    }

    /// For the windows on another monitor than their own.
    fn ask_monitors_again(&self) {
        for (window, monitor) in self.windows.borrow().iter() {
            let Some(monitor) = monitor else { continue };
            let current = window.window().with_winit_window(|win| win.current_monitor()).flatten();
            // not shown yet (no monitor known): nothing to ask again. Left and made fullscreen again
            // before GNOME first showed it, a window stayed unshown (v1.3.6, CI)
            if current.as_ref().is_some_and(|c| c != monitor) {
                // already full screen (on the wrong one): asking again is ignored, so leave it first
                let monitor = monitor.clone();
                window.window().with_winit_window(move |win| {
                    win.set_fullscreen(None);
                    win.set_fullscreen(Some(Fullscreen::Borderless(Some(monitor))));
                });
            }
        }
    }

    /// Once every window is fullscreen on its own monitor, else why not.
    fn measure(&self) -> Result<Measured, String> {
        let windows = self.windows.borrow();
        let (mut rects, mut units, mut scales) = (vec![], vec![], vec![]);
        for (i, (window, monitor)) in windows.iter().enumerate() {
            let (w, h, scale) = logical_size(window);
            if w <= 100.0 || h <= 100.0 {
                return Err(format!("window {} is {w:.0}x{h:.0}, not fullscreen yet", i + 1));
            }
            let Some(monitor) = monitor else {
                // just one monitor: the window is the whole layout
                rects.push(Rect { x: 0.0, y: 0.0, w, h });
                units.push(1.0);
                scales.push(scale);
                continue;
            };
            let current = window.window().with_winit_window(|win| win.current_monitor()).flatten();
            if current.as_ref() != Some(monitor) {
                return Err(format!(
                    "window {} should be on {:?} but is on {:?}",
                    i + 1,
                    monitor.name(),
                    current.as_ref().and_then(|m| m.name())
                ));
            }
            let pos = monitor.position();
            if is_wayland(window) {
                // winit reports the logical position times the monitor's whole-number scale
                let k = monitor.scale_factor() as f32;
                let size = monitor.size();
                let (mw, mh) = (size.width, size.height);
                let (w, h) = (own_length(w, scale, [mw, mh]), own_length(h, scale, [mh, mw]));
                rects.push(Rect { x: pos.x as f32 / k, y: pos.y as f32 / k, w, h });
                units.push(1.0);
            } else {
                rects.push(Rect { x: pos.x as f32, y: pos.y as f32, w: w * scale, h: h * scale });
                units.push(scale);
            }
            scales.push(scale);
        }
        Ok((rects, units, scales))
    }

    /// Every 15 ms (up to 3 s) until each window is in place: the same two checks in a row
    /// (not still going fullscreen) and matching the screenshot. Else the fallback runs.
    fn lay_out(self: Rc<Self>, attempt: u32, previous: Option<Vec<Rect>>) {
        slint::Timer::single_shot(Duration::from_millis(15), move || {
            if self.done.get() {
                return;
            }
            let measured = self.measure();
            let settled = matches!((&measured, &previous), (Ok((now, _, _)), Some(before)) if now == before);
            // GNOME X11 first shows a fullscreen window under its top bar, sometimes for two checks:
            // a size that doesn't match the screenshot yet is waited out too
            let fitted = match (&measured, settled) {
                (Ok((rects, _, _)), true) => fit(rects, self.shot.width, self.shot.height),
                _ => None,
            };
            let (Ok((rects, units, scales)), Some(fit)) = (measured.clone(), fitted) else {
                // KWin 6 may ignore which monitor was asked (issue #12): ask again for the wrong ones
                if attempt == 3 || attempt % 10 == 9 {
                    self.ask_monitors_again();
                }
                if attempt < 200 {
                    self.lay_out(attempt + 1, measured.ok().map(|m| m.0));
                } else {
                    match &measured {
                        Ok((rects, _, _)) if settled => eprintln!(
                            "freeze picker: screenshot {}x{} doesn't match the monitors {rects:?}, using the other picker",
                            self.shot.width, self.shot.height
                        ),
                        Ok((rects, _, _)) => eprintln!(
                            "freeze picker: the windows didn't cover the monitors in 3 s: they kept moving ({rects:?}), using the other picker"
                        ),
                        Err(why) => eprintln!("freeze picker: the windows didn't cover the monitors in 3 s: {why}, using the other picker"),
                    }
                    self.give_up();
                }
                return;
            };
            let scan_only = self.toy.reads_codes().is_some_and(|(_, _, fades)| !fades);
            let layout = Layout::new(fit, &rects, &units, &scales);
            let mut native: Vec<Option<Native>> = Vec::with_capacity(rects.len());
            for (i, (window, _)) in self.windows.borrow().iter().enumerate() {
                window.set_qr_scan(scan_only);
                // A monitor below the highest scale has more screenshot pixels than screen
                // pixels: KWin drew its picture into the shared screenshot upscaled, and drawing
                // that part back down again pixelates it. Show the monitor's own screenshot
                // instead, pixel for pixel.
                match self.own_screenshot(&layout, i, window) {
                    Some(n) => {
                        let s = &n.shot;
                        let buffer = SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&s.rgba, s.width, s.height);
                        window.set_screenshot_image(slint::Image::from_rgba8(buffer));
                        window.set_clip_x(0);
                        window.set_clip_y(0);
                        window.set_clip_width(s.width as i32);
                        window.set_clip_height(s.height as i32);
                        native.push(Some(n));
                    }
                    None => {
                        // the part the pointer picks from, so what it shows is what it picks (CodeRabbit, PR #100)
                        let (l, t, r, b) = layout.bounds(i, self.shot.width, self.shot.height);
                        window.set_clip_x(l);
                        window.set_clip_y(t);
                        window.set_clip_width(r - l + 1);
                        window.set_clip_height(b - t + 1);
                        native.push(None);
                    }
                }
                window.set_ready(true);
            }
            *self.native.borrow_mut() = native;
            self.screens.borrow_mut().clear();
            *self.layout.borrow_mut() = Some(layout);
            eprintln!(
                "freeze picker: ready after {} ms on {} monitor(s) {rects:?}, screenshot {}x{}",
                (attempt + 1) * 15,
                rects.len(),
                self.shot.width,
                self.shot.height
            );
            if let Some((title, hint, fades)) = self.toy.reads_codes() {
                crate::qrunner::frozen::scan(&self, title, hint, fades);
            }
            // show the magnifier at once, where the mouse is (no need to move it)
            let under_mouse = self
                .windows
                .borrow()
                .iter()
                .enumerate()
                .find_map(|(i, (w, _))| w.get_hovered().then(|| (i, w.get_hover_x(), w.get_hover_y())));
            let early = self.early.take();
            self.debug_pointer("ready, under the mouse", under_mouse);
            self.debug_pointer("ready, early", early);
            // GNOME (Wayland) shows a fullscreen window at its size but lower first, then moves it up
            // without saying where the mouse is now: the place it gave is off by that much (19 px
            // in CI). So no pick there: the first real move shows it, and that old place said again
            // isn't a move (v1.3.6)
            let gnome = crate::gnome::on_gnome() && self.windows.borrow().first().is_some_and(|(w, _)| is_wayland(w));
            if gnome {
                self.moved.set(under_mouse.or(early));
                self.debug_pointer("GNOME: no pick until the mouse moves, not at", under_mouse.or(early));
            } else if let Some(point) = under_mouse.or(early).and_then(|(i, x, y)| self.pixel(i, x, y)) {
                self.toy.clone().pointer(&self, point);
            }
        });
    }
}

/// Shows the frozen screen for `toy`. UI thread only. `fallback` runs instead
/// if the screenshot cannot be used.
pub(crate) fn show(ui_weak: slint::Weak<AppWindow>, toy: Rc<dyn Toy>, captured: Captured, fallback: Box<dyn FnOnce()>) {
    let Captured { shot, screens } = captured;
    let buffer = SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&shot.rgba, shot.width, shot.height);
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let session = Rc::new(Session {
        serial: SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        shot,
        image: slint::Image::from_rgba8(buffer),
        ui_weak,
        toy,
        windows: RefCell::new(vec![]),
        layout: RefCell::new(None),
        native: RefCell::new(vec![]),
        screens: RefCell::new(screens),
        latest: Cell::new(None),
        moved: Cell::new(None),
        early: Cell::new(None),
        done: Cell::new(false),
        fallback: RefCell::new(Some(fallback)),
    });
    if let Err(err) = session.add_window(None) {
        eprintln!("freeze picker: {err}");
        session.give_up();
        return;
    }
    ACTIVE.with(|a| *a.borrow_mut() = Some(session.clone()));
    // winit knows the monitors once it has created the first window
    let first = session.windows.borrow()[0].0.as_weak();
    let s = session.clone();
    let started = slint::spawn_local(async move {
        if let Some(window) = first.upgrade() {
            let _ = window.window().winit_window().await;
        }
        if !s.done.get() {
            s.cover_all_monitors(0);
        }
    });
    if let Err(err) = started {
        eprintln!("freeze picker: {err:?}");
        session.clone().lay_out(0, None);
    }

    slint::Timer::single_shot(Duration::from_millis(150), move || {
        if !session.done.get() {
            session.toy.clone().shown(&session);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn a_monitor_listed_twice_gets_one_window() {
        // (x, y, width): the laptop screen twice, then a second monitor
        let monitors = vec![(0, 0, 1920), (0, 0, 1920), (1920, 0, 2560)];
        assert_eq!(one_per_place(monitors, |m| *m), vec![(0, 0, 1920), (1920, 0, 2560)]);
    }

    #[test]
    fn one_monitor_maps_window_position_to_image_pixel() {
        // 1920x1080 logical window, 3840x2160 screenshot (200% scaling)
        let rects = [r(0.0, 0.0, 1920.0, 1080.0)];
        let f = fit(&rects, 3840, 2160).unwrap();
        let layout = Layout::new(f, &rects, &[1.0], &[2.0]);
        assert_eq!(layout.pixel(0, 0.0, 0.0, 3840, 2160), (0, 0));
        assert_eq!(layout.pixel(0, 960.0, 540.0, 3840, 2160), (1920, 1080));
        assert_eq!(layout.pixel(0, 5000.0, -3.0, 3840, 2160), (3839, 0));
        assert!(fit(&[r(0.0, 0.0, 1706.7, 960.0)], 2560, 1440).is_some()); // 150% scaling
        assert!(fit(&[r(0.0, 0.0, 1920.0, 1080.0)], 3840, 1080).is_none()); // a monitor we have no window for
    }

    #[test]
    fn two_monitors_with_different_scaling_and_heights() {
        // Wayland: a 2560x1440 monitor at 200% (1280x720 logical) left of a
        // 1920x1080 one at 100%, top-aligned. KWin shoots the workspace at
        // the highest scale: (1280 + 1920) x 1080 logical * 2.
        let rects = [r(0.0, 0.0, 1280.0, 720.0), r(1280.0, 0.0, 1920.0, 1080.0)];
        let f = fit(&rects, 6400, 2160).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[2.0, 1.0]);
        // the shared screenshot pixel in the right monitor's first pixel
        assert_eq!(layout.pixel(1, 0.0, 0.0, 6400, 2160), (2561, 1));
        assert_eq!(layout.place(2561, 1).map(|p| p.0), Some(1));
        assert_eq!(layout.place(2560, 0).map(|p| p.0), Some(1));
        // one screen pixel is 1 screenshot pixel on the 200% monitor, 2 on the 100% one
        assert_eq!(layout.screens[0].step, 1.0);
        assert_eq!(layout.screens[1].step, 2.0);
        // each monitor's own size and its part of the screenshot (what the ruler may measure)
        assert_eq!(layout.pixels(0), (2560, 1440));
        assert_eq!(layout.pixels(1), (1920, 1080));
        assert_eq!(layout.bounds(0, 6400, 2160), (0, 0, 2559, 1439));
        assert_eq!(layout.bounds(1, 6400, 2160), (2560, 0, 6399, 2159));
        // right arrow from the left monitor's last column crosses over
        let edge = layout.pixel(0, 1279.9, 100.0, 6400, 2160);
        assert_eq!(edge, (2559, 200));
        assert_eq!(layout.place(edge.0, edge.1).map(|p| p.0), Some(0));
        let over = layout.nudge(edge, 1, 0, 6400, 2160).unwrap();
        assert_eq!(layout.place(over.0, over.1).map(|p| p.0), Some(1));
        assert_eq!(layout.at(1, over.0, over.1), (0, 100));
        // and left goes back
        let back = layout.nudge(over, -1, 0, 6400, 2160).unwrap();
        assert_eq!(layout.place(back.0, back.1).map(|p| p.0), Some(0));
        assert_eq!(layout.at(0, back.0, back.1), (2559, 200));
        // below the shorter left monitor is no screen: down stops at its bottom row
        let bottom = layout.pixel(0, 100.0, 719.9, 6400, 2160);
        assert_eq!(layout.nudge(bottom, 0, 1, 6400, 2160), None);
        // the outer edges stop too
        assert_eq!(layout.nudge((0, 0), -1, 0, 6400, 2160), None);
        assert_eq!(layout.nudge((6399, 2159), 1, 0, 6400, 2160), None);
        // the window-local point of a pixel gives a screenshot pixel inside that pixel
        let (i, x, y) = layout.place(4000, 1000).unwrap();
        let (px, py) = layout.pixel(i, x, y, 6400, 2160);
        assert_eq!(layout.at(i, px, py), (720, 500));
        assert_eq!(layout.place(px, py).map(|p| p.0), Some(1));
    }

    #[test]
    fn monitors_in_any_layout() {
        // one above the other, the top one offset to the right and starting at
        // a negative position (as KDE allows)
        let rects = [r(-200.0, -1080.0, 1920.0, 1080.0), r(0.0, 0.0, 2560.0, 1440.0)];
        let f = fit(&rects, 2760, 2520).unwrap();
        assert_eq!((f.x, f.y), (-200.0, -1080.0));
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[1.0, 1.0]);
        assert_eq!(layout.pixel(1, 0.0, 0.0, 2760, 2520), (200, 1080));
        // the gap left of the bottom monitor's top part isn't a screen
        assert_eq!(layout.place(10, 2000), None);
        // X11: physical layout, the window is in logical pixels at 150%
        let rects = [r(0.0, 0.0, 1920.0, 1080.0), r(1920.0, 0.0, 3840.0, 2160.0)];
        let f = fit(&rects, 5760, 2160).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.5], &[1.0, 1.5]);
        assert_eq!(layout.pixel(1, 100.0, 100.0, 5760, 2160), (1920 + 150, 150));
        assert_eq!(layout.screens[1].step, 1.0);
    }

    #[test]
    fn monitors_below_the_top_scale_get_their_own_screenshot() {
        // whatever the fractional scale is: the monitor below the top scale has more screenshot
        // pixels per screen pixel, the top one exactly one
        for top in [1.25f32, 1.5, 1.75] {
            let rects = [r(0.0, 0.0, 1000.0, 800.0), r(1000.0, 0.0, 1920.0, 1080.0)];
            let f = fit(&rects, (2920.0 * top).round() as u32, (1080.0 * top).round() as u32).unwrap();
            let layout = Layout::new(f, &rects, &[1.0, 1.0], &[top, 1.0]);
            assert_eq!(layout.top_scale, top);
            assert!(layout.screens[0].scale >= layout.top_scale);
            assert!(layout.screens[1].scale < layout.top_scale);
            assert!((layout.screens[1].step - top).abs() < 0.01);
            assert_eq!(layout.pixels(1), (1920, 1080));
        }
    }

    #[test]
    fn a_fractional_scale_beside_100_percent_monitors() {
        // KDE: a 2048x1280 panel at 122.5% (logical 1672x1045) beside two 1920x1080 monitors at
        // 100%. KWin's workspace screenshot is 5512x1080 logical * 1.225 = 6752x1323.
        let rects = [r(0.0, 0.0, 1672.0, 1045.0), r(1672.0, 0.0, 1920.0, 1080.0), r(3592.0, 0.0, 1920.0, 1080.0)];
        let f = fit(&rects, 6752, 1323).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0, 1.0], &[1.225, 1.0, 1.0]);
        // 1.225 screenshot pixels per screen pixel on the panel (1.0: exact), 1.225 on the others
        assert!((layout.screens[0].step - 1.0).abs() < 0.001);
        assert!((layout.screens[1].step - 1.225).abs() < 0.001);
        // each monitor's own size in screen pixels, not in screenshot pixels
        assert_eq!(layout.pixels(0), (2048, 1280));
        assert_eq!(layout.pixels(1), (1920, 1080));
        assert_eq!(layout.pixels(2), (1920, 1080));
        // a screenshot pixel → the monitor's own pixel: 1:1 on the panel, 1.225 → 1 on the others
        assert_eq!(layout.at(0, 100, 100), (100, 100));
        assert_eq!(layout.at(1, 2048, 0), (0, 0));
        assert_eq!(layout.at(1, 2048 + 150, 150), (122, 122));
        assert_eq!(layout.at(2, 4400 + 150, 0), (122, 0));
        // the second monitor's part starts after the 2048 pixels of the first
        assert_eq!(layout.bounds(1, 6752, 1323), (2048, 0, 4399, 1322));
        // the arrow keys step one of the monitor's own pixels: the point is in column 10, one
        // right is in column 11
        let start = layout.pixel(1, 10.0, 10.0, 6752, 1323);
        assert_eq!(layout.at(1, start.0, start.1), (10, 10));
        let moved = layout.nudge(start, 1, 0, 6752, 1323).unwrap();
        assert_eq!(layout.at(1, moved.0, moved.1), (11, 10));
    }

    #[test]
    fn every_native_column_round_trips_at_fractional_scales() {
        // on a 100 % monitor beside a panel at `top`: wherever the pointer is in a column, the
        // screenshot pixel `pixel` gives is one `at` maps back to that column (not its neighbour)
        for top in [1.2f32, 1.225, 1.25, 1.5] {
            let rects = [r(0.0, 0.0, 1280.0, 800.0), r(1280.0, 0.0, 1920.0, 1080.0)];
            let (img_w, img_h) = ((3200.0 * top).round() as u32, (1080.0 * top).round() as u32);
            let f = fit(&rects, img_w, img_h).unwrap();
            let layout = Layout::new(f, &rects, &[1.0, 1.0], &[top, 1.0]);
            for column in 0..1920 {
                for into in [0.001, 0.5, 0.999] {
                    let (ix, iy) = layout.pixel(1, column as f32 + into, 500.5, img_w, img_h);
                    assert_eq!(layout.at(1, ix, iy), (column, 500), "column {column} at {into} beside {top}");
                }
            }
            for row in 0..1080 {
                for into in [0.001, 0.5, 0.999] {
                    let (ix, iy) = layout.pixel(1, 500.5, row as f32 + into, img_w, img_h);
                    assert_eq!(layout.at(1, ix, iy), (500, row), "row {row} at {into} beside {top}");
                }
            }
        }
    }

    #[test]
    fn an_arrow_key_moves_one_native_pixel_beside_a_fractional_scale() {
        for top in [1.2f32, 1.225, 1.25, 1.5] {
            let rects = [r(0.0, 0.0, 1280.0, 800.0), r(1280.0, 0.0, 1920.0, 1080.0)];
            let (img_w, img_h) = ((3200.0 * top).round() as u32, (1080.0 * top).round() as u32);
            let f = fit(&rects, img_w, img_h).unwrap();
            let layout = Layout::new(f, &rects, &[1.0, 1.0], &[top, 1.0]);
            for column in 1..1919 {
                let here = layout.pixel(1, column as f32 + 0.5, 100.5, img_w, img_h);
                assert_eq!(layout.at(1, here.0, here.1), (column, 100));
                let right = layout.nudge(here, 1, 0, img_w, img_h).unwrap();
                assert_eq!(layout.at(1, right.0, right.1), (column + 1, 100), "right from {column} beside {top}");
                let left = layout.nudge(here, -1, 0, img_w, img_h).unwrap();
                assert_eq!(layout.at(1, left.0, left.1), (column - 1, 100), "left from {column} beside {top}");
                let down = layout.nudge(here, 0, 1, img_w, img_h).unwrap();
                assert_eq!(layout.at(1, down.0, down.1), (column, 101), "down from {column} beside {top}");
            }
        }
    }

    #[test]
    fn the_last_pixels_stay_on_their_monitor_when_the_shared_width_is_rounded() {
        // a 1920 px 100 % monitor beside a 1567-logical-pixel panel at 122.5 %: the shared
        // screenshot is 4272 px wide (3487 * 1.225 = 4271.6, rounded up), so the step comes out a
        // little over 1.225. The last column and row must still be the monitor's own.
        let rects = [r(0.0, 0.0, 1567.0, 1080.0), r(1567.0, 0.0, 1920.0, 1080.0)];
        let f = fit(&rects, 4272, 1323).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[1.225, 1.0]);
        assert_eq!(layout.pixels(1), (1920, 1080));
        for column in (0..1920).step_by(97).chain([1918, 1919]) {
            for row in [0, 500, 1079] {
                let (ix, iy) = layout.pixel(1, column as f32 + 0.5, row as f32 + 0.5, 4272, 1323);
                assert_eq!(layout.at(1, ix, iy), (column, row), "column {column} row {row}");
                assert_eq!(layout.place(ix, iy).map(|p| p.0), Some(1), "place column {column} row {row}");
            }
        }
    }

    #[test]
    fn an_arrow_key_onto_the_next_monitor_lands_on_its_first_pixel() {
        // 100 % monitor left of a 200 % one: from the last column, one right is the next
        // monitor's first column (not its second), and one left is the last column again
        let rects = [r(0.0, 0.0, 1920.0, 1080.0), r(1920.0, 0.0, 1280.0, 720.0)];
        let f = fit(&rects, 6400, 2160).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[1.0, 2.0]);
        let last = layout.pixel(0, 1919.5, 500.5, 6400, 2160);
        assert_eq!(layout.at(0, last.0, last.1), (1919, 500));
        let next = layout.nudge(last, 1, 0, 6400, 2160).unwrap();
        assert_eq!(layout.place(next.0, next.1).map(|p| p.0), Some(1));
        assert_eq!(layout.at(1, next.0, next.1).0, 0, "landed at {next:?}");
        let back = layout.nudge(next, -1, 0, 6400, 2160).unwrap();
        assert_eq!(layout.at(0, back.0, back.1), (1919, 500));
    }

    #[test]
    fn box_corners_cross_monitors_and_reach_the_far_edge() {
        // a 1920x1080 monitor at 125 % (1536x864 logical) left of a 1920x1080 one at 100 %:
        // the shared screenshot is (1536 + 1920) x 1080 logical at 125 %, 4320x1350
        let rects = [r(0.0, 0.0, 1536.0, 864.0), r(1536.0, 0.0, 1920.0, 1080.0)];
        let f = fit(&rects, 4320, 1350).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[1.25, 1.0]);
        // a box on the left monitor that goes over onto the right one keeps its far corner there
        assert_eq!(layout.corner(0, 1500.0, 0.0, 4320, 1350), (1875, 0));
        assert_eq!(layout.corner(0, 1600.0, 100.0, 4320, 1350), (2000, 125));
        assert_eq!(layout.place(2000, 125).map(|p| p.0), Some(1));
        // and one on the 100 % monitor that goes back over onto the 125 % one
        assert_eq!(layout.corner(1, -100.0, 0.0, 4320, 1350), (1795, 0));
        assert_eq!(layout.place(1795, 0).map(|p| p.0), Some(0));
        assert_eq!(layout.corner(1, 20.0, 50.0, 4320, 1350), (1945, 62));
        assert_eq!(layout.place(1945, 62).map(|p| p.0), Some(1));
        // a box from x 1900 to 1920 on the right monitor: 20 of its pixels, 25 shared ones
        let (x0, _) = layout.corner(1, 1900.0, 0.0, 4320, 1350);
        let (x1, y1) = layout.corner(1, 1920.0, 1080.0, 4320, 1350);
        assert_eq!((x0, x1, y1), (4295, 4320, 1350));
        assert_eq!(crate::ruler::logic::screen_px(x1 - x0, layout.screens[1].step), 20);
        // the pointer stays on a real pixel: the left monitor's last one, and the screenshot's
        assert_eq!(layout.pixel(0, 1535.9, 863.9, 4320, 1350), (1919, 1079));
        let (px, py) = layout.pixel(1, 1920.0, 1080.0, 4320, 1350);
        assert!(px <= 4319 && py <= 1349, "{px},{py}");
    }

    #[test]
    fn arrow_keys_across_monitors_and_back_keep_the_row() {
        // 200 % left of 100 % (as in two_monitors_with_different_scaling_and_heights): Right,
        // Right, Left, Left from the left monitor's last column is back where it started
        let rects = [r(0.0, 0.0, 1280.0, 720.0), r(1280.0, 0.0, 1920.0, 1080.0)];
        let f = fit(&rects, 6400, 2160).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[2.0, 1.0]);
        let start = (2559, 200);
        let mut at = start;
        for dx in [1, 1, -1, -1] {
            at = layout.nudge(at, dx, 0, 6400, 2160).unwrap();
            assert_eq!(at.1, 200, "moved a row going {dx}: {at:?}");
        }
        assert_eq!(at, start);
        // the same up and down on one monitor keeps the column
        let mut at = (3001, 501);
        for dy in [1, 1, -1, -1] {
            at = layout.nudge(at, 0, dy, 6400, 2160).unwrap();
            assert_eq!(at.0, 3001, "moved a column going {dy}: {at:?}");
        }
    }

    #[test]
    fn a_rotated_monitor_beside_a_scaled_one_expects_its_own_pixels() {
        // CodeRabbit's example: 1366x768 at 125 % (1092.8 x 614.4 logical) beside a 768x1366
        // monitor at 100 % at x 1093, a 2326x1708 shared screenshot. Its own screenshot is
        // 768x1366, so that's the size expected (the shared height's ratio gave 1367)
        let rects = [r(0.0, 0.0, 1092.8, 614.4), r(1093.0, 0.0, 768.0, 1366.0)];
        let f = fit(&rects, 2326, 1708).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[1.25, 1.0]);
        assert_eq!(layout.pixels(1), (768, 1366));
        assert_eq!(layout.pixels(0), (1366, 768));
    }

    #[test]
    fn shift_arrow_across_monitors_moves_ten_screen_pixels_in_all() {
        // 100 % monitor left of a 200 % one. From column 1915, ten right: 4 to the edge, one onto
        // the next monitor's first column, 5 more (not 9 more after the crossing)
        let rects = [r(0.0, 0.0, 1920.0, 1080.0), r(1920.0, 0.0, 1280.0, 720.0)];
        let f = fit(&rects, 6400, 2160).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[1.0, 2.0]);
        let start = layout.pixel(0, 1915.5, 500.5, 6400, 2160);
        let right = layout.nudge(start, 10, 0, 6400, 2160).unwrap();
        assert_eq!(layout.place(right.0, right.1).map(|p| p.0), Some(1));
        assert_eq!(layout.at(1, right.0, right.1).0, 5, "landed at {right:?}");
        // and back: 5 to the next monitor's first column, one onto 1919, 4 more
        let back = layout.nudge(right, -10, 0, 6400, 2160).unwrap();
        assert_eq!(layout.at(0, back.0, back.1), (1915, 500));
        // exactly to the edge and over: 4 then 1, lands on the first column
        let edge = layout.nudge(start, 5, 0, 6400, 2160).unwrap();
        assert_eq!(layout.at(1, edge.0, edge.1).0, 0);
    }

    #[test]
    fn an_arrow_key_off_a_fractional_step_monitor_reaches_the_next_one() {
        // 100 % monitor beside a 1707-logical-pixel one at 150 % (a 5440 px shared screenshot):
        // the step is 1.49986, rounds to 1, and would stay on this monitor
        let rects = [r(0.0, 0.0, 1920.0, 1080.0), r(1920.0, 0.0, 1707.0, 1080.0)];
        let f = fit(&rects, 5440, 1620).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[1.0, 1.5]);
        let last = layout.pixel(0, 1919.5, 500.5, 5440, 1620);
        assert_eq!(layout.at(0, last.0, last.1), (1919, 500));
        let next = layout.nudge(last, 1, 0, 5440, 1620).unwrap();
        assert_eq!(layout.place(next.0, next.1).map(|p| p.0), Some(1));
        assert_eq!(layout.at(1, next.0, next.1).0, 0, "landed at {next:?}");
        let back = layout.nudge(next, -1, 0, 5440, 1620).unwrap();
        assert_eq!(layout.at(0, back.0, back.1), (1919, 500));
    }

    // Found by the monitors test (.github/scripts/monitors_test.py, v1.3.6) and fixed in v1.3.6: they
    // keep the bugs from coming back. A bug found and not fixed yet: #[ignore = "bug: ..."].

    #[test]
    fn arrow_keys_cross_the_sliver_kwin_leaves_between_monitors() {
        // KDE case 2: 2 portrait 1920x1080, 137.5% (785.45 logical wide) and 100% at x 786 (KWin rounds places
        // up). Its fullscreen window is 1079 screen pixels wide, so Archtoys sees it 784.73 wide: as it ran
        let s = 1.375;
        let rects = [r(0.0, 0.0, 1079.0 / s, 1920.0 / s), r(786.0, 0.0, 1080.0, 1920.0)];
        let f = fit(&rects, 2566, 2640).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[s, 1.0]);
        let last = layout.pixel(0, 1078.5 / s, 959.5 / s, 2566, 2640);
        let over = layout.nudge(last, 1, 0, 2566, 2640);
        assert_eq!(over.and_then(|o| layout.place(o.0, o.1)).map(|p| p.0), Some(1), "Right stopped at the sliver: {over:?}");
        assert_eq!(layout.at(1, over.unwrap().0, over.unwrap().1).0, 0);
        // Shift+Right from 5 own pixels before the edge goes over too
        let five = layout.pixel(0, 1073.5 / s, 959.5 / s, 2566, 2640);
        let far = layout.nudge(five, 10, 0, 2566, 2640);
        assert_eq!(far.and_then(|o| layout.place(o.0, o.1)).map(|p| p.0), Some(1), "Shift+Right stopped at the sliver: {far:?}");
    }

    #[test]
    fn a_window_a_pixel_short_of_its_monitor_gets_the_monitors_size() {
        // KDE case 2: 1080 pixels at 137.5 %, KWin's fullscreen window 1079 (784.73 logical)
        let s = 1.375;
        assert_eq!(own_length(1079.0 / s, s, [1080, 1920]), 1080.0 / s);
        // portrait, its mode reported unturned: the other side matches
        assert_eq!(own_length(1919.0 / s, s, [1080, 1920]), 1920.0 / s);
        // a window that really is smaller (or a monitor it isn't on) stays as it is
        assert_eq!(own_length(700.0, 1.0, [1080, 1920]), 700.0);
        assert_eq!(own_length(1920.0, 1.0, [1920, 1080]), 1920.0);
        // a real gap between monitors still stops the arrow keys (only a sliver is crossed)
        let rects = [r(0.0, 0.0, 1000.0, 1000.0), r(1010.0, 0.0, 1000.0, 1000.0)];
        let f = fit(&rects, 2010, 1000).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[1.0, 1.0]);
        assert_eq!(layout.nudge((999, 500), 1, 0, 2010, 1000), None);
    }

    #[test]
    fn the_top_scale_fit_is_not_stretched_by_a_rounded_screenshot_width() {
        // KDE case 4: two 3840x2160 monitors, 200 % and 122.5 % beside it. The layout is 5054.69
        // logical wide, so the screenshot at 200 % is 10109 (not 10109.39) wide
        let rects = [r(0.0, 0.0, 1920.0, 1080.0), r(1920.0, 0.0, 3840.0 / 1.225, 2160.0 / 1.225)];
        let f = fit(&rects, 10109, 3527).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[2.0, 1.225]);
        // the pointer at x 1919 on the 200 % monitor is its own pixel 3838 (it was 3837)
        assert_eq!(layout.pixel(0, 1919.0, 500.0, 10109, 3527), (3838, 1000));
        // Right from its last pixel crosses over, Shift+Right from 5 before lands on column 4
        let last = layout.pixel(0, 1919.75, 500.0, 10109, 3527);
        assert_eq!(last.0, 3839);
        let over = layout.nudge(last, 1, 0, 10109, 3527).unwrap();
        assert_eq!(layout.place(over.0, over.1).map(|p| p.0), Some(1));
        assert_eq!(layout.at(1, over.0, over.1).0, 0);
        let five = layout.pixel(0, 1917.25, 500.0, 10109, 3527);
        let far = layout.nudge(five, 10, 0, 10109, 3527).unwrap();
        assert_eq!(layout.at(1, far.0, far.1).0, 4);
        // a screenshot that really is another size isn't snapped (X11's physical layouts too)
        let f = fit(&rects, 10000, 3490).unwrap();
        assert!((Layout::new(f, &rects, &[1.0, 1.0], &[2.0, 1.225]).fit.sx - 2.0).abs() > 0.01);
    }

    #[test]
    fn right_then_left_off_a_lower_scale_monitor_returns_to_its_shared_pixel() {
        // GNOME case 6: a laptop 1080p at 125 %, 1440p at 100 % at x 1536, 4K at 166.67 % at x 4096,
        // the shared screenshot at 5/3. From the 1440p monitor's last own pixel, Right then Left
        // came back to that own pixel but shared 6826, not 6825
        let rects = [r(0.0, 576.0, 1536.0, 864.0), r(1536.0, 0.0, 2560.0, 1440.0), r(4096.0, 144.0, 2304.0, 1296.0)];
        let f = fit(&rects, 10667, 2400).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0, 1.0], &[1.25, 1.0, 3840.0 / 2304.0]);
        let start = layout.shared_pixel(1, 2559, 1320);
        let over = layout.nudge(start, 1, 0, 10667, 2400).unwrap();
        assert_eq!(layout.place(over.0, over.1).map(|p| p.0), Some(2));
        assert_eq!(layout.nudge(over, -1, 0, 10667, 2400), Some(start));
        // and back the other way: from the 4K monitor's first own pixel, Left then Right
        let first = layout.shared_pixel(2, 0, 600);
        let left = layout.nudge(first, -1, 0, 10667, 2400).unwrap();
        assert_eq!(layout.nudge(left, 1, 0, 10667, 2400), Some(first));
    }

    #[test]
    fn the_last_row_of_a_top_scale_monitor_on_a_half_pixel_origin_is_reachable() {
        // KDE case 4: a 4K portrait at 137.5 %, a 4K at 175 % at (1571, 1558). Its top is shared
        // 1558 x 1.75 = 2726.5, so its last row's shared pixel (4886) had its middle on its edge
        let rects = [r(0.0, 0.0, 2160.0 / 1.375, 3840.0 / 1.375), r(1571.0, 1558.0, 3840.0 / 1.75, 2160.0 / 1.75)];
        let f = fit(&rects, 6589, 4887).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[1.375, 1.75]);
        let last = layout.shared_pixel(1, 0, 2159);
        assert_eq!(last, (2749, 4885), "its last row's shared pixel, the one whose middle is on it");
        assert_eq!(layout.place(last.0, last.1).map(|p| p.0), Some(1));
        // shared row 4886 is half below it: not its own, and Right along it from the 137.5 %
        // monitor's bottom-right corner doesn't step onto it
        assert_eq!(layout.place(2760, 4886), None);
        let corner = layout.shared_pixel(0, 2159, 3839);
        assert_eq!(layout.place(corner.0, corner.1).map(|p| p.0), Some(0));
        assert_eq!(layout.nudge(corner, 1, 0, 6589, 4887), None);
        let p = layout.shared_pixel(1, 0, 2158);
        let down = layout.nudge(p, 0, 1, 6589, 4887).expect("Down stopped a row before the last");
        assert_eq!(layout.at(1, down.0, down.1), (0, 2159));
        // the pointer on its first and last row picks its own first and last shared row
        // (CodeRabbit, PR #100: a rounded clamp started it at row 1)
        assert_eq!(layout.pixel(1, 0.0, 0.0, 6589, 4887), (2749, 2726));
        assert_eq!(layout.at(1, 2749, 2726), (0, 0));
        assert_eq!(layout.pixel(1, 0.0, 1234.2, 6589, 4887).1, 4885);
        // the two conversions agree on every row there
        assert!((0..2160).all(|y| layout.at(1, 2749, layout.shared_pixel(1, 0, y).1).1 == y));
        // both bottom corners
        let right = layout.nudge(layout.shared_pixel(1, 3839, 2158), 0, 1, 6589, 4887).unwrap();
        assert_eq!(layout.at(1, right.0, right.1), (3839, 2159));
    }

    #[test]
    fn a_near_tie_doesnt_skip_or_repeat_a_row() {
        // CodeRabbit, PR #100: 100 % and, at (1920, 100), 107.5 %. The 107.5 % monitor starts at shared
        // 107.500008 (f32), nearly a tie: own row 1 must not map to a shared row that is own row 0
        let rects = [r(0.0, 0.0, 1920.0, 1080.0), r(1920.0, 100.0, 1920.0 / 1.075, 1080.0 / 1.075)];
        let f = fit(&rects, 3984, 1188).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[1.0, 1.075]);
        let x = layout.shared_pixel(1, 0, 0).0;
        let bad: Vec<_> =
            (0..1080).map(|n| (n, layout.shared_pixel(1, 0, n).1)).filter(|&(n, sy)| layout.at(1, x, sy).1 != n).take(3).collect();
        assert!(bad.is_empty(), "a row maps back to another: {bad:?}");
        let down = layout.nudge(layout.shared_pixel(1, 0, 100), 0, 1, 3984, 1188).unwrap();
        assert_eq!(layout.at(1, down.0, down.1).1, 101, "Down stayed on its row");
        // its first row is its own, and Down from there goes on
        let first = layout.shared_pixel(1, 0, 0);
        assert_eq!(layout.place(first.0, first.1).map(|p| p.0), Some(1), "row 0 belongs to no monitor");
        let down = layout.nudge(first, 0, 1, 3984, 1188).unwrap();
        assert_eq!(layout.at(1, down.0, down.1).1, 1, "Down from row 0");
    }

    #[test]
    fn the_pointer_and_the_frozen_picture_share_a_monitors_first_column() {
        // CodeRabbit, PR #100: 2560x1440 at 137.5 %, then at x 1862 a 3840x2160 at 175 % (top scale).
        // It starts at shared 3258.5: the pointer, the picture (bounds) and place() agree on 3258
        let rects = [r(0.0, 0.0, 2560.0 / 1.375, 1440.0 / 1.375), r(1862.0, 0.0, 3840.0 / 1.75, 2160.0 / 1.75)];
        let f = fit(&rects, 7099, 2160).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0], &[1.375, 1.75]);
        let (l, _, r, _) = layout.bounds(1, 7099, 2160);
        assert_eq!(layout.pixel(1, 0.0, 100.0, 7099, 2160).0, l);
        assert_eq!(l, 3258);
        assert_eq!(layout.place(l, 100).map(|p| p.0), Some(1));
        assert_eq!(layout.place(r, 100).map(|p| p.0), Some(1));
    }

    #[test]
    fn the_first_column_of_a_top_scale_monitor_is_its_own() {
        // GNOME case 6: a laptop 1920x1080 at 125%, 2560x1440 at 100%, 3840x2160 at 166.67% at x 4096. The
        // shared screenshot is at 5/3, so the 4K monitor starts at shared x 6826.67. The pointer on its first
        // column (x 4096, a mouse pushed against the edge) picked shared 6826, whose middle is on the 1440p
        // monitor, and Up from there walked up the 1440p monitor
        let rects = [r(0.0, 576.0, 1536.0, 864.0), r(1536.0, 0.0, 2560.0, 1440.0), r(4096.0, 144.0, 2304.0, 1296.0)];
        let f = fit(&rects, 10667, 2400).unwrap();
        let layout = Layout::new(f, &rects, &[1.0, 1.0, 1.0], &[1.25, 1.0, 3840.0 / 2304.0]);
        let first = layout.pixel(2, 0.0, 0.0, 10667, 2400);
        assert_eq!(layout.place(first.0, first.1).map(|p| p.0), Some(2), "the pick at the 4K monitor's top-left: {first:?}");
        let up = layout.nudge(first, 0, -1, 10667, 2400);
        assert_ne!(up.and_then(|o| layout.place(o.0, o.1)).map(|p| p.0), Some(1), "Up at the top edge went onto the 1440p monitor: {up:?}");
    }
}

#[cfg(test)]
mod hunt_tests {
    #[test]
    fn a_damaged_screenshot_is_an_error_not_a_crash() {
        let dir = std::env::temp_dir().join(format!("archtoys-hunt-shot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (i, data) in crate::hunt::files().iter().enumerate() {
            let path = dir.join(format!("{i}.png"));
            std::fs::write(&path, data).unwrap();
            assert!(super::load_png(&path).is_err(), "file {i} loaded");
        }
        assert!(super::load_png(&dir.join("missing.png")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
