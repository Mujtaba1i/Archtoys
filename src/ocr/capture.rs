//! Text Extractor's capture on the frozen screen (`freeze.rs`): reads the dragged area off the UI thread.
//! Screenshot to clipboard is the same capture in screenshot mode: the area is copied as a picture, never saved.

use crate::freeze::{self, Session, Toy};
use crate::picker::PICKER_ACTIVE;
use crate::ui_state::{hide_window, show_window};
use crate::{AppWindow, FreezePickerWindow, TextBox};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::Ordering;

/// The main window is hidden (see-through on KDE) during a capture so the text behind it can be read.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TextRestore {
    hidden: bool,
    faded: bool,
    /// "Open" was clicked
    raise: bool,
}

/// UI thread only.
pub(crate) fn start(ui: &AppWindow) {
    start_mode(ui, false);
}

/// UI thread only. Its Home switch only binds the hotkey: `archtoys --screenshot` always works.
pub(crate) fn start_screenshot(ui: &AppWindow) {
    start_mode(ui, true);
}

fn start_mode(ui: &AppWindow, screenshot: bool) {
    if PICKER_ACTIVE.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return; // a pick or a capture is already running
    }
    crate::diagnostics::set_picker(if screenshot { "screenshot" } else { "text capture" });
    let visible = ui.window().is_visible() && !ui.window().is_minimized();
    // "Stay minimized": nothing to bring back afterwards
    let minimize = visible && !screenshot && ui.get_setting_text_stay_minimized();
    if minimize {
        ui.window().set_minimized(true);
    }
    let faded = visible
        && !minimize
        && crate::kwin::available()
        && crate::kwin::set_main_window_opacity(0.0)
            .map_err(|err| eprintln!("text capture: couldn't fade the window ({err}), hiding it"))
            .is_ok();
    if visible && !faded && !minimize {
        hide_window(ui);
    }
    let restore = TextRestore { hidden: visible && !faded && !minimize, faded, raise: false };
    let ui_weak = ui.as_weak();
    let wayland = crate::picker::on_wayland();
    std::thread::spawn(move || {
        if visible {
            // give the desktop a moment to take the window off the screen
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        let shot = crate::picker::take_screenshot(wayland);
        let _ = slint::invoke_from_event_loop(move || match shot {
            Ok(shot) => show(ui_weak, shot, restore, screenshot),
            Err(err) => {
                eprintln!("text capture: {err}");
                if let Some(ui) = ui_weak.upgrade() {
                    let who = if screenshot { "Screenshot to clipboard" } else { "Text Extractor" };
                    crate::ui_state::show_message(&ui, &format!("{who} couldn't take a screenshot"));
                }
                end(ui_weak, restore);
            }
        });
    });
}

/// Safe to call from any thread.
fn end(ui_weak: slint::Weak<AppWindow>, restore: TextRestore) {
    let result = slint::invoke_from_event_loop(move || {
        freeze::release_window();
        CURRENT.with(|c| c.borrow_mut().take());
        // KDE Wayland: only KWin can raise the window, and that also undoes the fade and "Stay minimized"
        let kwin_raise = restore.raise && crate::kwin::available();
        if restore.faded || kwin_raise {
            let result = if kwin_raise { crate::kwin::raise_main_window() } else { crate::kwin::set_main_window_opacity(1.0) };
            if let Err(err) = result {
                eprintln!("text capture: couldn't bring the window back ({err})");
            }
        } else if restore.hidden {
            if let Some(ui) = ui_weak.upgrade() {
                show_window(&ui);
            }
        }
        PICKER_ACTIVE.store(false, Ordering::SeqCst);
        if restore.raise {
            if let Some(ui) = ui_weak.upgrade() {
                crate::bring_to_front(&ui);
            }
        }
        slint::Timer::single_shot(std::time::Duration::from_millis(500), crate::ui_state::return_free_memory);
    });
    if result.is_err() {
        PICKER_ACTIVE.store(false, Ordering::SeqCst);
    }
}

