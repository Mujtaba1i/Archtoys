//! Reading the QR codes and barcodes in a screenshot (rxing, a Rust ZXing). Runs on its own
//! thread: the caller hands it the screenshot, and each gray copy read is dropped after it.
use rxing::{BarcodeFormat, DecodeHints, RXingResult};
use std::collections::HashSet;

/// What QRunner reads. rxing's others (PDF417, Aztec, MaxiCode, RSS...) found codes in plain
/// pages that had none (v1.3.0 hotfix 3).
const FORMATS: [BarcodeFormat; 11] = [
    BarcodeFormat::QR_CODE,
    BarcodeFormat::MICRO_QR_CODE,
    BarcodeFormat::EAN_13,
    BarcodeFormat::EAN_8,
    BarcodeFormat::UPC_A,
    BarcodeFormat::UPC_E,
    BarcodeFormat::CODE_128,
    BarcodeFormat::CODE_39,
    BarcodeFormat::CODE_93,
    BarcodeFormat::CODABAR,
    BarcodeFormat::ITF,
];

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub text: String,
    /// "QR code" or "Barcode, EAN-13"
    pub kind: String,
    /// the code's box in screenshot pixels, its quiet border left out
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// an http or https link: the only kind QRunner offers to open
    pub link: bool,
}

/// RGBA (4 bytes a pixel) to gray, as rxing reads it.
pub fn gray(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .take((width * height) as usize)
        .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8)
        .collect()
}

pub fn is_link(text: &str) -> bool {
    url::Url::parse(text.trim()).is_ok_and(|u| (u.scheme() == "http" || u.scheme() == "https") && u.host_str().is_some())
}

fn kind(format: &BarcodeFormat) -> String {
    let name = match format {
        BarcodeFormat::QR_CODE => return "QR code".into(),
        BarcodeFormat::MICRO_QR_CODE => return "QR code, micro".into(),
        BarcodeFormat::EAN_13 => "EAN-13",
        BarcodeFormat::EAN_8 => "EAN-8",
        BarcodeFormat::UPC_A => "UPC-A",
        BarcodeFormat::UPC_E => "UPC-E",
        BarcodeFormat::CODE_128 => "Code 128",
        BarcodeFormat::CODE_39 => "Code 39",
        BarcodeFormat::CODE_93 => "Code 93",
        BarcodeFormat::CODABAR => "Codabar",
        BarcodeFormat::ITF => "ITF",
        _ => "",
    };
    if name.is_empty() {
        "Barcode".into()
    } else {
        format!("Barcode, {name}")
    }
}

/// Every code on the screen (RGBA, 4 bytes a pixel), each once. It's read several ways, one
/// gray copy at a time, as codes come in every color (v1.3.0 hotfix 3): as it looks, inverted
/// (light codes on dark), turned 45° each way (barcodes at an angle), the darkest of red, green
/// and blue (yellow, orange or rainbow squares on white turn dark), and red, green and blue
/// alone (red on green, blue on purple).
pub fn scan_screen(rgba: &[u8], width: u32, height: u32) -> Vec<Found> {
    let n = (width * height) as usize;
    if width < 21 || height < 21 || rgba.len() < n * 4 {
        return Vec::new();
    }
    let pixels = || rgba.as_chunks::<4>().0.iter().take(n);
    let mut found = Vec::new();
    let luma = gray(rgba, width, height);
    let inverted = luma.iter().map(|v| 255 - v).collect();
    read(&mut found, luma.clone(), width, height);
    read(&mut found, inverted, width, height);
    read_turned(&mut found, &luma, width, height);
    drop(luma);
    // a gray screen gives the same picture each way
    if pixels().any(|p| p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2]) > 48) {
        read(&mut found, pixels().map(|p| p[0].min(p[1]).min(p[2])).collect(), width, height);
        for c in 0..3 {
            read(&mut found, pixels().map(|p| p[c]).collect(), width, height);
        }
    }
    found.sort_by_key(|f| (f.y, f.x));
    found
}

