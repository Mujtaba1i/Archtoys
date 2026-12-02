//! System tray icon (StatusNotifierItem) with Open / Quit and Awake's
//! choices. Its dot takes the selected color. A click opens Awake's panel.
//! On GNOME without an AppIndicator host, the Archtoys helper shows the same
//! icon and menu (gnome.rs): it gets the icon as a file, and the menu's state.

use crate::color::Rgb;
use crate::AppWindow;
use image::ImageFormat;
use ksni::blocking::Handle;
use ksni::menu::{CheckmarkItem, StandardItem, SubMenu};
use ksni::{Icon, MenuItem, Tray};
use std::cell::RefCell;
use std::sync::OnceLock;

/// The tray icon without its dot (blue brackets, the A with the ring cut
/// around where the dot goes), 64 x 64. Made from packaging/archtoys-tray.svg.
const BASE_PNG: &[u8] = include_bytes!("../packaging/archtoys-tray-base-64.png");
/// Where the dot goes on that image, in pixels: centre and radius.
const DOT: (f32, f32, f32) = (40.54, 40.83, 2.8);
/// A thin dark outline, so a light dot (yellow) stays visible on a light panel.
const OUTLINE: f32 = 1.0;
const OUTLINE_RGB: Rgb = (0x14, 0x14, 0x18);

thread_local! {
    /// The running tray, to recolor its dot. UI thread only.
    static HANDLE: RefCell<Option<Handle<AppTray>>> = const { RefCell::new(None) };
    /// What the GNOME helper's icon shows: the dot, Awake's time left, Keep the screen on.
    static GNOME: RefCell<(Rgb, Option<String>, bool)> = const { RefCell::new(((0xff, 0x2e, 0x93), None, true)) };
    /// The icon file the GNOME helper shows now (replaced when the dot changes).
    static GNOME_ICON: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
    static GNOME_SEND: slint::Timer = slint::Timer::default();
}

/// Sends the GNOME helper what the tray shows, when it runs: once it rests
/// for a moment (a pick changes the dot with every pixel the mouse is over).
fn to_gnome(change: impl FnOnce(&mut (Rgb, Option<String>, bool))) {
    GNOME.with(|g| change(&mut g.borrow_mut()));
    if crate::gnome::active() {
        GNOME_SEND.with(|t| t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(300), resend));
    }
}

/// The GNOME helper's icon and menu, again (also when it says hello).
pub fn resend() {
    if !crate::gnome::active() {
        return;
    }
    let (dot, awake, screen) = GNOME.with(|g| g.borrow().clone());
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from) else { return };
    // a new name for each color: GNOME keeps a loaded icon file in its cache
    let path = dir.join(format!("archtoys-tray-{:02x}{:02x}{:02x}.png", dot.0, dot.1, dot.2));
    if !path.exists() {
        let Some((width, height, rgba)) = dotted(dot) else { return };
        if let Err(err) = image::save_buffer(&path, &rgba, width, height, image::ExtendedColorType::Rgba8) {
            eprintln!("tray: couldn't write the icon for GNOME: {err}");
            return;
        }
    }
    GNOME_ICON.with(|old| {
        let mut old = old.borrow_mut();
        if let Some(previous) = old.replace(path.clone()).filter(|p| *p != path) {
            std::fs::remove_file(previous).ok();
        }
    });
    crate::gnome::set_tray(path, awake.unwrap_or_default(), screen);
}

/// Keeps the tray's handle so `set_dot` can reach it.
pub fn install(handle: Handle<AppTray>) {
    HANDLE.with(|h| *h.borrow_mut() = Some(handle));
}

/// Awake's line in the menu: "1:25 left" while it runs, None when it's off.
pub fn set_awake(left: Option<String>) {
    HANDLE.with(|h| {
        if let Some(handle) = h.borrow().as_ref() {
            handle.update(|tray| tray.awake = left.clone());
        }
    });
    to_gnome(|g| g.1 = left);
}

