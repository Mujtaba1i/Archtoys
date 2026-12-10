//! Pushes the color into the main window: the color card (first format), the
//! format boxes (the others), the shades, the search results and history.

use crate::color::{calculate_shades, copy_text, format_bare, wants_dark_text, ColorField, Rgb};
use crate::config::{persist_config, HistoryStore};
use crate::formats::FormatList;
use crate::{AppWindow, FieldRow, FormatOption, SearchCard, ShadeCell};
use arboard::{Clipboard, SetExtLinux};
use slint::{Color, ComponentHandle, Model, ModelRc, PhysicalPosition, PhysicalSize, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::thread;
use std::time::Duration;

thread_local! {
    /// The last color fully shown in all rows. Typing a half-finished value
    /// only previews; this is what we go back to if the input is invalid.
    static COMMITTED: Cell<Rgb> = const { Cell::new((203, 182, 172)) };
    /// Bumped for every error, so an old timer doesn't hide a newer message.
    static ERROR_GENERATION: Cell<u64> = const { Cell::new(0) };
    /// Which formats are shown, and in which order.
    static FORMATS: RefCell<FormatList> = RefCell::new(FormatList::default());
    /// The format boxes (formats 2..n). Kept (not recreated) so typing isn't interrupted.
    static ROWS: RefCell<Option<Rc<VecModel<FieldRow>>>> = const { RefCell::new(None) };
    /// The shades strip. Kept, so the tiles fade to a new color.
    static SHADES: RefCell<Option<Rc<VecModel<ShadeCell>>>> = const { RefCell::new(None) };
    /// The list in the "Customize formats" panel.
    static OPTIONS: RefCell<Option<Rc<VecModel<FormatOption>>>> = const { RefCell::new(None) };
    /// Bumped on every update; a box copies its value into its text field
    /// whenever this changes (see FormatBox in app.slint).
    static REVISION: Cell<i32> = const { Cell::new(0) };
    /// Every hit of the current search; the grid gets them a page at a time.
    static SEARCH_HITS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    /// The cards in the search grid.
    static SEARCH_CARDS: RefCell<Option<Rc<VecModel<SearchCard>>>> = const { RefCell::new(None) };
    /// Where the main window was, while it is hidden.
    static WINDOW_PLACE: Cell<Option<PhysicalPosition>> = const { Cell::new(None) };
    /// The window's size in logical pixels: saved in config.json, and given
    /// back to the window whenever it is shown.
    static WINDOW_SIZE: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
}

/// Cards added to the search grid at a time (about 10 are on screen).
const SEARCH_PAGE: usize = 30;

/// The shades' steps, darkest to lightest (v1.0.0, as in the mockups); the
/// middle one is the color itself. A click applies its step (shade_rgb).
const SHADE_FACTORS: [f32; 5] = [-0.55, -0.25, 0.0, 0.35, 0.65];

/// The last color that was fully applied (see `COMMITTED`).
pub fn committed_rgb() -> Rgb {
    COMMITTED.with(Cell::get)
}

/// A short message at the bottom of the window, for 3 seconds.
pub fn show_message(ui: &AppWindow, text: &str) {
    ui.set_input_error(text.into());
    let generation = ERROR_GENERATION.with(|g| {
        g.set(g.get() + 1);
        g.get()
    });
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_secs(3), move || {
        if ERROR_GENERATION.with(Cell::get) == generation {
            if let Some(ui) = weak.upgrade() {
                ui.set_input_error("".into());
            }
        }
    });
}

/// Shows "Invalid HEX — e.g. #FF46A2" for 3 seconds.
pub fn show_input_error(ui: &AppWindow, field: ColorField) {
    show_message(ui, &format!("Invalid {}, for example {}", field.label(), field.example()));
}

pub fn clear_input_error(ui: &AppWindow) {
    ui.set_input_error("".into());
}

fn to_color(rgb: Rgb) -> Color {
    Color::from_rgb_u8(rgb.0, rgb.1, rgb.2)
}

/// The color currently shown in the main window.
pub fn current_rgb(ui: &AppWindow) -> Rgb {
    let c = ui.get_current_color();
    (c.red(), c.green(), c.blue())
}

// ---------------------------------------------------------------- formats

pub fn formats() -> FormatList {
    FORMATS.with(|f| f.borrow().clone())
}