thread_local! {
    /// Where the reader thread's result lands (UI thread only: an Rc can't cross threads).
    static CURRENT: RefCell<Option<Rc<State>>> = const { RefCell::new(None) };
}

/// UI thread only.
fn show(ui_weak: slint::Weak<AppWindow>, shot: freeze::Captured, restore: TextRestore, screenshot: bool) {
    let weak = ui_weak.clone();
    let fallback = Box::new(move || {
        if let Some(ui) = weak.upgrade() {
            let who = if screenshot { "Screenshot to clipboard" } else { "Text Extractor" };
            crate::ui_state::show_message(&ui, &format!("{who} couldn't line the screenshot up with your screens"));
        }
    });
    let state = Rc::new(State::default());
    CURRENT.with(|c| *c.borrow_mut() = Some(state.clone()));
    let toy = Rc::new(TextCapture { restore, state, screenshot });
    freeze::show(ui_weak, toy, shot, fallback);
}

/// `generation` drops a reading of an older selection (the user dragged again meanwhile).
#[derive(Default)]
struct LastRead {
    generation: u64,
    /// with the text's height in screen pixels
    reading: Option<(crate::ocr::Reading, u32)>,
    /// RGBA, width, height
    crop: Option<(std::sync::Arc<Vec<u8>>, u32, u32)>,
}

#[derive(Default)]
struct State {
    text: RefCell<LastRead>,
    open_app: Cell<bool>,
}

struct TextCapture {
    restore: TextRestore,
    state: Rc<State>,
    screenshot: bool,
}

/// Where a crop sat in the shared screenshot: its top-left (it may lie between pixels), and how
/// many shared screenshot pixels one of its pixels is: 1, or the monitor's `step` for its own.
#[derive(Clone, Copy)]
struct At {
    x: f32,
    y: f32,
    unit: f32,
}

/// RGBA pixels and where they sat.
struct Crop {
    rgba: Vec<u8>,
    w: u32,
    h: u32,
    at: At,
}

fn crop(s: &Session, i: usize, x: f32, y: f32, w: f32, h: f32) -> Option<Crop> {
    let layout = s.layout.borrow();
    let layout = layout.as_ref()?;
    let native = s.native.borrow();
    // A monitor with its own screenshot (mixed scaling): crop its own pixels, the screen's own
    // pixels, not the shared screenshot's resampled ones. A selection that reaches past this
    // monitor (the arrow keys move it over) is only in the shared screenshot.
    if let Some(n) = native.get(i).and_then(|n| n.as_ref()) {
        if let Some((x0, y0, x1, y1)) = layout.native_rect(i, x, y, w, h) {
            let shot = &n.shot;
            let (cw, ch) = ((x1 - x0) as u32, (y1 - y0) as u32);
            let mut rgba = vec![0u8; (cw * ch * 4) as usize];
            for row in 0..ch {
                let src = (((y0 as u32 + row) * shot.width + x0 as u32) * 4) as usize;
                let dst = (row * cw * 4) as usize;
                rgba[dst..dst + (cw * 4) as usize].copy_from_slice(&shot.rgba[src..src + (cw * 4) as usize]);
            }
            let (x, y) = layout.native_to_shared(i, x0, y0);
            return Some(Crop { rgba, w: cw, h: ch, at: At { x, y, unit: layout.screens[i].step } });
        }
    }
    // the rectangle's corners: they can lie on or past this monitor's edge (only the screenshot clamps)
    let (gx0, gy0) = layout.corner(i, x, y, s.shot.width, s.shot.height);
    // the start corner can be the screenshot's width or height (a box at its far edge)
    let (gx0, gy0) = (gx0.min(s.shot.width as i32 - 1), gy0.min(s.shot.height as i32 - 1));
    let (gx1, gy1) = layout.corner(i, x + w, y + h, s.shot.width, s.shot.height);
    let (cw, ch) = ((gx1 - gx0).max(1) as u32, (gy1 - gy0).max(1) as u32);
    let mut rgba = vec![0u8; (cw * ch * 4) as usize];
    for row in 0..ch {
        let src = (((gy0 as u32 + row) * s.shot.width + gx0 as u32) * 4) as usize;
        let dst = (row * cw * 4) as usize;
        rgba[dst..dst + (cw * 4) as usize].copy_from_slice(&s.shot.rgba[src..src + (cw * 4) as usize]);
    }
    Some(Crop { rgba, w: cw, h: ch, at: At { x: gx0 as f32, y: gy0 as f32, unit: 1.0 } })
}