/// Awake's "Keep the screen on", as the tray's checkmark.
pub fn set_awake_screen(on: bool) {
    HANDLE.with(|h| {
        if let Some(handle) = h.borrow().as_ref() {
            handle.update(|tray| tray.awake_screen = on);
        }
    });
    to_gnome(|g| g.2 = on);
}

/// Gives the tray dot the selected color.
pub fn set_dot(rgb: Rgb) {
    HANDLE.with(|h| {
        if let Some(handle) = h.borrow().as_ref() {
            handle.update(|tray| tray.dot = rgb);
        }
    });
    to_gnome(|g| g.0 = rgb);
}

fn base() -> Option<&'static (u32, u32, Vec<u8>)> {
    static BASE: OnceLock<Option<(u32, u32, Vec<u8>)>> = OnceLock::new();
    BASE.get_or_init(|| match image::load_from_memory_with_format(BASE_PNG, ImageFormat::Png) {
        Ok(img) => {
            let rgba = img.into_rgba8();
            Some((rgba.width(), rgba.height(), rgba.into_raw()))
        }
        Err(err) => {
            eprintln!("tray: failed to decode the icon: {err:?}");
            None
        }
    })
    .as_ref()
}

/// The base image with the dot drawn on it, as ARGB (what the tray wants).
fn icon_with_dot(dot: Rgb) -> Vec<Icon> {
    let Some((width, height, mut pixels)) = dotted(dot) else { return vec![] };
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.rotate_right(1); // rgba -> argb
    }
    vec![Icon { width: width as i32, height: height as i32, data: pixels }]
}

/// The base image with the dot drawn on it: width, height, RGBA.
fn dotted(dot: Rgb) -> Option<(u32, u32, Vec<u8>)> {
    let (width, height, rgba) = base()?;
    let mut pixels = rgba.clone();
    let (cx, cy, r) = DOT;
    for y in 0..*height {
        for x in 0..*width {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            // coverage of the whole disc (dot + outline), and of the dot alone; 1 px soft edge
            let disc = (r + OUTLINE + 0.5 - d).clamp(0.0, 1.0);
            if disc <= 0.0 {
                continue;
            }
            let inner = (r + 0.5 - d).clamp(0.0, 1.0);
            let mix = |a: u8, b: u8| (a as f32 * inner + b as f32 * (1.0 - inner)).round() as u8;
            let color = [mix(dot.0, OUTLINE_RGB.0), mix(dot.1, OUTLINE_RGB.1), mix(dot.2, OUTLINE_RGB.2)];
            let i = ((y * width + x) * 4) as usize;
            let under = &mut pixels[i..i + 4];
            let alpha = under[3] as f32 / 255.0;
            let out_alpha = disc + alpha * (1.0 - disc);
            for c in 0..3 {
                let value = (color[c] as f32 * disc + under[c] as f32 * alpha * (1.0 - disc)) / out_alpha.max(1e-6);
                under[c] = value.round() as u8;
            }
            under[3] = (out_alpha * 255.0).round() as u8;
        }
    }
    Some((*width, *height, pixels))
}

pub struct AppTray {
    pub ui: slint::Weak<AppWindow>,
    /// The selected color, shown as the dot.
    pub dot: Rgb,
    /// Awake's time left while it runs ("1:25 left").
    pub awake: Option<String>,
    /// Awake keeps the screen on too (its checkmark).
    pub awake_screen: bool,
}

impl Tray for AppTray {
    fn id(&self) -> String {
        "archtoys-color-picker".into()
    }

    fn title(&self) -> String {
        "Archtoys Color Picker".into()
    }

    // No themed icon name: the panel would draw the installed icon and never the
    // colored dot.
    fn icon_name(&self) -> String {
        String::new()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        icon_with_dot(self.dot)
    }