/// Sets the format list (e.g. from config.json) and rebuilds the card and boxes.
pub fn set_formats(ui: &AppWindow, list: FormatList) {
    FORMATS.with(|f| *f.borrow_mut() = list);
    rebuild_rows(ui);
}

/// Creates the row and option models. Call once at startup.
pub fn install_models(ui: &AppWindow) {
    let rows = Rc::new(VecModel::<FieldRow>::default());
    ui.set_fields(ModelRc::from(rows.clone()));
    ROWS.with(|r| *r.borrow_mut() = Some(rows));
    let options = Rc::new(VecModel::<FormatOption>::default());
    ui.set_format_options(ModelRc::from(options.clone()));
    OPTIONS.with(|o| *o.borrow_mut() = Some(options));
    let shades = Rc::new(VecModel::<ShadeCell>::default());
    ui.set_shades(ModelRc::from(shades.clone()));
    SHADES.with(|s| *s.borrow_mut() = Some(shades));
    let cards = Rc::new(VecModel::<SearchCard>::default());
    ui.set_search_results(ModelRc::from(cards.clone()));
    SEARCH_CARDS.with(|c| *c.borrow_mut() = Some(cards));
    rebuild_rows(ui);
}

fn next_revision() -> i32 {
    REVISION.with(|r| {
        r.set(r.get().wrapping_add(1));
        r.get()
    })
}

fn make_row(field: ColorField, rgb: Rgb, revision: i32) -> FieldRow {
    FieldRow { key: field.label().into(), label: field.label().into(), value: format_bare(field, rgb).into(), rev: revision }
}

/// Rebuilds the card, the boxes and the options list after the format list changed.
fn rebuild_rows(ui: &AppWindow) {
    let list = formats();
    let rgb = committed_rgb();
    let revision = next_revision();
    ui.set_card(make_row(list.auto_copy_field(), rgb, revision));
    let rows: Vec<FieldRow> = list.enabled().into_iter().skip(1).map(|f| make_row(f, rgb, revision)).collect();
    ROWS.with(|r| {
        if let Some(model) = r.borrow().as_ref() {
            model.set_vec(rows);
        }
    });
    update_shades(ui, rgb);
    update_options(rgb);
    crate::editor::refresh(ui, None); // the panel shows the first two formats
}

/// Updates the card, every box and the shades, except the value the user is typing in.
fn refresh_values(ui: &AppWindow, rgb: Rgb, skip: Option<ColorField>) {
    let first = formats().auto_copy_field();
    let revision = next_revision();
    if skip != Some(first) {
        ui.set_card(make_row(first, rgb, revision));
    }
    update_shades(ui, rgb);
    update_options(rgb);
    ROWS.with(|r| {
        let rows = r.borrow();
        let Some(model) = rows.as_ref() else { return };
        for i in 0..model.row_count() {
            let Some(old) = model.row_data(i) else { continue };
            let Some(field) = ColorField::from_ui_label(&old.key) else { continue };
            if Some(field) == skip {
                continue;
            }
            model.set_row_data(i, make_row(field, rgb, revision));
        }
    });
}

/// The "Customize formats" list: every format, on or off, with the color in it.
fn update_options(rgb: Rgb) {
    let options: Vec<FormatOption> = formats()
        .items()
        .iter()
        .map(|(f, on)| FormatOption { key: f.label().into(), label: f.label().into(), enabled: *on, value: format_bare(*f, rgb).into() })
        .collect();
    OPTIONS.with(|o| {
        if let Some(model) = o.borrow().as_ref() {
            model.set_vec(options);
        }
    });
}

/// The shades strip: each shade with its own name (when names are on), and its
/// value in the first format, in text that reads on it.
fn update_shades(ui: &AppWindow, rgb: Rgb) {
    let first = formats().auto_copy_field();
    let names = ui.get_setting_show_name();
    let (d2, d1, l1, l2) = calculate_shades(rgb);
    let cells: Vec<ShadeCell> = [d2, d1, rgb, l1, l2]
        .into_iter()
        .zip(SHADE_FACTORS)
        .enumerate()
        .map(|(i, (shade, factor))| ShadeCell {
            color: to_color(shade),
            ink: ink(shade),
            name: if names { crate::names::display_name(shade).into() } else { "".into() },
            value: format_bare(first, shade).into(),
            factor,
            // the middle one is the selected color (its pen opens the editor);
            // not every shade that equals it: black's or white's all do
            current: i == 2,
        })
        .collect();
    SHADES.with(|s| {
        let Some(model) = s.borrow().as_ref().cloned() else { return };
        if model.row_count() != cells.len() {
            model.set_vec(cells);
            return;
        }
        for (i, cell) in cells.into_iter().enumerate() {
            model.set_row_data(i, cell);
        }
    });
    ui.set_card_name(if names { crate::names::display_name(rgb).into() } else { "".into() });
    ui.set_card_ink(ink(rgb));
}

