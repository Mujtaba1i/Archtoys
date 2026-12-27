//! Reading the QR codes and barcodes in a screenshot (rxing, a Rust ZXing). Runs on its own
//! thread: the caller hands it a gray copy, which is dropped when the scan ends.
use rxing::BarcodeFormat;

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

/// Every code in the gray picture, each once.
pub fn scan(gray: Vec<u8>, width: u32, height: u32) -> Vec<Found> {
    if width < 21 || height < 21 || gray.len() < (width * height) as usize {
        return Vec::new();
    }
    // rxing takes the picture, the box search needs it after
    let results = rxing::helpers::detect_multiple_in_luma(gray.clone(), width, height).unwrap_or_default();
    let mut found: Vec<Found> = Vec::new();
    for r in results {
        let points: Vec<(f32, f32)> = r.getPoints().iter().map(|p| (p.x, p.y)).collect();
        let bars = !matches!(r.getBarcodeFormat(), BarcodeFormat::QR_CODE | BarcodeFormat::MICRO_QR_CODE);
        let Some((x, y, w, h)) = code_box(&gray, width, height, &points, bars) else { continue };
        let f = Found { text: r.getText().to_string(), kind: kind(r.getBarcodeFormat()), x, y, w, h, link: is_link(r.getText()) };
        // the same code read twice: keep one
        if !found.iter().any(|o| o.text == f.text && overlap(o, &f)) {
            found.push(f);
        }
    }
    found.sort_by_key(|f| (f.y, f.x));
    found
}

fn overlap(a: &Found, b: &Found) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// rxing gives a QR code's corners and a barcode's scan line, not quite the code's edges: grow
/// the box side by side while the line just outside still has a dark pixel. The code's quiet
/// border (light all round) stops it. A barcode's gaps between bars are stepped over: up to 4
/// bars wide, as EAN, UPC and Code 128 allow, less than their quiet border.
fn code_box(gray: &[u8], width: u32, height: u32, points: &[(f32, f32)], bars: bool) -> Option<(u32, u32, u32, u32)> {
    if points.is_empty() {
        return None;
    }
    let clamp = |v: f32, max: u32| (v.floor().max(0.0) as u32).min(max - 1);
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
