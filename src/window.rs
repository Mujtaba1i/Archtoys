//! The main window: its size limits, and its own frame on GNOME (Wayland).
//! Since v1.0.0 the sidebar slides inside the window: its width never changes.

use crate::ui_state::to_physical;
use crate::AppWindow;
use slint::winit_030::{winit, WinitWindowAccessor};
use slint::ComponentHandle;

/// The window's smallest size (no largest: it can be maximized), once the
/// window exists. Each show: on Wayland a hidden window is destroyed and the
/// next show makes a new one, which Slint gives no limits again (v1.0.1: the
/// window could be shrunk to nothing after it came back from the tray).
pub(crate) fn apply_constraints_when_up(ui: &AppWindow) {
    let weak = ui.as_weak();
    let started = slint::spawn_local(async move {
        let Some(ui) = weak.upgrade() else { return };
        if ui.window().winit_window().await.is_ok() {
            apply_constraints(&ui);
        }
    });
    if let Err(err) = started {
        eprintln!("window: can't set the smallest size once the window is up: {err:?}");
    }
}

/// In physical pixels with Slint's scale factor (see `ui_state::to_physical`).
fn apply_constraints(ui: &AppWindow) {
    let scale = ui.window().scale_factor();
    let limit = |w: f64, h: f64| {
        let size = to_physical((w as f32, h as f32), scale);
        winit::dpi::PhysicalSize::new(size.width, size.height)
    };
    ui.window().with_winit_window(|window| {
        window.set_min_inner_size(Some(limit(crate::WINDOW_MIN_WIDTH, crate::WINDOW_MIN_HEIGHT)));
        window.set_max_inner_size(None::<winit::dpi::PhysicalSize<u32>>);
        window.set_resizable(true);
    });
}

/// The bar at the top is being dragged: the desktop moves the window (and
/// still snaps it).
/// GNOME on Wayland draws no title bar for apps, so winit drew its own above
/// Archtoys' bar (two bars). There Archtoys asks for no frame and its bar gets
/// the window buttons (v1.0.0). KDE keeps KWin's bar, like every KDE app, and
/// GNOME on X11 keeps the frame GNOME draws.
pub(crate) fn own_frame() -> bool {
    crate::picker::on_wayland() && crate::gnome::on_gnome()
}

pub(crate) fn minimize(ui: &AppWindow) {
    ui.window().with_winit_window(|window| window.set_minimized(true));
}

pub(crate) fn toggle_maximized(ui: &AppWindow) {
    ui.window().with_winit_window(|window| window.set_maximized(!window.is_maximized()));
}

/// Close, as the desktop's close button would: to the tray, or quit (main.rs decides).
pub(crate) fn close(ui: &AppWindow) {
    let _ = ui.window().dispatch_event_with_result(slint::platform::WindowEvent::CloseRequested);
}

/// A press on an edge or corner (shell.slint's ResizeEdges): the desktop resizes the window.
pub(crate) fn start_resize(ui: &AppWindow, edge: i32) {
    use slint::winit_030::winit::window::ResizeDirection as D;
    let direction = match edge {
        0 => D::North,
        1 => D::South,
        2 => D::West,
        3 => D::East,
        4 => D::NorthWest,
        5 => D::NorthEast,
        6 => D::SouthWest,
        _ => D::SouthEast,
    };
    ui.window().with_winit_window(|window| {
        if let Err(err) = window.drag_resize_window(direction) {
            eprintln!("window: can't resize it: {err}");
        }
    });
    // as after a move: the desktop has the mouse now
    let ui = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
        if let Some(ui) = ui.upgrade() {
            let _ = ui.window().dispatch_event_with_result(slint::platform::WindowEvent::PointerExited);
        }
    });
}

pub(crate) fn start_move(ui: &AppWindow) {
    ui.window().with_winit_window(|window| {
        if let Err(err) = window.drag_window() {
            eprintln!("window: can't move it: {err}");
        }
    });
    // The desktop takes the mouse for the move, so Archtoys never hears the
    // button go up: the bar would keep the mouse and treat the next press
    // anywhere in the window as a drag of the bar. Let go of it (after this
    // event, as Slint is still handling it).
    let ui = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
        if let Some(ui) = ui.upgrade() {
            let _ = ui.window().dispatch_event_with_result(slint::platform::WindowEvent::PointerExited);
        }
    });
}

/// How many screens there are (the same place counted once, like the frozen screen does).
pub(crate) fn screen_count(ui: &AppWindow) -> usize {
    let monitors = ui.window().with_winit_window(|w| w.available_monitors().collect::<Vec<_>>()).unwrap_or_default();
    crate::freeze::one_per_place(monitors, |m| (m.position(), m.size())).len().max(1)
}

/// A small panel (Awake's, Image Resizer's) closes when the user clicks
/// elsewhere: when its window loses the focus it had.
pub(crate) fn close_when_unfocused(window: &slint::Window, close: std::rc::Rc<dyn Fn()>) {
    let mut had_focus = false;
    window.on_winit_window_event(move |_, event| {
        if let winit::event::WindowEvent::Focused(focused) = event {
            if *focused {
                had_focus = true;
            } else if had_focus {
                had_focus = false;
                // not while winit is still handling the event
                let close = close.clone();
                slint::Timer::single_shot(std::time::Duration::ZERO, move || close());
            }
        }
        slint::winit_030::EventResult::Propagate
    });
}