/// Dark or white text, whichever reads better on `rgb`.
fn ink(rgb: Rgb) -> Color {
    if wants_dark_text(rgb) {
        Color::from_rgb_u8(0x14, 0x14, 0x18)
    } else {
        Color::from_rgb_u8(0xff, 0xff, 0xff)
    }
}

/// Turns a format on or off; refuses to turn off the last one.
pub fn toggle_format(ui: &AppWindow, field: ColorField, on: bool) -> Result<(), &'static str> {
    let result = FORMATS.with(|f| f.borrow_mut().set_enabled(field, on));
    rebuild_rows(ui); // also resets the checkbox if it was refused
    result
}

pub fn move_format(ui: &AppWindow, field: ColorField, delta: i32) {
    let moved = FORMATS.with(|f| f.borrow_mut().move_by(field, delta));
    if moved {
        rebuild_rows(ui);
    }
}

/// Re-draws the card, boxes and shades (e.g. after names were switched on or off).
pub fn refresh_rows(ui: &AppWindow) {
    refresh_values(ui, committed_rgb(), None);
    crate::editor::refresh(ui, None);
}

// ------------------------------------------------------------ the color

/// The color the card, the aurora and the search preview show.
fn update_preview_color(ui: &AppWindow, rgb: Rgb) {
    ui.set_current_color(to_color(rgb));
}

/// Makes `rgb` the selected color: card, boxes, shades and the tray dot.
pub fn update_ui_colors(ui: &AppWindow, rgb: Rgb) {
    COMMITTED.with(|c| c.set(rgb));
    update_preview_color(ui, rgb);
    refresh_values(ui, rgb, None);
    crate::tray::set_dot(rgb);
    crate::editor::selected_changed(ui, rgb);
}

/// Shows a color everywhere without making it the current one (hovering a
/// search result). `update_ui_colors(ui, committed_rgb())` puts the old one back.
pub fn update_ui_preview(ui: &AppWindow, rgb: Rgb) {
    update_preview_color(ui, rgb);
    refresh_values(ui, rgb, None);
}

/// Like `update_ui_colors`, but leaves the row the user is typing in alone.
pub fn update_ui_preview_except_field(ui: &AppWindow, editing_field: ColorField, rgb: Rgb) {
    update_preview_color(ui, rgb);
    refresh_values(ui, rgb, Some(editing_field));
}

// ------------------------------------------------------------ the window

/// Hides the main window (to the tray, or out of the way while picking) and
/// remembers where it was and how big it was.
pub fn hide_window(ui: &AppWindow) {
    let window = ui.window();
    if window.is_visible() {
        remember_size(ui);
        WINDOW_PLACE.with(|p| p.set(Some(window.position())));
    }
    window.hide().ok();
}

fn remember_size(ui: &AppWindow) {
    let window = ui.window();
    if window.is_visible() {
        let (w, h) = to_logical(window.size(), window.scale_factor());
        WINDOW_SIZE.with(|s| s.set(Some((w.round() as u32, h.round() as u32))));
    }
}

/// A size in logical pixels (what Archtoys saves and lays out in) as the
/// window's physical pixels, with Slint's scale factor. Sizes go to the window
/// this way, never as `LogicalSize`: Slint hands those to winit, which
/// converts them with its own scale factor and ignores SLINT_SCALE_FACTOR, so
/// with SLINT_SCALE_FACTOR=1.5 on a 100% desktop every close and reopen made
/// the window a third smaller (issue #11).
pub(crate) fn to_physical((w, h): (f32, f32), scale: f32) -> PhysicalSize {
    PhysicalSize::new((w * scale).round() as u32, (h * scale).round() as u32)
}

/// The window's physical size in logical pixels (Slint's scale factor).
pub(crate) fn to_logical(size: PhysicalSize, scale: f32) -> (f32, f32) {
    (size.width as f32 / scale, size.height as f32 / scale)
}

