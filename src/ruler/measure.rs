//! The Screen Ruler on the frozen screen (`freeze.rs`): lines to the nearest edges,
//! or up to 3 boxes in Bounds.

use super::logic::{self, Mode, Size, Unit};
use crate::freeze::{self, Aside, Layout, Session, Toy};
use crate::{FreezePickerWindow, RulerBar, RulerLabel};
use slint::winit_030::WinitWindowAccessor;
use slint::{Color, ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

pub(crate) struct Start {
    pub mode: Mode,
    pub tolerance: i32,
    /// tolerance − and + buttons, else the scroll wheel
    pub buttons: bool,
    pub unit: Unit,
    pub line: crate::color::Rgb,
    /// Skin's dark-t (1 dark, 0 light): the frozen screen's windows don't have the app's theme
    pub dark: f32,
    /// a measure may go past its screen's edge
    pub cross: bool,
    /// sizes in scaled pixels, each screen at its own scale
    pub logical: bool,
}

/// Corners in screenshot pixels (for drawing), the drag in window pixels (to pick it up as it
/// was), size in screen pixels (scaled when that's on).
#[derive(Clone, Copy, Debug)]
struct Shape {
    i: usize,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    win: (f32, f32, f32, f32),
    size: Size,
}

/// Point and edges (left, right, top, bottom, inclusive) in screenshot pixels.
#[derive(Clone, Copy, Debug)]
struct Reach {
    i: usize,
    point: (i32, i32),
    edges: (i32, i32, i32, i32),
    size: Size,
}

/// A dragged box's size in screen pixels: on a monitor with its own screenshot, where the box
/// is all on it (`own`), the box itself at the monitor's scale, rounded - rounding its own
/// pixel rectangle outwards (right for a crop) would make the same box measure differently
/// depending on where it sits; else its screenshot corners at `step`.
fn box_size(own: bool, scale: f32, step: f32, (w, h): (f32, f32), (x0, y0, x1, y1): (i32, i32, i32, i32)) -> Size {
    if own {
        Size { w: (w * scale).round() as u32, h: (h * scale).round() as u32 }
    } else {
        Size { w: logic::screen_px(x1 - x0, step), h: logic::screen_px(y1 - y0, step) }
    }
}

struct State {
    mode: Cell<Mode>,
    tolerance: Cell<i32>,
    buttons: bool,
    unit: Unit,
    line: Color,
    dark: f32,
    cross: bool,
    logical: bool,
    aside: Aside,
    /// screenshot pixels
    point: Cell<Option<(i32, i32)>>,
    reach: Cell<Option<Reach>>,
    kept: RefCell<Vec<Shape>>,
    current: Cell<Option<Shape>>,
    /// per window, once asked (inner None: the monitor gives no size)
    mm: RefCell<Vec<Option<Option<f32>>>>,
    toast: Cell<u64>,
}

thread_local! {
    /// for the windows' own buttons
    static CURRENT: RefCell<Option<Rc<State>>> = const { RefCell::new(None) };
}

struct Measure {
    state: Rc<State>,
}

/// UI thread only.
pub(crate) fn show(ui_weak: slint::Weak<crate::AppWindow>, shot: freeze::Captured, start: Start, aside: Aside) {
    let (r, g, b) = start.line;
    let state = Rc::new(State {
        mode: Cell::new(start.mode),
        tolerance: Cell::new(start.tolerance),
        buttons: start.buttons,
        unit: start.unit,
        line: Color::from_rgb_u8(r, g, b),
        dark: start.dark,
        cross: start.cross,
        logical: start.logical,
        aside,
        point: Cell::new(None),
        reach: Cell::new(None),
        kept: RefCell::new(vec![]),
        current: Cell::new(None),
        mm: RefCell::new(vec![]),
        toast: Cell::new(0),
    });
    CURRENT.with(|c| *c.borrow_mut() = Some(state.clone()));
    let weak = ui_weak.clone();
    let fallback = Box::new(move || {
        if let Some(ui) = weak.upgrade() {
            crate::ui_state::show_message(&ui, "The Screen Ruler couldn't line the screenshot up with your screens");
        }
    });
    freeze::show(ui_weak, Rc::new(Measure { state }), shot, fallback);
}

fn with(f: impl FnOnce(&Rc<Session>, &Rc<State>)) {
    let state = CURRENT.with(|c| c.borrow().clone());
    if let (Some(session), Some(state)) = (freeze::active(), state) {
        if session.running() {
            f(&session, &state);
        }
    }
}

impl State {
    /// Bare pixels as in mockup 18 ("2320 × 368"), else with its unit.
    fn label(&self, mode: Mode, size: Size, s: &Session, i: usize) -> String {
        match self.unit {
            Unit::Px => logic::numbers(mode, size),
            unit => logic::text(mode, size, unit, self.mm(s, i)),
        }
    }

    fn scale(&self, s: &Session, i: usize) -> f32 {
        if !self.logical {
            return 1.0;
        }
        s.windows.borrow().get(i).map_or(1.0, |(w, _)| w.window().scale_factor())
    }

    fn shown(&self, s: &Session, i: usize, size: Size) -> Size {
        logic::scaled(size, self.scale(s, i))
    }

    /// Per measured pixel, so cm and inches stay the same with scaled pixels.
    fn mm(&self, s: &Session, i: usize) -> Option<f32> {
        self.screen_mm(s, i).map(|mm| mm * self.scale(s, i))
    }

    fn screen_mm(&self, s: &Session, i: usize) -> Option<f32> {
        if let Some(known) = self.mm.borrow().get(i).copied().flatten() {
            return known;
        }
        let windows = s.windows.borrow();
        let found = windows.get(i).and_then(|(w, monitor)| {
            let monitor = monitor.clone().or_else(|| w.window().with_winit_window(|win| win.current_monitor()).flatten())?;
            super::screen_size::mm_per_px(monitor.name().as_deref(), monitor.size().width)
        });
        let mut mm = self.mm.borrow_mut();
        if mm.len() <= i {
            mm.resize(i + 1, None);
        }
        mm[i] = Some(found);
        found
    }

    fn most(&self, layout: &Layout, i: usize) -> (u32, u32) {
        let screens: Vec<(u32, u32)> = (0..layout.screens.len()).map(|j| layout.pixels(j)).collect();
        logic::most(&screens, i, self.cross)
    }

    /// On the mouse's screen, or with `cross` every screen but not the gaps between them.
    fn measure(&self, s: &Session) {
        let Some(point) = self.point.get() else { return };
        let reach = {
            let layout = s.layout.borrow();
            let Some(layout) = layout.as_ref() else { return };
            let Some((i, _, _)) = layout.place(point.0, point.1) else { return };
            let (w, h, t) = (s.shot.width, s.shot.height, self.tolerance.get());
            let edges = if self.cross {
                logic::reach(w, h, point, t, |x, y| layout.place(x, y).is_some(), |x, y| s.px(x, y))
            } else {
                let b = layout.bounds(i, w, h);
                logic::reach(w, h, point, t, |x, y| x >= b.0 && x <= b.2 && y >= b.1 && y <= b.3, |x, y| s.px(x, y))
            };
            let step = layout.screens[i].step;
            let (l, r, t, b) = edges;
            // the monitor's own screenshot repeats its pixels across a share of the screenshot
            // pixels: count the edges in its own pixels
            let native = !self.cross && s.native.borrow().get(i).and_then(|n| n.as_ref()).is_some();
            let size = if native {
                let (lx, ty) = layout.at(i, l, t);
                let (rx, by) = layout.at(i, r, b);
                Size { w: (rx - lx + 1) as u32, h: (by - ty + 1) as u32 }
            } else {
                // shortcut: across screens with different scaling, the size uses this screen's scale
                Size { w: logic::screen_px(r - l + 1, step), h: logic::screen_px(b - t + 1, step) }
            };
            Reach { i, point, edges, size: self.shown(s, i, logic::capped(size, self.most(layout, i))) }
        };
        self.reach.set(Some(reach));
        self.redraw(s);
    }

    fn redraw(&self, s: &Session) {
        let mode = self.mode.get();
        let layout = s.layout.borrow();
        let Some(layout) = layout.as_ref() else { return };
        let windows = s.windows.borrow();
        let kept = self.kept.borrow();
        let current = self.current.get();
        let count = kept.len() + usize::from(current.is_some());
        for (j, (window, _)) in windows.iter().enumerate() {
            let mut bars: Vec<RulerBar> = vec![];
            let mut labels: Vec<RulerLabel> = vec![];
            if mode == Mode::Bounds {
                // the one being drawn is drawn by the window itself
                for (n, shape) in kept.iter().enumerate().filter(|(_, sh)| sh.i == j || self.cross) {
                    let (x0, y0) = layout.to_window(j, shape.x0 as f32, shape.y0 as f32);
                    let (x1, y1) = layout.to_window(j, shape.x1 as f32, shape.y1 as f32);
                    let faint = logic::style(n, kept.len() + 1) == logic::Style::Faint;
                    for d in logic::dashes(x0, y0, x1 - x0, y1 - y0, 2.0, 6.0, 4.0) {
                        bars.push(RulerBar { x: d.x, y: d.y, w: d.w, h: d.h, faint, fill: false });
                    }
                    if shape.i == j {
                        let text = self.label(mode, shape.size, s, j) + " · kept";
                        labels.push(RulerLabel { x: x0, y: (y0 - 30.0).max(4.0), text: text.into(), centered: false });
                    }
                }
                // across screens: this screen's part of the box being drawn
                if let Some(shape) = current.filter(|c| c.i != j && self.cross) {
                    let (x0, y0) = layout.to_window(j, shape.x0 as f32, shape.y0 as f32);
                    let (x1, y1) = layout.to_window(j, shape.x1 as f32, shape.y1 as f32);
                    bars.push(RulerBar { x: x0, y: y0, w: x1 - x0, h: y1 - y0, faint: false, fill: true });
                    for (x, y, w, h) in
                        [(x0, y0, x1 - x0, 2.0), (x0, y1 - 2.0, x1 - x0, 2.0), (x0, y0, 2.0, y1 - y0), (x1 - 2.0, y0, 2.0, y1 - y0)]
                    {
                        bars.push(RulerBar { x, y, w, h, faint: false, fill: false });
                    }
                }
                // the size goes on the screen of its bottom-right corner, maybe not its own
                let corner_on = |c: &Shape| layout.place(c.x1 - 1, c.y1 - 1).map_or(c.i, |p| p.0);
                if let Some(shape) = current.filter(|c| corner_on(c) == j) {
                    let (x1, y1) = layout.to_window(j, shape.x1 as f32, shape.y1 as f32);
                    let text = self.label(mode, shape.size, s, shape.i);
                    labels.push(RulerLabel { x: x1 + 8.0, y: y1 + 6.0, text: text.into(), centered: false });
                }
            } else if let Some(reach) = self.reach.get().filter(|r| r.i == j || self.cross) {
                let (l, r, t, b) = reach.edges;
                let (px, py) = (reach.point.0 as f32 + 0.5, reach.point.1 as f32 + 0.5);
                if mode != Mode::Vertical {
                    let (x1, y) = layout.to_window(j, l as f32, py);
                    let (x2, _) = layout.to_window(j, (r + 1) as f32, py);
                    bars.push(RulerBar { x: x1, y: y - 1.0, w: x2 - x1, h: 2.0, faint: false, fill: false });
                    bars.push(RulerBar { x: x1 - 1.0, y: y - 8.0, w: 2.0, h: 16.0, faint: false, fill: false });
                    bars.push(RulerBar { x: x2 - 1.0, y: y - 8.0, w: 2.0, h: 16.0, faint: false, fill: false });
                }
                if mode != Mode::Horizontal {
                    let (x, y1) = layout.to_window(j, px, t as f32);
                    let (_, y2) = layout.to_window(j, px, (b + 1) as f32);
                    bars.push(RulerBar { x: x - 1.0, y: y1, w: 2.0, h: y2 - y1, faint: false, fill: false });
                    bars.push(RulerBar { x: x - 8.0, y: y1 - 1.0, w: 16.0, h: 2.0, faint: false, fill: false });
                    bars.push(RulerBar { x: x - 8.0, y: y2 - 1.0, w: 16.0, h: 2.0, faint: false, fill: false });
                }
                if reach.i == j {
                    let (cx, cy) = layout.to_window(j, px, py);
                    let text = self.label(mode, reach.size, s, j);
                    labels.push(RulerLabel { x: cx + 12.0, y: (cy - 34.0).max(4.0), text: text.into(), centered: false });
                }
            }
            window.set_ruler_bars(ModelRc::new(VecModel::from(bars)));
            window.set_ruler_labels(ModelRc::new(VecModel::from(labels)));
            window.set_ruler_count(count as i32);
        }
    }

    fn toast(&self, s: &Session, text: &str) {
        let n = self.toast.get() + 1;
        self.toast.set(n);
        for (window, _) in s.windows.borrow().iter() {
            window.set_ruler_toast(text.into());
        }
        slint::Timer::single_shot(Duration::from_millis(1600), move || {
            with(|s, state| {
                if state.toast.get() == n {
                    for (window, _) in s.windows.borrow().iter() {
                        window.set_ruler_toast("".into());
                    }
                }
            });
        });
    }

    fn pick_mode(&self, s: &Session, i: i32) {
        let mode = Mode::from_index(i);
        if mode == self.mode.get() {
            return;
        }
        self.mode.set(mode);
        self.kept.borrow_mut().clear();
        self.current.set(None);
        self.reach.set(None);
        for (window, _) in s.windows.borrow().iter() {
            window.set_ruler_tool(mode.index());
            window.set_has_selection(false);
        }
        if let Some(ui) = s.ui_weak.upgrade() {
            ui.set_setting_ruler_mode(mode.index());
        }
        if mode != Mode::Bounds {
            self.measure(s);
        }
        self.redraw(s);
    }

    fn step_tolerance(&self, s: &Session, d: i32) {
        let t = (self.tolerance.get() + d.signum() * logic::TOLERANCE_STEP).clamp(0, logic::TOLERANCE_MAX);
        self.tolerance.set(t);
        for (window, _) in s.windows.borrow().iter() {
            window.set_ruler_tolerance(t);
        }
        if let Some(ui) = s.ui_weak.upgrade() {
            ui.set_setting_ruler_tolerance(t);
        }
        self.toast(s, &format!("Tolerance {t}"));
        self.measure(s);
    }

    /// Logical pixels. Without `cross` a drag stops at its screen's edge.
    fn drag(&self, s: &Session, i: usize, x: f32, y: f32, w: f32, h: f32) {
        let shape = {
            let layout = s.layout.borrow();
            let Some(layout) = layout.as_ref() else { return };
            let (shot_w, shot_h) = (s.shot.width, s.shot.height);
            // the box's corners in the screenshot: with `cross` they can lie past this monitor's
            // edge, on the monitor beside it
            let (mut x0, mut y0) = layout.corner(i, x, y, shot_w, shot_h);
            let (mut x1, mut y1) = layout.corner(i, x + w, y + h, shot_w, shot_h);
            if !self.cross {
                let b = layout.bounds(i, shot_w, shot_h);
                (x0, x1) = (x0.clamp(b.0, b.2 + 1), x1.clamp(b.0, b.2 + 1));
                (y0, y1) = (y0.clamp(b.1, b.3 + 1), y1.clamp(b.1, b.3 + 1));
            }
            let step = layout.screens[i].step;
            // on a monitor with its own screenshot the box is counted in its own pixels (and is
            // kept as it was dragged); native_rect checks that the box is all on this monitor
            let own = !self.cross && s.native.borrow().get(i).and_then(|n| n.as_ref()).is_some();
            let own = own && layout.native_rect(i, x, y, w, h).is_some();
            let size = box_size(own, layout.screens[i].scale, step, (w, h), (x0, y0, x1, y1));
            Shape { i, x0, y0, x1, y1, win: (x, y, w, h), size: self.shown(s, i, logic::capped(size, self.most(layout, i))) }
        };
        self.current.set(Some(shape));
        self.redraw(s);
    }

    /// A press on a kept box swaps it with the one being edited (issue #56). False when none is under it.
    fn grab(&self, s: &Session, i: usize, x: f32, y: f32) -> bool {
        let found = {
            let layout = s.layout.borrow();
            let Some(layout) = layout.as_ref() else { return false };
            let kept = self.kept.borrow();
            kept.iter()
                .rposition(|sh| {
                    let (x0, y0) = layout.to_window(i, sh.x0 as f32, sh.y0 as f32);
                    let (x1, y1) = layout.to_window(i, sh.x1 as f32, sh.y1 as f32);
                    sh.i == i && x >= x0 && x <= x1 && y >= y0 && y <= y1
                })
                .map(|n| (n, kept[n].win))
        };
        let Some((n, (x, y, w, h))) = found else { return false };
        let shape = self.kept.borrow_mut().remove(n);
        if let Some(current) = self.current.replace(Some(shape)) {
            self.kept.borrow_mut().insert(n, current);
        }
        for (j, (window, _)) in s.windows.borrow().iter().enumerate() {
            window.set_has_selection(j == i);
            if j == i {
                window.set_sel_x(x);
                window.set_sel_y(y);
                window.set_sel_w(w);
                window.set_sel_h(h);
            }
        }
        self.redraw(s);
        true
    }

    /// Shift-click: keeps the box on the screen to draw another.
    fn keep(&self, s: &Session) {
        let Some(current) = self.current.get() else { return };
        if !logic::room_to_keep(self.kept.borrow().len()) {
            self.toast(s, "3 is the most");
            return;
        }
        self.kept.borrow_mut().push(current);
        self.current.set(None);
        for (window, _) in s.windows.borrow().iter() {
            window.set_has_selection(false);
        }
        self.redraw(s);
    }

    fn copy(&self, s: &Session) {
        let mode = self.mode.get();
        let (sizes, i): (Vec<Size>, usize) = if mode == Mode::Bounds {
            let mut shapes = self.kept.borrow().clone();
            shapes.extend(self.current.get());
            (shapes.iter().map(|sh| sh.size).collect(), shapes.last().map(|sh| sh.i).unwrap_or(0))
        } else {
            match self.reach.get() {
                Some(r) => (vec![r.size], r.i),
                None => (vec![], 0),
            }
        };
        if sizes.is_empty() {
            self.toast(s, if mode == Mode::Bounds { "Drag a box first" } else { "Move over what to measure first" });
            return;
        }
        let mm = self.mm(s, i);
        let text = if sizes.len() > 1 { logic::text_all(mode, &sizes, self.unit, mm) } else { logic::text(mode, sizes[0], self.unit, mm) };
        crate::ui_state::copy_text_async(text);
        if let Some(ui) = s.ui_weak.upgrade() {
            super::record(&ui, mode, &sizes, mm);
        }
        self.finish(s);
    }

    fn finish(&self, s: &Session) {
        if s.end() {
            self.end(s);
        }
    }

    fn end(&self, s: &Session) {
        CURRENT.with(|c| c.borrow_mut().take());
        if let Some(ui) = s.ui_weak.upgrade() {
            super::save_settings(&ui);
        }
        freeze::come_back(s.ui_weak.clone(), self.aside);
    }
}

impl Toy for Measure {
    fn reads_codes(&self) -> Option<(&'static str, &'static str, bool)> {
        Some(("Screen Ruler", "Esc to leave", true))
    }

    fn window_created(&self, window: &FreezePickerWindow, i: usize) {
        let st = &self.state;
        window.global::<crate::Skin>().set_dark_t(st.dark);
        window.set_text_mode(false);
        window.set_ruler_mode(true);
        window.set_ruler_tool(st.mode.get().index());
        window.set_ruler_line(st.line);
        window.set_ruler_tolerance(st.tolerance.get());
        window.set_ruler_buttons(st.buttons);
        window.on_ruler_tool_picked(|m| with(|s, st| st.pick_mode(s, m)));
        window.on_ruler_tolerance_step(|d| with(|s, st| st.step_tolerance(s, d)));
        window.on_ruler_copy(|| with(|s, st| st.copy(s)));
        window.on_ruler_keep(|| with(|s, st| st.keep(s)));
        window.on_ruler_box(move |x, y, w, h, _done| with(|s, st| st.drag(s, i, x, y, w, h)));
        window.on_ruler_grab(move |x, y| {
            let mut grabbed = false;
            with(|s, st| grabbed = st.grab(s, i, x, y));
            grabbed
        });
    }

    fn pointer(&self, s: &Rc<Session>, point: (i32, i32)) {
        if self.state.mode.get() != Mode::Bounds {
            self.state.point.set(Some(point));
            self.state.measure(s);
        }
    }

    /// Bounds draws with drags instead.
    fn click(&self, s: &Rc<Session>, _i: usize, _x: f32, _y: f32) {
        if self.state.mode.get() != Mode::Bounds {
            self.state.copy(s);
        }
    }

    fn nudge(&self, s: &Rc<Session>, dx: i32, dy: i32) {
        let st = &self.state;
        if st.mode.get() == Mode::Bounds {
            return;
        }
        let (w, h) = (s.shot.width, s.shot.height);
        let moved = {
            let layout = s.layout.borrow();
            let Some(layout) = layout.as_ref() else { return };
            let start = st.point.get().unwrap_or_else(|| {
                let r = layout.screens[0].rect;
                layout.pixel(0, (r.w / layout.screens[0].unit) / 2.0, (r.h / layout.screens[0].unit) / 2.0, w, h)
            });
            layout.nudge(start, dx, dy, w, h).unwrap_or(start)
        };
        st.point.set(Some(moved));
        st.measure(s);
    }

    fn enter(&self, s: &Rc<Session>) {
        self.state.copy(s);
    }

    fn cancelled(&self, s: &Rc<Session>) {
        self.state.end(s);
    }

    fn gave_up(&self, s: &Rc<Session>) {
        self.state.end(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_measures_the_same_at_whole_and_fractional_positions() {
        // a 10 px box on a 100 % monitor with its own screenshot: 10 px at whole and at
        // fractional positions (its rounded shared corners differ, its size does not)
        assert_eq!(box_size(true, 1.0, 1.25, (10.0, 10.0), (12, 12, 25, 25)).w, 10);
        assert_eq!(box_size(true, 1.0, 1.25, (10.0, 10.0), (13, 13, 25, 25)).w, 10);
        assert_eq!(box_size(true, 1.0, 1.25, (10.0, 10.0), (12, 12, 26, 26)).h, 10);
        // a 150 % monitor: 15 of its pixels, and a fractional one rounds
        assert_eq!(box_size(true, 1.5, 1.0, (10.0, 10.0), (0, 0, 15, 15)).w, 15);
        assert_eq!(box_size(true, 1.5, 1.0, (1.5, 1.5), (0, 0, 2, 2)).w, 2);
        // the shared screenshot: the corners at the step
        assert_eq!(box_size(false, 1.0, 1.25, (10.0, 10.0), (2, 0, 10, 10)).w, logic::screen_px(8, 1.25));
    }
}
