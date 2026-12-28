//! The codes on a frozen screen: read once on a thread when its windows are laid out,
//! then highlighted (ui/freeze.slint, QrHighlight). The gray copies and the reader's
//! memory go with the thread.
use super::scan::{self, Found};
use crate::freeze::{self, Aside, Session, Toy};
use crate::{AppWindow, QrSpot};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::rc::Rc;

/// The box shows this much of a long text, Copy copies all of it.
const SHOWN: usize = 300;
/// and this many lines: more would push its buttons off the screen
const SHOWN_LINES: usize = 10;

/// Starts reading `s`'s screenshot. UI thread only.
pub(crate) fn scan(s: &Rc<Session>, title: &'static str, hint: &'static str, fades: bool) {
    if fades && !super::settings().frozen {
        return;
    }
    let (w, h, serial) = (s.shot.width, s.shot.height, s.serial);
    let rgba = s.shot.rgba.clone();
    let started = std::thread::Builder::new().name("qrunner-scan".into()).spawn(move || {
        let found = scan::scan_screen(&rgba, w, h);
        drop(rgba);
        let _ = slint::invoke_from_event_loop(move || show(serial, found, title, hint, fades));
    });
    if let Err(err) = started {
        eprintln!("qrunner: couldn't start reading the screen: {err}");
    }
}

/// "QR code, a link" and the link's site, or "Barcode, EAN-13" and "".
fn label(f: &Found) -> (String, String) {
    let host = if f.link {
        url::Url::parse(f.text.trim()).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default()
    } else {
        String::new()
    };
    let label = if host.is_empty() { f.kind.clone() } else { format!("{}, a link", f.kind) };
    (label, host)
}

fn shown(text: &str) -> String {
    let chars = text.char_indices().nth(SHOWN).map(|(at, _)| at);
    let lines = text.match_indices('\n').nth(SHOWN_LINES - 1).map(|(at, _)| at);
    match chars.into_iter().chain(lines).min() {
        Some(at) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

pub(crate) fn found_text(n: usize) -> String {
    match n {
        0 => "No codes found".to_string(),
        1 => "1 code found".to_string(),
        n => format!("{n} codes found"),
    }
}

fn show(serial: u64, found: Vec<Found>, title: &str, hint: &str, fades: bool) {
    let Some(s) = freeze::active() else { return };
    if s.serial != serial || !s.running() {
        return;
    }
    {
        let layout = s.layout.borrow();
        let Some(layout) = layout.as_ref() else { return };
        let windows = s.windows.borrow();
        let mut spots: Vec<Vec<QrSpot>> = vec![Vec::new(); windows.len()];
        for f in &found {
            // the monitor its middle is on
            let Some((i, _, _)) = layout.place((f.x + f.w / 2) as i32, (f.y + f.h / 2) as i32) else { continue };
            if i >= spots.len() {
                continue;
            }
            let (x0, y0) = layout.to_window(i, f.x as f32, f.y as f32);
            let (x1, y1) = layout.to_window(i, (f.x + f.w) as f32, (f.y + f.h) as f32);
            // a ha.mr code shows, opens and copies the link it leads to (v1.3.2), its short link beside
            let full = super::hamr::expand(&f.text);
            let short = if full.is_some() { f.text.clone() } else { String::new() };
            let text = full.unwrap_or_else(|| f.text.clone());
            let f = &Found { link: scan::is_link(&text), text, ..f.clone() };
            let (label, host) = label(f);
            spots[i].push(QrSpot {
                x: x0,
                y: y0,
                w: x1 - x0,
                h: y1 - y0,
                text: f.text.clone().into(),
                view: shown(&f.text).into(),
                label: label.into(),
                host: host.into(),
                bar: !f.kind.starts_with("QR"),
                short: short.into(),
            });
        }
        for ((window, _), spots) in windows.iter().zip(spots) {
            window.set_qr_fades(fades);
            window.set_qr_spots(ModelRc::new(VecModel::from(spots)));
            // from another toy the pill only shows when there is something
            if !found.is_empty() || !fades {
                window.set_qr_title(title.into());
                window.set_qr_hint(hint.into());
                window.set_qr_found(found_text(found.len()).into());
            }
        }
    }
    super::remember_scanned(&found, title);
}

/// Open on a code: the frozen screen goes first, it would cover the browser.
pub(crate) fn open(text: &str) {
    freeze::cancel_active();
    super::open(text);
}

/// QRunner's "Scan the screen": nothing to click, Esc leaves.
struct Scan {
    aside: Aside,
}

impl Toy for Scan {
    fn reads_codes(&self) -> Option<(&'static str, &'static str, bool)> {
        Some(("QRunner", "Hover a code to read it, click to keep up to 3 open, Esc to leave", false))
    }

    fn cancelled(&self, s: &Rc<Session>) {
        freeze::come_back(s.ui_weak.clone(), self.aside);
    }

    fn gave_up(&self, s: &Rc<Session>) {
        freeze::come_back(s.ui_weak.clone(), self.aside);
    }
}

/// UI thread only.
pub(crate) fn start(ui: &AppWindow) {
    use std::sync::atomic::Ordering;
    if crate::picker::PICKER_ACTIVE.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return; // a pick, a capture or a measurement is already running
    }
    crate::diagnostics::set_picker("qrunner");
    let (aside, visible) = freeze::step_aside(ui);
    let ui_weak = ui.as_weak();
    let wayland = crate::picker::on_wayland();
    std::thread::spawn(move || {
        if visible {
            // let the desktop take the window off the screen first
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        let shot = crate::picker::take_screenshot(wayland);
        let _ = slint::invoke_from_event_loop(move || match shot {
            Ok(shot) => {
                let weak = ui_weak.clone();
                let fallback = Box::new(move || {
                    if let Some(ui) = weak.upgrade() {
                        crate::ui_state::show_message(&ui, "QRunner couldn't line the screenshot up with your screens");
                    }
                });
                freeze::show(ui_weak, Rc::new(Scan { aside }), shot, fallback);
            }
            Err(err) => {
                eprintln!("qrunner: {err}");
                if let Some(ui) = ui_weak.upgrade() {
                    crate::ui_state::show_message(&ui, "QRunner couldn't take a screenshot");
                }
                freeze::come_back(ui_weak, aside);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_counts() {
        let f = |text: &str, kind: &str, link: bool| Found { text: text.into(), kind: kind.into(), x: 0, y: 0, w: 1, h: 1, link };
        assert_eq!(label(&f("https://lisbonjazz.pt/tickets", "QR code", true)), ("QR code, a link".into(), "lisbonjazz.pt".into()));
        assert_eq!(label(&f("Locker 14", "QR code", false)), ("QR code".into(), String::new()));
        assert_eq!(label(&f("5601234567892", "Barcode, EAN-13", false)).0, "Barcode, EAN-13");
        assert_eq!(found_text(0), "No codes found");
        assert_eq!(found_text(1), "1 code found");
        assert_eq!(found_text(2), "2 codes found");
        let long = "é".repeat(400);
        assert_eq!(shown(&long).chars().count(), SHOWN + 1);
        assert_eq!(shown("short"), "short");
        assert_eq!(shown(&"line\n".repeat(200)), format!("{}line…", "line\n".repeat(SHOWN_LINES - 1)));
        assert_eq!(shown(&"line\n".repeat(SHOWN_LINES - 1)), "line\n".repeat(SHOWN_LINES - 1));
    }
}