/// The window size to save in config.json (the last one seen on screen).
pub fn window_size(ui: &AppWindow) -> Option<(u32, u32)> {
    remember_size(ui);
    WINDOW_SIZE.with(Cell::get)
}

/// The size saved last time, kept within the window's limits.
pub fn set_window_size(size: Option<[u32; 2]>) {
    // a size from before v1.0.0 (smaller limits) grows to the new smallest one
    let fit = |[w, h]: [u32; 2]| (w.max(crate::WINDOW_MIN_WIDTH as u32), h.max(crate::WINDOW_MIN_HEIGHT as u32));
    WINDOW_SIZE.with(|s| s.set(size.map(fit)));
}

/// Shows the main window again with the size and place it had. On Wayland a
/// hidden window doesn't exist anymore: it comes back as a new one, which
/// Slint gives its default size, and the desktop places it (apps can't choose
/// where a window goes on Wayland), so at least the size is put back.
pub fn show_window(ui: &AppWindow) {
    let window = ui.window();
    if window.is_visible() {
        return;
    }
    // the smallest size again (app.slint's min-nudge): lost after a hide on Wayland (v1.0.1)
    ui.set_min_nudge(if ui.get_min_nudge() > 0.0 { 0.0 } else { 0.01 });
    window.show().ok();
    if let Some(position) = WINDOW_PLACE.with(Cell::take) {
        window.set_position(position); // X11 only; Wayland ignores it
    }
    restore_size(ui);
    crate::zones::refresh_when_shown(ui);
}

/// Gives the window its saved size (from before it was hidden, or from the
/// last time the app ran), no bigger than the screen.
pub fn restore_size(ui: &AppWindow) {
    let Some((w, h)) = WINDOW_SIZE.with(Cell::get) else { return };
    let size = (w as f32, h as f32);
    // Slint resizes the window to its own idea of its size whenever the two
    // differ, and that idea was wrong twice with SLINT_SCALE_FACTOR: a size set
    // before the window exists is kept at scale 1, so once the window exists
    // (at 1.5) Slint "corrects" it to the layout's 520 px; and the later fix
    // was undone the same way. The window showed at a wrong size and jumped to
    // the saved one (issue #11: the size "pops", and on KDE the window crept to
    // the top left). So Slint is told the size too (`Resized`, which only
    // updates its idea), and it is applied again the moment the window exists,
    // before its first frame (seen in the Wayland log: the first buffer has the
    // saved size).
    let apply = move |ui: &AppWindow| {
        let window = ui.window();
        let logical = fit_screen(ui, size);
        let physical = to_physical(logical, window.scale_factor());
        if window.size() != physical {
            window.dispatch_event(slint::platform::WindowEvent::Resized { size: slint::LogicalSize::new(logical.0, logical.1) });
            window.set_size(physical);
        }
    };
    ui.window().dispatch_event(slint::platform::WindowEvent::Resized { size: slint::LogicalSize::new(size.0, size.1) });
    ui.window().set_size(to_physical(size, ui.window().scale_factor()));
    let weak = ui.as_weak();
    let started = slint::spawn_local(async move {
        use slint::winit_030::WinitWindowAccessor;
        let Some(ui) = weak.upgrade() else { return };
        if ui.window().winit_window().await.is_ok() {
            apply(&ui);
        }
    });
    if let Err(err) = started {
        eprintln!("window: can't restore the size once the window is up: {err:?}");
    }
    // and once more when the window has settled (a desktop may still change it)
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(150), move || {
        if let Some(ui) = weak.upgrade() {
            apply(&ui);
        }
    });
}

/// `size`, shrunk to the screen the window is on (a size saved on a bigger
/// screen). The whole screen: the desktop keeps the window clear of panels.
fn fit_screen(ui: &AppWindow, (w, h): (f32, f32)) -> (f32, f32) {
    use slint::winit_030::WinitWindowAccessor;
    let scale = ui.window().scale_factor();
    let screen = ui
        .window()
        .with_winit_window(|win| win.current_monitor().map(|m| to_logical(PhysicalSize::new(m.size().width, m.size().height), scale)))
        .flatten();
    match screen {
        Some((sw, sh)) => (w.min(sw), h.min(sh)),
        None => (w, h),
    }
}