impl State {
    fn finish(&self, s: &Session, restore: TextRestore) {
        if s.end() {
            end(s.ui_weak.clone(), TextRestore { raise: self.open_app.get(), ..restore });
        }
    }

    /// UI thread.
    fn reading_done(
        &self,
        s: &Session,
        restore: TextRestore,
        i: usize,
        generation: u64,
        at: At,
        result: Result<crate::ocr::Reading, String>,
    ) {
        if self.text.borrow().generation != generation {
            return; // a newer selection
        }
        let Some(ui) = s.ui_weak.upgrade() else { return };
        let windows = s.windows.borrow();
        let Some((window, _)) = windows.get(i) else { return };
        let reading = match result {
            Ok(reading) if !reading.text.trim().is_empty() => reading,
            Ok(_) => {
                window.set_busy_text("No text found here. Drag again, or Esc".into());
                return;
            }
            Err(err) => {
                eprintln!("text capture: {err}");
                window.set_busy_text(format!("Couldn't read it: {err}").into());
                return;
            }
        };
        window.set_busy(false);
        let offer = crate::fontfind::page::offer(&reading);
        window.set_font_ok(offer.is_ok());
        window.set_font_why(offer.err().unwrap_or_default().into());
        if let Some(note) = &reading.note {
            window.set_text_note(note.into());
            let weak = window.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_secs(6), move || {
                if let Some(w) = weak.upgrade() {
                    w.set_text_note("".into());
                }
            });
        }

        let layout = s.layout.borrow();
        if let Some(layout) = layout.as_ref() {
            let boxes: Vec<TextBox> = reading
                .boxes
                .iter()
                .map(|&(bx, by, bw, bh)| {
                    let (wx, wy) = layout.to_window(i, at.x + bx * at.unit, at.y + by * at.unit);
                    let (wx2, wy2) = layout.to_window(i, at.x + (bx + bw) * at.unit, at.y + (by + bh) * at.unit);
                    TextBox { x: wx, y: wy, w: wx2 - wx, h: wy2 - wy }
                })
                .collect();
            window.set_words(ModelRc::new(VecModel::from(boxes)));
        }
        // in screen pixels: the crop is the screen's own pixels on a monitor with its own
        // screenshot, else the shared screenshot's (which can have more pixels than the screen)
        let step = layout.as_ref().and_then(|l| l.screens.get(i)).map(|sc| sc.step).unwrap_or(1.0).max(0.01);
        drop(layout);
        let size_px = (reading.size * at.unit / step).round() as u32;

        // only what is copied or opened goes to the history
        if ui.get_setting_text_tools() {
            window.set_tools_info(format!("{} · {}% sure", reading.language, reading.sure).into());
            window.set_tools(true);
            self.text.borrow_mut().reading = Some((reading, size_px));
        } else {
            crate::ocr::copy(&reading.text);
            let crop = self.text.borrow().crop.clone();
            crate::ocr::add_reading(&ui, &reading, size_px, crop.as_ref().map(|(p, w, h)| (p.as_slice(), *w, *h)));
            drop(windows);
            self.finish(s, restore);
        }
    }
}

impl Toy for TextCapture {
    /// Not the Screenshot to clipboard Micro-toy: it copies the area at once.
    fn reads_codes(&self) -> Option<(&'static str, &'static str, bool)> {
        (!self.screenshot).then_some(("Text Extractor", "Drag over the text to read, Esc to leave", true))
    }

