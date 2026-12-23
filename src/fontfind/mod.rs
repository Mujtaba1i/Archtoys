//! The font finder: draws the words Text Extractor read in candidate fonts and compares them
//! with the selection. Local fonts always, plus a Google Fonts shortlist when online is on.
//! Nothing about the selection leaves the computer. A best guess, as screens draw text differently.

pub(crate) mod index;
pub(crate) mod local;
pub(crate) mod matcher;
pub(crate) mod net;
pub(crate) mod page;
pub(crate) mod render;

use image::GrayImage;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// 24 or 40 found no more right answers in the tests.
const SHORTLIST: usize = 12;
/// The longest words only: enough to tell, quick to draw.
const MAX_WORDS: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Source {
    Local,
    Google { path: String, designer: String, licence: u8, category: u8 },
}

#[derive(Clone, Debug)]
pub(crate) struct Guess {
    pub family: String,
    pub bold: bool,
    /// 0 to 1 (matcher::sure makes it a percentage)
    pub score: f32,
    pub file: PathBuf,
    pub source: Source,
}

/// (x, y, width, height) in the selection, and the word.
pub(crate) type WordBox = ((f32, f32, f32, f32), String);

#[derive(Clone, Debug, Default)]
pub(crate) struct Progress {
    pub done: usize,
    pub total: usize,
    pub comparing: String,
    /// download bytes so far, size when known, bytes per second
    pub got: u64,
    pub size: Option<u64>,
    pub speed: f64,
    /// to draw the text in the font being compared
    pub comparing_file: Option<PathBuf>,
    /// surest so far: family, Bold, score, file
    pub best: Option<(String, bool, f32, PathBuf)>,
}

pub(crate) fn fonts_dir() -> PathBuf {
    crate::ocr::lang::app_data_dir().join("fonts")
}

/// (font count, bytes with licence files)
pub(crate) fn downloaded() -> (usize, u64) {
    let Ok(entries) = std::fs::read_dir(fonts_dir()) else { return (0, 0) };
    let files: Vec<_> = entries.flatten().filter_map(|e| Some((e.path(), e.metadata().ok()?.len()))).collect();
    let fonts = files.iter().filter(|(p, _)| p.extension().is_some_and(|e| e == "ttf" || e == "otf")).count();
    (fonts, files.iter().map(|f| f.1).sum())
}

pub(crate) fn delete_downloaded() {
    let _ = std::fs::remove_dir_all(fonts_dir());
}

fn cut_words(selection: &GrayImage, words: &[WordBox]) -> Vec<(GrayImage, String)> {
    let (w, h) = selection.dimensions();
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let mut cut: Vec<(GrayImage, String)> = words
        .iter()
        .filter(|(_, text)| text.chars().any(|c| c.is_alphanumeric()))
        .filter_map(|&((x, y, bw, bh), ref text)| {
            // boxes come from the history file, so inf, NaN or huge ones are clamped
            let x0 = (x.floor() as i64).saturating_sub(1).clamp(0, w as i64 - 1) as u32;
            let y0 = (y.floor() as i64).saturating_sub(1).clamp(0, h as i64 - 1) as u32;
            let x1 = ((x + bw).ceil() as i64).saturating_add(1).clamp(x0 as i64 + 1, w as i64) as u32;
            let y1 = ((y + bh).ceil() as i64).saturating_add(1).clamp(y0 as i64 + 1, h as i64) as u32;
            let part = image::imageops::crop_imm(selection, x0, y0, x1 - x0, y1 - y0).to_image();
            Some((matcher::ink_box(&part)?, text.clone()))
        })
        .collect();
    cut.sort_by_key(|(_, t)| std::cmp::Reverse(t.chars().count()));
    cut.truncate(MAX_WORDS);
    cut
}

/// Drawn big (4x) and shrunk smoothly, so half-pixel offsets don't count as a different shape.
fn exact(face: &render::Face, words: &[(GrayImage, String)], bold: bool) -> f32 {
    let (sel, word) = &words[0];
    let Some(at64) = face.draw(word, 64.0, bold).and_then(|d| matcher::ink_box(&d)) else { return 0.0 };
    let px = (64.0 * sel.height() as f32 / at64.height().max(1) as f32).clamp(5.0, 300.0);
    let (mut total, mut weight) = (0f32, 0f32);
    for (sel, word) in words {
        if let Some(drawn) = face.draw(word, px * 4.0, bold) {
            total += matcher::word_score(sel, &drawn) * sel.width() as f32;
            weight += sel.width() as f32;
        }
    }
    if weight > 0.0 {
        total / weight
    } else {
        0.0
    }
}