// ------------------------------------------------------------ search

fn search_card(hit: u32) -> SearchCard {
    let (name, rgb) = crate::search::entry(hit);
    SearchCard {
        name: name.into(),
        color: to_color(rgb),
        // the first format, as on the color card
        value: format_bare(formats().auto_copy_field(), rgb).into(),
    }
}

/// Runs a search and shows the first page of results, with how many colors
/// matched and how long the search took.
pub fn show_search(ui: &AppWindow, query: &str) {
    let started = std::time::Instant::now();
    let results = crate::search::search(query);
    let took = started.elapsed();
    ui.set_search_note(results.note.clone().unwrap_or_default().into());
    ui.set_search_summary(if results.hits.is_empty() { "".into() } else { search_summary(results.hits.len(), took).into() });
    let first: Vec<SearchCard> = results.hits.iter().take(SEARCH_PAGE).map(|&h| search_card(h)).collect();
    SEARCH_HITS.with(|h| *h.borrow_mut() = results.hits);
    SEARCH_CARDS.with(|c| {
        if let Some(model) = c.borrow().as_ref() {
            model.set_vec(first);
        }
    });
    ui.set_search_generation(ui.get_search_generation().wrapping_add(1)); // scrolls back to the top
}

/// "5,351 colors in 0.84 ms" (µs below a tenth of a millisecond, whole ms from 1 ms).
fn search_summary(count: usize, took: Duration) -> String {
    let noun = if count == 1 { "color" } else { "colors" };
    let micros = took.as_micros();
    let time = if micros < 100 {
        format!("{micros} µs")
    } else if micros < 1000 {
        format!("{:.2} ms", took.as_secs_f64() * 1000.0)
    } else {
        format!("{} ms", (micros + 500) / 1000)
    };
    format!("{} {noun} in {time}", grouped(count))
}

/// 31917 -> "31,917"
fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// What the search field says it knows, the real count: "31,917 names".
pub fn search_names() -> String {
    format!("{} names", grouped(crate::name_index::name_count()))
}

/// Adds the next page of results to the grid (it scrolled near the end).
pub fn load_more_search() {
    SEARCH_CARDS.with(|c| {
        let cards = c.borrow();
        let Some(model) = cards.as_ref() else { return };
        let shown = model.row_count();
        SEARCH_HITS.with(|h| {
            for &hit in h.borrow().iter().skip(shown).take(SEARCH_PAGE) {
                model.push(search_card(hit));
            }
        });
    });
}

/// Frees the results once the search has faded out (they stay visible while
/// it fades), unless a new search started meanwhile.
pub fn release_search(ui: &AppWindow) {
    let weak = ui.as_weak();
    let generation = ui.get_search_generation();
    slint::Timer::single_shot(Duration::from_millis(400), move || {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_search_generation() != generation {
            return;
        }
        SEARCH_HITS.with(|h| *h.borrow_mut() = Vec::new());
        SEARCH_CARDS.with(|c| {
            if let Some(model) = c.borrow().as_ref() {
                model.set_vec(Vec::new());
            }
        });
        return_free_memory();
    });
}