    fn window_created(&self, window: &FreezePickerWindow, _i: usize) {
        window.set_text_mode(true);
        if self.screenshot {
            window.set_quick_copy(true);
        }
    }

    fn region_started(&self, s: &Rc<Session>) {
        self.state.text.borrow_mut().generation += 1;
        self.state.text.borrow_mut().reading = None;
        for (window, _) in s.windows.borrow().iter() {
            window.set_words(ModelRc::default());
            window.set_tools(false);
            window.set_busy(false);
        }
    }

    fn region_done(&self, s: &Rc<Session>, i: usize, x: f32, y: f32, w: f32, h: f32) {
        let Some(Crop { rgba: crop, w: cw, h: ch, at }) = crop(s, i, x, y, w, h) else { return };
        if self.screenshot {
            crate::ui_state::copy_image_async(crop, cw, ch);
            self.state.finish(s, self.restore);
            return;
        }
        let crop = std::sync::Arc::new(crop);
        let generation = {
            let mut text = self.state.text.borrow_mut();
            text.generation += 1;
            text.crop = Some((crop.clone(), cw, ch));
            text.generation
        };
        if let Some((window, _)) = s.windows.borrow().get(i) {
            window.set_busy_text("Reading…".into());
            window.set_busy(true);
        }
        let keep_lines = s.ui_weak.upgrade().is_some_and(|ui| ui.get_setting_text_keep_lines());
        let window_weak = s.windows.borrow().get(i).map(|(w, _)| w.as_weak());
        let (tx, rx) = std::sync::mpsc::channel::<Result<crate::ocr::Reading, String>>();
        let restore = self.restore;
        std::thread::spawn(move || {
            let status = |text: String| {
                if let Some(w) = window_weak.clone() {
                    let _ = w.upgrade_in_event_loop(move |w| w.set_busy_text(text.into()));
                }
            };
            let _ = tx.send(crate::ocr::recognize(&crop, cw, ch, keep_lines, &status));
            let _ = slint::invoke_from_event_loop(move || {
                let state = CURRENT.with(|c| c.borrow().clone());
                let (Some(session), Some(state), Ok(result)) = (freeze::active(), state, rx.recv()) else { return };
                if session.running() {
                    state.reading_done(&session, restore, i, generation, at, result);
                }
            });
        });
    }

    /// `action`: "copy", "line", "font" or "open".
    fn tool(&self, s: &Rc<Session>, action: &str) {
        let Some((reading, size_px)) = self.state.text.borrow().reading.clone() else { return };
        if action == "font" {
            let crop = self.state.text.borrow().crop.clone();
            if let (Some(ui), Some((rgba, w, h))) = (s.ui_weak.upgrade(), crop) {
                if crate::fontfind::page::offer(&reading).is_ok() {
                    crate::fontfind::page::find_from_capture(&ui, &reading, size_px, &rgba, w, h);
                    self.state.open_app.set(true);
                    self.state.finish(s, self.restore);
                }
            }
            return;
        }
        if let Some(ui) = s.ui_weak.upgrade() {
            let crop = self.state.text.borrow().crop.clone();
            crate::ocr::add_reading(&ui, &reading, size_px, crop.as_ref().map(|(p, w, h)| (p.as_slice(), *w, *h)));
        }
        match action {
            "copy" => crate::ocr::copy(&reading.text),
            "line" => crate::ocr::copy(&reading.one_line),
            _ => {
                if let Some(ui) = s.ui_weak.upgrade() {
                    ui.invoke_go(2);
                    crate::ocr::open_entry(&ui, 0);
                }
                // raised once the capture has ended
                self.state.open_app.set(true);
            }
        }
        self.state.finish(s, self.restore);
    }

    fn cancelled(&self, s: &Rc<Session>) {
        end(s.ui_weak.clone(), TextRestore { raise: self.state.open_app.get(), ..self.restore });
    }

    fn gave_up(&self, s: &Rc<Session>) {
        end(s.ui_weak.clone(), self.restore);
    }
}