/// Every code in one gray picture, as it looks, inverted and turned, each once.
#[cfg(test)]
fn scan(gray: Vec<u8>, width: u32, height: u32) -> Vec<Found> {
    if width < 21 || height < 21 || gray.len() < (width * height) as usize {
        return Vec::new();
    }
    let mut found = Vec::new();
    let inverted = gray.iter().map(|v| 255 - v).collect();
    read(&mut found, gray.clone(), width, height);
    read(&mut found, inverted, width, height);
    read_turned(&mut found, &gray, width, height);
    found.sort_by_key(|f| (f.y, f.x));
    found
}

/// The codes in `gray` that `found` doesn't have yet.
fn read(found: &mut Vec<Found>, mut gray: Vec<u8>, width: u32, height: u32) {
    blank(found, &mut gray, width, height);
    decode(found, gray, (width, height), (width, height), &FORMATS, &|x, y| (x, y));
}

/// Paints the codes found white: each pass decoding them again cost a quarter of a second.
fn blank(found: &[Found], gray: &mut [u8], width: u32, height: u32) {
    for f in found {
        let (x0, y0) = (f.x.saturating_sub(8), f.y.saturating_sub(8));
        let (x1, y1) = ((f.x + f.w + 8).min(width), (f.y + f.h + 8).min(height));
        for y in y0..y1 {
            gray[(y * width + x0) as usize..(y * width + x1) as usize].fill(255);
        }
    }
}

/// Barcodes at an angle. One is read along a row of pixels that crosses all its bars, which
/// holds to about 20° off straight (or off upright, which TryHarder tries): the picture turned
/// 45° each way covers the angles between. QR codes are read at any angle already.
fn read_turned(found: &mut Vec<Found>, gray: &[u8], width: u32, height: u32) {
    let mut g = gray.to_vec();
    blank(found, &mut g, width, height);
    let side = ((width + height) as f32 * std::f32::consts::FRAC_1_SQRT_2).ceil() as u32 + 2;
    let (cx, cy, c) = (width as f32 / 2.0, height as f32 / 2.0, side as f32 / 2.0);
    for deg in [45.0f32, -45.0] {
        let (sin, cos) = deg.to_radians().sin_cos();
        // where a pixel of the turned picture is in the screen's
        let back = move |x: f32, y: f32| ((x - c) * cos - (y - c) * sin + cx, (x - c) * sin + (y - c) * cos + cy);
        let turned: Vec<u8> = (0..side * side)
            .map(|i| {
                let (x, y) = back((i % side) as f32 + 0.5, (i / side) as f32 + 0.5);
                if x >= 0.0 && y >= 0.0 && x < width as f32 && y < height as f32 {
                    g[(y as u32 * width + x as u32) as usize]
                } else {
                    255
                }
            })
            .collect();
        decode(found, turned, (side, side), (width, height), &FORMATS[2..], &back);
    }
}

/// Reads `gray` (`size`) and adds what's new to `found`, its box taken `back` to the screen's
/// pixels (`screen`).
fn decode(
    found: &mut Vec<Found>,
    gray: Vec<u8>,
    (width, height): (u32, u32),
    screen: (u32, u32),
    formats: &[BarcodeFormat],
    back: &dyn Fn(f32, f32) -> (f32, f32),
) {
    let mut hints =
        DecodeHints { PossibleFormats: Some(formats.iter().copied().collect::<HashSet<_>>()), TryHarder: Some(true), ..Default::default() };
    // rxing takes the picture, the box search needs it after
    let results = rxing::helpers::detect_multiple_in_luma_with_hints(gray.clone(), width, height, &mut hints).unwrap_or_default();
    for r in results {
        let points: Vec<(f32, f32)> = r.getPoints().iter().map(|p| (p.x, p.y)).collect();
        let bars = !matches!(r.getBarcodeFormat(), BarcodeFormat::QR_CODE | BarcodeFormat::MICRO_QR_CODE);
        if bars && !confirmed(&gray, width, height, &r) {
            continue;
        }
        let Some((x, y, w, h)) = code_box(&gray, width, height, &points, bars) else { continue };
        // its corners on the screen
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (cx, cy) in [(x, y), (x + w, y), (x, y + h), (x + w, y + h)] {
            let (sx, sy) = back(cx as f32, cy as f32);
            (x0, y0, x1, y1) = (x0.min(sx), y0.min(sy), x1.max(sx), y1.max(sy));
        }
        let (x0, y0) = (x0.round().max(0.0) as u32, y0.round().max(0.0) as u32);
        let (x1, y1) = ((x1.round().max(0.0) as u32).min(screen.0), (y1.round().max(0.0) as u32).min(screen.1));
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let f = Found {
            text: r.getText().to_string(),
            kind: kind(r.getBarcodeFormat()),
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
            link: is_link(r.getText()),
        };
        // the same code read twice: keep one
        if !found.iter().any(|o| o.text == f.text && overlap(o, &f)) {
            found.push(f);
        }
    }
}