/// Screenshots and other big buffers get memory of their own that goes back to
/// the system when freed. glibc otherwise raises this size to the biggest
/// buffer freed (a 5 MB screenshot), keeps the next ones in the threads' own
/// heaps, and malloc_trim can't give those back: about 11 MB stayed after a
/// few text captures (v1.0.1). Before any other thread runs.
pub(crate) fn big_buffers_go_back() {
    #[cfg(target_env = "gnu")]
    {
        extern "C" {
            fn mallopt(param: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
        }
        const M_MMAP_THRESHOLD: std::ffi::c_int = -3;
        // SAFETY: mallopt only changes glibc's malloc settings; called first thing in main.
        unsafe {
            mallopt(M_MMAP_THRESHOLD, 256 * 1024);
        }
    }
}

/// Hands memory the app freed back to the system. glibc keeps freed memory
/// for later otherwise, and it still counts as the app's.
pub(crate) fn return_free_memory() {
    #[cfg(target_env = "gnu")]
    {
        extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: glibc's malloc_trim only gives free heap pages back; it is thread-safe.
        unsafe {
            malloc_trim(0);
        }
    }
}

/// The color of the search card at `index`, if there is one.
pub fn search_hit_color(index: i32) -> Option<Rgb> {
    let index = usize::try_from(index).ok()?;
    SEARCH_HITS.with(|h| h.borrow().get(index).map(|&hit| crate::search::entry(hit).1))
}

// ------------------------------------------------------------ history etc.

pub fn sync_history_model(ui: &AppWindow, history_store: &HistoryStore) {
    let colors: Vec<Color> = {
        let guard = history_store.lock().unwrap();
        guard.iter().map(|rgb| to_color(*rgb)).collect()
    };
    ui.set_history_model(ModelRc::from(Rc::new(VecModel::from(colors))));
}

/// Adds a color to the front of the history, unless it is already the newest.
/// The Color Picker keeps the last 500 colors (before v0.7.0 it kept all).
pub(crate) const MAX_COLOR_HISTORY: usize = 500;

pub fn push_history(history_store: &HistoryStore, rgb: Rgb) {
    let mut history = history_store.lock().unwrap();
    if history.first() != Some(&rgb) {
        history.insert(0, rgb);
    }
    history.truncate(MAX_COLOR_HISTORY);
}

pub fn copy_text_async(text: String) {
    thread::spawn(move || match Clipboard::new() {
        Ok(mut clipboard) => {
            let _ = clipboard.set().wait().text(text);
        }
        Err(err) => eprintln!("Clipboard error: {err}"),
    });
}

/// Puts a picture (RGBA pixels) on the clipboard; like the text, a thread
/// keeps offering it until something else is copied.
pub fn copy_image_async(rgba: Vec<u8>, width: u32, height: u32) {
    thread::spawn(move || match Clipboard::new() {
        Ok(mut clipboard) => {
            let image = arboard::ImageData { width: width as usize, height: height as usize, bytes: rgba.into() };
            if let Err(err) = clipboard.set().wait().image(image) {
                eprintln!("Clipboard error: {err}");
            }
        }
        Err(err) => eprintln!("Clipboard error: {err}"),
    });
}

/// A color was picked: add it to history, show it, copy it if enabled, save.
pub fn apply_selected_color(ui: &AppWindow, history_store: &HistoryStore, rgb: Rgb) {
    push_history(history_store, rgb);
    sync_history_model(ui, history_store);
    update_ui_colors(ui, rgb);

    if ui.get_setting_autocopy() {
        // the first format: the big value on the color card
        copy_text_async(copy_text(formats().auto_copy_field(), rgb));
    } else {
        show_window(ui);
    }

    persist_config(ui, history_store);
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_window_keeps_its_size_through_closes_at_any_scale() {
        // issue #11: closing and reopening shrank it by the scale factor each time
        for scale in [1.0, 1.25, 1.5, 2.0, 2.5] {
            let mut size = (1000.0_f32, 760.0_f32);
            for _ in 0..10 {
                let (w, h) = to_logical(to_physical(size, scale), scale);
                size = (w.round(), h.round());
            }
            assert_eq!(size, (1000.0, 760.0), "at scale {scale}");
        }
    }

    use super::*;

    #[test]
    fn history_skips_a_repeat_of_the_newest_color() {
        let store: HistoryStore = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        for rgb in [(1, 2, 3), (1, 2, 3), (4, 5, 6), (1, 2, 3)] {
            push_history(&store, rgb);
        }
        assert_eq!(*store.lock().unwrap(), vec![(1, 2, 3), (4, 5, 6), (1, 2, 3)]);
    }

    #[test]
    fn history_keeps_the_last_500_colors() {
        let store: HistoryStore = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        for i in 0..600u32 {
            push_history(&store, ((i % 256) as u8, (i / 256) as u8, 7));
        }
        let history = store.lock().unwrap();
        assert_eq!(history.len(), MAX_COLOR_HISTORY);
        assert_eq!(history[0], ((599 % 256) as u8, (599 / 256) as u8, 7)); // the newest first
    }

    #[test]
    fn search_summary_reads_well() {
        assert_eq!(search_summary(5351, Duration::from_micros(840)), "5,351 colors in 0.84 ms");
        assert_eq!(search_summary(1, Duration::from_micros(42)), "1 color in 42 µs");
        assert_eq!(search_summary(48, Duration::from_micros(2400)), "48 colors in 2 ms");
        assert_eq!(search_summary(1_234_567, Duration::from_millis(2)), "1,234,567 colors in 2 ms");
    }
}