/// Top Google guesses downloaded to draw their names and the sample in them.
const SHOWN: usize = 3;

/// `selection` is Text Extractor's prepared gray (dark on light). Guesses come surest first, one per family.
pub(crate) fn find(
    selection: &GrayImage,
    words: &[WordBox],
    online: bool,
    progress: &dyn Fn(&Progress),
    stop: &AtomicBool,
) -> Result<Vec<Guess>, String> {
    let words = cut_words(selection, words);
    if words.is_empty() {
        return Err("no words to compare".into());
    }
    let stopped = || stop.load(std::sync::atomic::Ordering::Relaxed);
    let locals = local::fonts();
    let mut state = Progress { total: locals.len() + usize::from(online), ..Default::default() };
    let mut guesses: Vec<Guess> = Vec::new();
    let keep = |g: Guess, state: &mut Progress, guesses: &mut Vec<Guess>| {
        if state.best.as_ref().is_none_or(|b| g.score > b.2) {
            state.best = Some((g.family.clone(), g.bold, g.score, g.file.clone()));
        }
        guesses.push(g);
    };

    // local fonts: Regular, and Bold from its own file or its weight axis
    for font in &locals {
        if stopped() {
            break;
        }
        state.comparing = font.family.clone();
        state.comparing_file = Some(font.path.clone());
        progress(&state);
        if let Some(face) = render::Face::open(&font.path) {
            let weights: &[bool] = if !font.bold && face.has_weight_axis() { &[false, true] } else { &[false] };
            for &drawn_bold in weights {
                let score = exact(&face, &words, drawn_bold);
                let g = Guess {
                    family: font.family.clone(),
                    bold: font.bold || drawn_bold,
                    score,
                    file: font.path.clone(),
                    source: Source::Local,
                };
                keep(g, &mut state, &mut guesses);
            }
        }
        state.done += 1;
    }

    if online && !stopped() {
        state.comparing = "the Google Fonts list".into();
        progress(&state);
        let show = |got: u64, size: Option<u64>, speed: f64| {
            let mut s = state.clone();
            (s.got, s.size, s.speed) = (got, size, speed);
            progress(&s);
        };
        match index::get(&show, stop).and_then(|path| index::shortlist(&path, &words, SHORTLIST)) {
            Ok(shortlist) => {
                if std::env::var_os("ARCHTOYS_FONTS_DEBUG").is_some() {
                    let names: Vec<String> =
                        shortlist.iter().map(|(s, b, f)| format!("{}{} {:.3}", f.name, if *b { " Bold" } else { "" }, s)).collect();
                    eprintln!("shortlist: {}", names.join(", "));
                }
                state.total += shortlist.len();
                for (thumb, bold, family) in shortlist {
                    if stopped() {
                        break;
                    }
                    let file = fonts_dir().join(family.path.replace('/', "_"));
                    state.comparing = family.name.clone();
                    state.comparing_file = file.exists().then(|| file.clone());
                    if !file.exists() {
                        let show = |got: u64, size: Option<u64>, speed: f64| {
                            let mut s = state.clone();
                            (s.got, s.size, s.speed) = (got, size, speed);
                            progress(&s);
                        };
                        match google_download(&family.path, &file, &show, stop) {
                            Ok(()) => licence_file(&family.path, family.licence),
                            Err(err) => eprintln!("font finder: {err}"),
                        }
                    }
                    state.comparing_file = file.exists().then(|| file.clone());
                    progress(&state);
                    // not downloaded (offline, stopped): the index's thumbnail score
                    let score = render::Face::open(&file).map_or(thumb, |face| exact(&face, &words, bold && face.has_weight_axis()));
                    let source =
                        Source::Google { path: family.path, designer: family.designer, licence: family.licence, category: family.category };
                    keep(Guess { family: family.name, bold, score, file, source }, &mut state, &mut guesses);
                    state.done += 1;
                }
            }
            Err(err) => eprintln!("font finder: {err}"),
        }
        state.done += 1;
    }

    guesses.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut seen = std::collections::HashSet::new();
    guesses.retain(|g| seen.insert(g.family.to_lowercase()));
    guesses.truncate(5);

    for g in guesses.iter().take(SHOWN) {
        let Source::Google { path, licence, .. } = &g.source else { continue };
        if g.file.exists() || stopped() {
            continue;
        }
        state.comparing = g.family.clone();
        state.total += 1;
        let show = |got: u64, size: Option<u64>, speed: f64| {
            let mut s = state.clone();
            (s.got, s.size, s.speed) = (got, size, speed);
            progress(&s);
        };
        match google_download(path, &g.file, &show, stop) {
            Ok(()) => licence_file(path, *licence),
            Err(err) => eprintln!("font finder: {err}"),
        }
        state.done += 1;
    }
    (state.got, state.size, state.speed) = (0, None, 0.0);
    progress(&state);
    Ok(guesses)
}