/// A barcode is read along one row of pixels, where a line of text or a stripe can happen to
/// read as one: it's kept only when a row a few pixels above or below reads the same.
fn confirmed(gray: &[u8], width: u32, height: u32, r: &RXingResult) -> bool {
    let points = r.getPoints();
    if points.is_empty() {
        return false;
    }
    let (mut x0, mut x1, mut y) = (f32::MAX, f32::MIN, 0.0);
    for p in points {
        (x0, x1, y) = (x0.min(p.x), x1.max(p.x), y + p.y / points.len() as f32);
    }
    // its quiet border too
    let pad = ((x1 - x0) / 8.0).max(24.0);
    let a = (x0 - pad).max(0.0) as usize;
    let b = ((x1 + pad) as usize).min(width as usize);
    if b <= a + 20 {
        return false;
    }
    [-3i32, 3, -6, 6].into_iter().any(|d| {
        let row = y as i32 + d;
        if row < 0 || row >= height as i32 {
            return false;
        }
        let start = row as usize * width as usize;
        // three copies of the row: a picture a reader takes needs some height
        let strip = gray[start + a..start + b].repeat(3);
        let mut hints = DecodeHints { TryHarder: Some(false), ..Default::default() };
        rxing::helpers::detect_in_luma_with_hints(strip, (b - a) as u32, 3, Some(*r.getBarcodeFormat()), &mut hints)
            .is_ok_and(|again| again.getText() == r.getText())
    })
}