    // a click: Awake's small window over the tray (Open Archtoys is in it)
    fn activate(&mut self, x: i32, y: i32) {
        let _ = self.ui.upgrade_in_event_loop(move |_ui| {
            crate::awake::toggle_panel(x, y);
        });
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items = vec![
            StandardItem {
                label: "Open".into(),
                activate: Box::new(|this: &mut AppTray| {
                    let _ = this.ui.upgrade_in_event_loop(|ui: AppWindow| {
                        crate::ui_state::show_window(&ui);
                    });
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Extract text".into(),
                activate: Box::new(|this: &mut AppTray| {
                    let _ = this.ui.upgrade_in_event_loop(|ui: AppWindow| {
                        crate::ocr::start_capture(&ui);
                    });
                }),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
        ];
        items.extend(self.awake_items());
        items.push(ksni::MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|_this: &mut AppTray| {
                    let _ = slint::invoke_from_event_loop(|| {
                        slint::quit_event_loop().ok();
                    });
                }),
                ..Default::default()
            }
            .into(),
        );
        items
    }
}

/// Runs `f` on the UI thread.
fn on_ui(this: &AppTray, f: impl FnOnce() + Send + 'static) {
    let _ = this.ui.upgrade_in_event_loop(move |_ui: AppWindow| f());
}

impl AppTray {
    /// Awake in the plain tray menu: where its panel can't open, the same choices.
    fn awake_items(&self) -> Vec<MenuItem<Self>> {
        let lengths = ["15 minutes", "30 minutes", "1 hour", "2 hours", "4 hours", "8 hours", "Until turned off"];
        let choices: Vec<MenuItem<Self>> = lengths
            .iter()
            .enumerate()
            .map(|(i, label)| {
                StandardItem {
                    label: (*label).into(),
                    activate: Box::new(move |this: &mut AppTray| on_ui(this, move || crate::awake::tray_start(i as i32))),
                    ..Default::default()
                }
                .into()
            })
            .collect();
        let mut items: Vec<MenuItem<Self>> = Vec::new();
        if let Some(left) = &self.awake {
            items.push(StandardItem { label: format!("Awake: {left}"), enabled: false, ..Default::default() }.into());
        }
        items.push(SubMenu { label: "Keep awake".into(), submenu: choices, ..Default::default() }.into());
        if self.awake.is_some() {
            items.push(
                StandardItem {
                    label: "Add 15 minutes".into(),
                    activate: Box::new(|this: &mut AppTray| on_ui(this, || crate::awake::tray_add(15))),
                    ..Default::default()
                }
                .into(),
            );
            items.push(
                StandardItem {
                    label: "Stop keeping awake".into(),
                    activate: Box::new(|this: &mut AppTray| on_ui(this, crate::awake::tray_stop)),
                    ..Default::default()
                }
                .into(),
            );
        }
        items.push(
            CheckmarkItem {
                label: "Keep the screen on".into(),
                checked: self.awake_screen,
                activate: Box::new(|this: &mut AppTray| {
                    let on = !this.awake_screen;
                    this.awake_screen = on;
                    on_ui(this, move || crate::awake::tray_screen(on));
                }),
                ..Default::default()
            }
            .into(),
        );
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dot_takes_the_color_with_a_dark_outline() {
        let icons = icon_with_dot((255, 196, 0));
        let icon = &icons[0];
        let at = |x: usize, y: usize| {
            let i = (y * icon.width as usize + x) * 4;
            (icon.data[i], icon.data[i + 1], icon.data[i + 2], icon.data[i + 3])
            // a, r, g, b
        };
        assert_eq!(at(40, 40), (255, 255, 196, 0)); // the centre is the color, opaque
        let (a, r, g, b) = at(40, 37); // 3.3 px up: in the outline
        assert!(a > 200 && r < 120 && g < 120 && b < 60, "{:?}", (a, r, g, b));
    }
}