/// Kept only if it opens as a font (`Expected::Font`).
fn google_download(path: &str, dest: &Path, progress: &dyn Fn(u64, Option<u64>, f64), stop: &AtomicBool) -> Result<(), String> {
    net::download(&net::google_url(path), dest, &crate::verify::Expected::Font, progress, stop)
}

fn licence_file(path: &str, licence: u8) {
    let Some((folder, _)) = path.rsplit_once('/') else { return };
    let name = match licence {
        1 => "LICENSE.txt",
        2 => "UFL.txt",
        _ => "OFL.txt",
    };
    let dest = fonts_dir().join(format!("{}_{name}", folder.replace('/', "_")));
    if !dest.exists() {
        let _ = google_download(&format!("{folder}/{name}"), &dest, &|_, _, _| {}, &AtomicBool::new(false));
    }
}

/// `archtoys --find-font IMAGE`, for the CI test and the benchmark. Online unless ARCHTOYS_FONTS_OFFLINE is set.
pub(crate) fn run_on_file(path: &str) -> i32 {
    let img = match image::open(path) {
        Ok(img) => img.into_rgba8(),
        Err(err) => {
            eprintln!("can't read {path}: {err}");
            return 2;
        }
    };
    let (w, h) = img.dimensions();
    let reading = match crate::ocr::recognize(img.as_raw(), w, h, true, &|s| eprintln!("{s}")) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    let gray = crate::ocr::prepared_gray(img.as_raw(), w, h);
    let words: Vec<_> = reading.boxes.iter().copied().zip(reading.words.iter().cloned()).collect();
    let online = std::env::var_os("ARCHTOYS_FONTS_OFFLINE").is_none();
    let started = std::time::Instant::now();
    match find(&gray, &words, online, &|_| {}, &AtomicBool::new(false)) {
        Ok(guesses) => {
            println!("text: {}", reading.one_line);
            println!("seconds: {:.2}", started.elapsed().as_secs_f32());
            for g in guesses.iter().filter(|_| std::env::var_os("ARCHTOYS_FONTS_DEBUG").is_some()) {
                eprintln!("  {:.4} {}{}", g.score, g.family, if g.bold { " Bold" } else { "" });
            }
            for g in &guesses {
                let from = if g.source == Source::Local { "local" } else { "google" };
                println!("guess: {}{} | {}% | {from}", g.family, if g.bold { " Bold" } else { "" }, matcher::sure(g.score));
            }
            0
        }
        Err(err) => {
            eprintln!("{err}");
            1
        }
    }
}

#[cfg(test)]
mod hunt_tests {
    use super::*;

    #[test]
    fn words_cut_from_garbage_boxes_survive() {
        let odd = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1e30, -1.0, 0.0, 0.5, 3.0, 1e30];
        for (w, h) in [(0u32, 0u32), (0, 5), (1, 1), (7, 3)] {
            let selection = GrayImage::from_fn(w, h, |x, _| image::Luma([if x % 2 == 0 { 0 } else { 255 }]));
            let mut words = Vec::new();
            for a in odd {
                for b in odd {
                    words.push(((a, b, b, a), "Ab1".to_string()));
                }
            }
            words.push(((0.0, 0.0, 1.0, 1.0), String::new()));
            let _ = cut_words(&selection, &words);
        }
    }
}