fn overlap(a: &Found, b: &Found) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// rxing gives a QR code's 4 corners, its box, and a barcode's scan line, not quite its edges: grow
/// a barcode's box side by side while the line just outside still has a dark pixel. The code's quiet
/// border (light all round) stops it. A barcode's gaps between bars are stepped over: up to 4
/// bars wide, as EAN, UPC and Code 128 allow, less than their quiet border.
fn code_box(gray: &[u8], width: u32, height: u32, points: &[(f32, f32)], bars: bool) -> Option<(u32, u32, u32, u32)> {
    if points.is_empty() {
        return None;
    }
    let clamp = |v: f32, max: u32| (v.floor().max(0.0) as u32).min(max - 1);
    if !bars && points.len() == 4 {
        // a QR code's points are its 4 outer corners: their box is the code's, whatever touches
        // it. Growing it like a barcode's ran into pictures and text (v1.3.0 hotfix 3, Google's
        // image results)
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in points {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let (x0, y0) = (clamp(x0, width), clamp(y0, height));
        let (x1, y1) = ((x1.floor().max(0.0) as u32).min(width), (y1.floor().max(0.0) as u32).min(height));
        return (x1 > x0 && y1 > y0).then(|| (x0, y0, x1 - x0, y1 - y0));
    }
    let (mut x0, mut y0, mut x1, mut y1) = (width - 1, height - 1, 0, 0);
    for &(px, py) in points {
        let (x, y) = (clamp(px, width), clamp(py, height));
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    // the points can be the code's outer corners, at the pixel edges: start just inside them,
    // the edge search below finds the edges themselves
    if x1 - x0 > 4 {
        (x0, x1) = (x0 + 2, x1 - 2);
    }
    if y1 - y0 > 4 {
        (y0, y1) = (y0 + 2, y1 - 2);
    }
    let px = |x: u32, y: u32| gray[(y * width + x) as usize];
    // dark: below the middle of the darkest and lightest around the points
    let (mut lo, mut hi) = (255u8, 0u8);
    for y in y0..=y1 {
        for x in x0..=x1 {
            (lo, hi) = (lo.min(px(x, y)), hi.max(px(x, y)));
        }
    }
    if hi.saturating_sub(lo) < 40 {
        // a 1D scan line can sit on one bar: look a little wider
        let (a, b) = (x0.saturating_sub(4), (x1 + 4).min(width - 1));
        for x in a..=b {
            (lo, hi) = (lo.min(px(x, y0)), hi.max(px(x, y0)));
        }
    }
    let dark = lo / 2 + hi / 2;
    // the narrowest bar or gap on the scan line: one module
    let mut step = 1;
    if bars {
        let (mut run, mut module, mut last) = (0, u32::MAX, None);
        for x in x0..=x1 {
            let d = px(x, y0) < dark;
            if Some(d) == last {
                run += 1;
            } else {
                if last.is_some() {
                    module = module.min(run);
                }
                (run, last) = (1, Some(d));
            }
        }
        step = if module == u32::MAX { 1 } else { 4 * module + 1 };
    }
    let dark_col = |x: u32, y0: u32, y1: u32| (y0..=y1).any(|y| px(x, y) < dark);
    // a barcode's scan line can be near its bottom: it may need to grow its whole width upwards
    let limit = (x1 - x0).max(y1 - y0) + 24;
    let (sx0, sy0, sx1, sy1) = (x0, y0, x1, y1);
    loop {
        let mut grew = false;
        if x0 > 0 && sx0 - x0 < limit && (x0.saturating_sub(step)..x0).any(|x| dark_col(x, y0, y1)) {
            x0 -= 1;
            grew = true;
        }
        if x1 + 1 < width && x1 - sx1 < limit && (x1 + 1..=(x1 + step).min(width - 1)).any(|x| dark_col(x, y0, y1)) {
            x1 += 1;
            grew = true;
        }
        if y0 > 0 && sy0 - y0 < limit && (x0..=x1).any(|x| px(x, y0 - 1) < dark) {
            y0 -= 1;
            grew = true;
        }
        if y1 + 1 < height && y1 - sy1 < limit && (x0..=x1).any(|x| px(x, y1 + 1) < dark) {
            y1 += 1;
            grew = true;
        }
        if !grew {
            break;
        }
    }
    Some((x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white page with `codes` drawn on it: (dark squares, width in squares, x, y, pixels a square).
    fn page(w: u32, h: u32, codes: &[(&[bool], usize, u32, u32, u32)]) -> Vec<u8> {
        let mut g = vec![255u8; (w * h) as usize];
        for &(dark, cw, x, y, s) in codes {
            for (i, &d) in dark.iter().enumerate() {
                if !d {
                    continue;
                }
                let (cx, cy) = ((i % cw) as u32, (i / cw) as u32);
                for yy in 0..s {
                    for xx in 0..s {
                        g[((y + cy * s + yy) * w + x + cx * s + xx) as usize] = 20;
                    }
                }
            }
        }
        g
    }

    /// An EAN-13 as bars, 95 modules wide, drawn `rows` high.
    fn ean13(digits: &str, rows: usize) -> (Vec<bool>, usize) {
        const L: [&str; 10] =
            ["0001101", "0011001", "0010011", "0111101", "0100011", "0110001", "0101111", "0111011", "0110111", "0001011"];
        const G: [&str; 10] =
            ["0100111", "0110011", "0011011", "0100001", "0011101", "0111001", "0000101", "0010001", "0001001", "0010111"];
        const R: [&str; 10] =
            ["1110010", "1100110", "1101100", "1000010", "1011100", "1001110", "1010000", "1000100", "1001000", "1110100"];
        const PARITY: [&str; 10] = ["LLLLLL", "LLGLGG", "LLGGLG", "LLGGGL", "LGLLGG", "LGGLLG", "LGGGLL", "LGLGLG", "LGLGGL", "LGGLGL"];
        let d: Vec<usize> = digits.bytes().map(|b| (b - b'0') as usize).collect();
        let mut bits = String::from("101");
        for (i, p) in PARITY[d[0]].chars().enumerate() {
            bits += if p == 'L' { L[d[i + 1]] } else { G[d[i + 1]] };
        }
        bits += "01010";
        for &x in &d[7..13] {
            bits += R[x];
        }
        bits += "101";
        let row: Vec<bool> = bits.chars().map(|c| c == '1').collect();
        (row.iter().cycle().take(row.len() * rows).copied().collect(), row.len())
    }

    #[test]
    fn finds_a_qr_code_and_a_barcode_with_their_boxes() {
        let qr = crate::qrunner::qr::make("https://lisbonjazz.pt/tickets", 1).unwrap();
        let (bars, bw) = ean13("5601234567892", 60);
        let g = page(900, 600, &[(&qr.dark, qr.width, 100, 80, 6), (&bars, bw, 480, 300, 3)]);
        let found = scan(g, 900, 600);
        assert_eq!(found.len(), 2, "{found:?}");
        let (q, b) = (&found[0], &found[1]);
        assert_eq!((q.text.as_str(), q.kind.as_str(), q.link), ("https://lisbonjazz.pt/tickets", "QR code", true));
        let side = qr.width as u32 * 6;
        assert_eq!((q.x, q.y, q.w, q.h), (100, 80, side, side));
        assert_eq!((b.text.as_str(), b.kind.as_str(), b.link), ("5601234567892", "Barcode, EAN-13", false));
        assert_eq!((b.x, b.w), (480, 95 * 3));
        assert_eq!((b.y, b.h), (300, 180), "{b:?}");
    }

    #[test]
    fn a_code_touching_pictures_and_text_keeps_its_own_box() {
        // image results: codes with no white border, side by side, text and a photo touching them
        let texts = ["https://example.com/menu", "https://lisbonjazz.pt/tickets?seat=12", "WIFI:S:Cafe;T:WPA;P:espresso42;;"];
        let codes: Vec<_> = texts.iter().map(|t| crate::qrunner::qr::make(t, 1).unwrap()).collect();
        let (w, h) = (1400u32, 600u32);
        let mut g = vec![255u8; (w * h) as usize];
        // a gray photo under the codes, dark blocks of "text" around them
        for y in 0..h {
            for x in 0..w {
                if (x / 7 + y / 5) % 3 == 0 || y > 480 {
                    g[(y * w + x) as usize] = 40 + ((x * 13 + y * 7) % 60) as u8;
                }
            }
        }
        let mut at = Vec::new();
        for (i, c) in codes.iter().enumerate() {
            let s = 5 + i as u32;
            let (x0, y0) = (60 + i as u32 * 430, 100);
            // a white card 2 squares wide all round, so the reader still finds the squares
            for y in y0 - 2 * s..y0 + (c.width as u32 + 2) * s {
                for x in x0 - 2 * s..x0 + (c.width as u32 + 2) * s {
                    g[(y * w + x) as usize] = 255;
                }
            }
            // a caption bar touching the code's bottom (under its right half, away from the
            // squares), down into the photo: no light line stops a box growing into them
            let side = c.width as u32 * s;
            for y in y0 + side..h {
                for x in x0 + side / 2..x0 + side {
                    g[(y * w + x) as usize] = 30;
                }
            }
            for (k, &d) in c.dark.iter().enumerate() {
                let (cx, cy) = ((k % c.width) as u32, (k / c.width) as u32);
                for yy in 0..s {
                    for xx in 0..s {
                        g[((y0 + cy * s + yy) * w + x0 + cx * s + xx) as usize] = if d { 20 } else { 255 };
                    }
                }
            }
            at.push((x0, y0, c.width as u32 * s, s));
        }
        let found = scan(g, w, h);
        assert_eq!(found.len(), 3, "{found:?}");
        for (f, (x, y, side, s)) in found.iter().zip(at) {
            for (got, want) in [(f.x, x), (f.y, y), (f.w, side), (f.h, side)] {
                assert!(got.abs_diff(want) <= s / 2 + 1, "{f:?}: wanted {x}, {y}, {side} wide");
            }
        }
    }

    /// An RGBA page with each code drawn `s` pixels a square, on its own paper 4 squares round
    /// it: `ink(column, row)`, `paper(x, y)`, dots instead of squares, a logo in the middle.
    struct Style {
        ink: fn(usize, usize, usize) -> [u8; 3],
        paper: fn(u32, u32) -> [u8; 3],
        dots: bool,
        logo: bool,
    }

    fn hue(h: f32) -> [u8; 3] {
        let x = 1.0 - ((h / 60.0) % 2.0 - 1.0).abs();
        let (r, g, b) = match (h / 60.0) as u32 {
            0 => (1.0, x, 0.0),
            1 => (x, 1.0, 0.0),
            2 => (0.0, 1.0, x),
            3 => (0.0, x, 1.0),
            4 => (x, 0.0, 1.0),
            _ => (1.0, 0.0, x),
        };
        [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8]
    }

    fn draw(page: &mut [u8], w: u32, code: &crate::qrunner::qr::Code, x0: u32, y0: u32, s: u32, style: &Style) {
        let n = code.width as u32;
        let mut put = |x: u32, y: u32, c: [u8; 3]| {
            let i = ((y * w + x) * 4) as usize;
            page[i..i + 3].copy_from_slice(&c);
        };
        for y in y0 - 4 * s..y0 + (n + 4) * s {
            for x in x0 - 4 * s..x0 + (n + 4) * s {
                put(x, y, (style.paper)(x, y));
            }
        }
        let mid = n as f32 / 2.0;
        for (k, &d) in code.dark.iter().enumerate() {
            let (col, row) = (k % code.width, k / code.width);
            if !d || (style.logo && (col as f32 + 0.5 - mid).abs() < n as f32 * 0.11 && (row as f32 + 0.5 - mid).abs() < n as f32 * 0.11) {
                continue;
            }
            for yy in 0..s {
                for xx in 0..s {
                    let (dx, dy) = (xx as f32 + 0.5 - s as f32 / 2.0, yy as f32 + 0.5 - s as f32 / 2.0);
                    // the corner squares stay square, as on most styled codes
                    let eye = (col < 7 || col >= code.width - 7) && (row < 7 || row >= code.width - 7);
                    if style.dots && !eye && dx * dx + dy * dy > (s as f32 * 0.45).powi(2) {
                        continue;
                    }
                    put(x0 + col as u32 * s + xx, y0 + row as u32 * s + yy, (style.ink)(col, row, code.width));
                }
            }
        }
        if style.logo {
            // an orange round mark on white, a fifth of the code wide
            let (c, r) = ((x0 + n * s / 2) as f32, n as f32 * s as f32 * 0.1);
            for y in y0..y0 + n * s {
                for x in x0..x0 + n * s {
                    let (dx, dy) = (x as f32 - c, y as f32 - (y0 + n * s / 2) as f32);
                    if dx.abs() < r * 1.1 && dy.abs() < r * 1.1 {
                        put(x, y, if dx * dx + dy * dy < r * r { [255, 120, 0] } else { [255, 255, 255] });
                    }
                }
            }
        }
    }

    #[test]
    fn codes_in_colors_dots_and_with_a_logo() {
        let white: fn(u32, u32) -> [u8; 3] = |_, _| [255, 255, 255];
        let styles: [(&str, Style); 9] = [
            ("navy on light blue", Style { ink: |_, _, _| [25, 45, 130], paper: |_, _| [205, 225, 250], dots: false, logo: false }),
            ("rainbow", Style { ink: |c, _, n| hue(c as f32 * 359.0 / n as f32), paper: white, dots: false, logo: false }),
            ("white on dark purple", Style { ink: |_, _, _| [250, 250, 250], paper: |_, _| [55, 20, 85], dots: false, logo: false }),
            ("dots", Style { ink: |_, _, _| [20, 20, 20], paper: white, dots: true, logo: false }),
            ("a logo", Style { ink: |_, _, _| [30, 30, 30], paper: white, dots: false, logo: true }),
            ("red on green", Style { ink: |_, _, _| [200, 60, 60], paper: |_, _| [60, 170, 60], dots: false, logo: false }),
            (
                "on a gradient",
                Style {
                    ink: |_, _, _| [20, 30, 70],
                    paper: |x, y| [255, (200 + (x + y) % 56) as u8, (150 + (x * 3) % 100) as u8],
                    dots: false,
                    logo: false,
                },
            ),
            (
                "many colors",
                Style {
                    ink: |c, r, _| [[200, 0, 0], [0, 120, 0], [0, 0, 200], [150, 0, 150]][(c + r) % 4],
                    paper: white,
                    dots: false,
                    logo: false,
                },
            ),
            ("orange on white", Style { ink: |_, _, _| [255, 140, 0], paper: white, dots: false, logo: false }),
        ];
        let (w, h) = (1500u32, 1500u32);
        let mut page = vec![240u8; (w * h * 4) as usize];
        let mut wanted = Vec::new();
        for (i, (name, style)) in styles.iter().enumerate() {
            let text = format!("https://example.com/{}", name.replace(' ', "-"));
            let code = crate::qrunner::qr::make(&text, if style.logo { 3 } else { 1 }).unwrap();
            draw(&mut page, w, &code, 60 + (i as u32 % 3) * 480, 60 + (i as u32 / 3) * 480, 9, style);
            wanted.push((*name, text));
        }
        let found = scan_screen(&page, w, h);
        let missing: Vec<&str> = wanted.iter().filter(|(_, t)| !found.iter().any(|f| &f.text == t)).map(|(n, _)| *n).collect();
        assert!(missing.is_empty(), "not found: {missing:?}");
        assert_eq!(found.len(), 9, "{found:?}");
    }

    #[test]
    fn codes_at_an_angle() {
        // drawn turned about their middle: each page pixel looks up the square it falls on
        let (w, h) = (1800u32, 700u32);
        let mut g = vec![250u8; (w * h) as usize];
        let qr = crate::qrunner::qr::make("https://example.com/tilted", 1).unwrap();
        let (bars, bw) = ean13("4006381333931", 1);
        // modules, columns, rows (1: bars), module width and height, angle, middle x
        type Shape<'a> = (&'a [bool], usize, usize, f32, f32, f32, f32);
        let shapes: [Shape; 4] = [
            (&qr.dark, qr.width, qr.width, 7.0, 7.0, 30.0, 300.0),
            (&bars, bw, 1, 3.0, 150.0, 20.0, 750.0),
            (&bars, bw, 1, 3.0, 150.0, 45.0, 1150.0),
            (&bars, bw, 1, 3.0, 150.0, -60.0, 1550.0),
        ];
        for (dark, cols, rows, sx, sy, deg, cx) in shapes {
            let (sin, cos) = deg.to_radians().sin_cos();
            let (cw, ch) = (cols as f32 * sx, if rows == 1 { sy } else { rows as f32 * sy });
            for y in 0..h {
                for x in 0..w {
                    let (dx, dy) = (x as f32 - cx, y as f32 - 350.0);
                    let (u, v) = (dx * cos + dy * sin + cw / 2.0, -dx * sin + dy * cos + ch / 2.0);
                    if u < 0.0 || v < 0.0 || u >= cw || v >= ch {
                        continue;
                    }
                    let (col, row) = ((u / sx) as usize, if rows == 1 { 0 } else { (v / sy) as usize });
                    if dark[row * cols + col] {
                        g[(y * w + x) as usize] = 20;
                    }
                }
            }
        }
        let found = scan(g, w, h);
        let texts: Vec<&str> = found.iter().map(|f| f.text.as_str()).collect();
        assert!(texts.contains(&"https://example.com/tilted"), "{found:?}");
        assert_eq!(texts.iter().filter(|t| **t == "4006381333931").count(), 3, "{found:?}");
    }

    #[test]
    fn a_page_of_text_and_stripes_has_no_codes() {
        // lines of word-like strokes, rules and a striped bar, as on an article or a settings page
        let (w, h) = (1600u32, 1000u32);
        let mut g = vec![250u8; (w * h) as usize];
        let mut seed = 7u32;
        let mut next = |m: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) % m
        };
        for line in 0..34 {
            let y0 = 20 + line * 28;
            let mut x = 40;
            while x < w - 60 {
                let word = 20 + next(90);
                let end = (x + word).min(w - 40);
                while x < end {
                    let (stroke, gap) = (1 + next(3), 1 + next(4));
                    for y in y0..y0 + 10 + next(5) {
                        for xx in x..(x + stroke).min(w) {
                            g[(y * w + xx) as usize] = 30;
                        }
                    }
                    x += stroke + gap;
                }
                x += 8 + next(6);
            }
        }
        for y in 970..990 {
            for x in 0..w {
                g[(y * w + x) as usize] = if (x / 3) % 2 == 0 { 40 } else { 230 };
            }
        }
        let found = scan(g, w, h);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_4k_screen_full_of_codes_and_one_without() {
        let texts: Vec<String> =
            (0..12).map(|i| if i == 5 { "long text ".repeat(100) } else { format!("https://example.com/page/{i}") }).collect();
        let qrs: Vec<_> = texts.iter().map(|t| crate::qrunner::qr::make(t, 1).unwrap()).collect();
        let (bars, bw) = ean13("5601234567892", 60);
        let mut codes: Vec<(&[bool], usize, u32, u32, u32)> = qrs
            .iter()
            .enumerate()
            .map(|(i, q)| (&q.dark[..], q.width, 120 + (i as u32 % 4) * 900, 100 + (i as u32 / 4) * 640, 4))
            .collect();
        codes.push((&bars, bw, 3300, 1950, 2));
        codes.push((&bars, bw, 3500, 1950, 1));
        let g = page(3840, 2160, &codes);
        let start = std::time::Instant::now();
        let found = scan(g, 3840, 2160);
        let took = start.elapsed();
        let mut got: Vec<&str> = found.iter().filter(|f| f.kind == "QR code").map(|f| f.text.as_str()).collect();
        got.sort();
        let mut want: Vec<&str> = texts.iter().map(String::as_str).collect();
        want.sort();
        assert_eq!(got, want, "{} found in {took:?}", found.len());
        assert!(found.iter().any(|f| f.text == "5601234567892"), "{found:?}");
        eprintln!("4K, 14 codes: {} found in {took:?}", found.len());
        // noise and no code: nothing, without hanging
        let noise: Vec<u8> = (0..3840u32 * 2160).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        let start = std::time::Instant::now();
        assert!(scan(noise, 3840, 2160).is_empty());
        eprintln!("4K noise: {:?}", start.elapsed());
    }

    #[test]
    fn made_codes_read_back_in_any_script() {
        // CJK in UTF-8 looks like Kanji to the QR optimizer: it must stay bytes
        let texts = ["日本語のテキスト", "한국어 텍스트", "中文文本", "مرحبا 😀 שלום", "https://example.com/x"];
        for text in texts {
            let qr = crate::qrunner::qr::make(text, 1).unwrap();
            let found = scan(page(400, 400, &[(&qr.dark, qr.width, 40, 40, 6)]), 400, 400);
            assert_eq!(found.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), [text]);
        }
    }

    #[test]
    fn nothing_on_an_empty_or_tiny_page() {
        assert!(scan(vec![255; 400 * 300], 400, 300).is_empty());
        assert!(scan(vec![0; 10 * 10], 10, 10).is_empty());
        assert!(scan(vec![], 400, 300).is_empty());
    }

    #[test]
    fn links_are_only_http_and_https() {
        assert!(is_link("https://example.com/x"));
        assert!(is_link("http://example.com"));
        assert!(!is_link("javascript:alert(1)"));
        assert!(!is_link("file:///etc/passwd"));
        assert!(!is_link("WIFI:S:Home;T:WPA;;"));
        assert!(!is_link("5601234567892"));
    }

    #[test]
    fn gray_from_rgba() {
        assert_eq!(gray(&[255, 255, 255, 255, 0, 0, 0, 255, 255, 0, 0, 255], 3, 1), vec![255, 0, 76]);
    }
}
