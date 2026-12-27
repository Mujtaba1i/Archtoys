//! Making QR codes: the smallest code that holds the text at the chosen error correction, then
//! the strongest correction that still fits that size (as ha.mr's page asks lean-qr for).
use image::ImageEncoder as _;
use qrcode::{bits::Bits, EcLevel, QrCode, Version};

/// L 7%, M 15%, Q 25%, H 30% of the code can be damaged.
pub const LEVELS: [EcLevel; 4] = [EcLevel::L, EcLevel::M, EcLevel::Q, EcLevel::H];

pub struct Code {
    /// squares across (and down), without the quiet border
    pub width: usize,
    /// row by row, true = dark
    pub dark: Vec<bool>,
    /// 0 L to 3 H: the level it got, the chosen one or stronger (the tests check it)
    #[cfg_attr(not(test), allow(dead_code))]
    pub level: usize,
}

/// `min` is 0 L to 3 H. Err when the text is too long for any QR code.
pub fn make(text: &str, min: usize) -> Result<Code, String> {
    let min = min.min(3);
    let fits = |v: i16, l: usize| {
        if text.is_ascii() {
            return QrCode::with_version(text.as_bytes(), Version::Normal(v), LEVELS[l]).ok();
        }
        // UTF-8 bytes only: the optimizer takes bytes like those of 日本 for Kanji (Shift JIS), and
        // scanners then read other characters
        let mut bits = Bits::new(Version::Normal(v));
        bits.push_byte_data(text.as_bytes()).ok()?;
        bits.push_terminator(LEVELS[l]).ok()?;
        QrCode::with_bits(bits, LEVELS[l]).ok()
    };
    let version = (1..=40).find(|&v| fits(v, min).is_some()).ok_or("too long for a QR code")?;
    let (level, code) = (min..4).rev().find_map(|l| fits(version, l).map(|c| (l, c))).ok_or("too long for a QR code")?;
    Ok(Code { width: code.width(), dark: code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect(), level })
}

/// Scanners want 4 light squares around the code.
pub const BORDER: usize = 4;

impl Code {
    fn at(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.width + x]
    }

    /// One path of squares, black on white, the border included.
    pub fn svg(&self) -> String {
        let size = self.width + 2 * BORDER;
        let mut path = String::new();
        for y in 0..self.width {
            let mut x = 0;
            while x < self.width {
                if !self.at(x, y) {
                    x += 1;
                    continue;
                }
                // a run of dark squares in one rectangle
                let start = x;
                while x < self.width && self.at(x, y) {
                    x += 1;
                }
                path += &format!("M{} {}h{}v1h-{}z", start + BORDER, y + BORDER, x - start, x - start);
            }
        }
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {size} {size}\" shape-rendering=\"crispEdges\">\
             <rect width=\"{size}\" height=\"{size}\" fill=\"#fff\"/><path d=\"{path}\" fill=\"#000\"/></svg>\n"
        )
    }

    /// RGBA, `scale` pixels a square, `border` light squares around.
    pub fn rgba(&self, scale: usize, border: usize) -> (Vec<u8>, usize) {
        let size = (self.width + 2 * border) * scale;
        let mut out = vec![255u8; size * size * 4];
        for y in 0..size {
            for x in 0..size {
                let (cx, cy) = ((x / scale).wrapping_sub(border), (y / scale).wrapping_sub(border));
                if cx < self.width && cy < self.width && self.at(cx, cy) {
                    let i = (y * size + x) * 4;
                    out[i..i + 3].fill(0);
                }
            }
        }
        (out, size)
    }

    /// A PNG file, 10 pixels a square.
    pub fn png(&self) -> Result<Vec<u8>, String> {
        let (rgba, size) = self.rgba(10, BORDER);
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(&rgba, size as u32, size as u32, image::ExtendedColorType::Rgba8)
            .map_err(|e| e.to_string())?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smallest_size_then_strongest_level() {
        // ha.mr's QR text: alphanumeric, 21 squares at the smallest
        let c = make("HTTPS://HA.MR/9KK/TR/NJ82/S4$", 0).unwrap();
        assert_eq!(c.width, 25);
        // the smallest size that holds it at L also holds it at a stronger level
        assert!(c.level >= 1, "{}", c.level);
        let h = make("HTTPS://HA.MR/9KK/TR/NJ82/S4$", 3).unwrap();
        assert_eq!(h.level, 3);
        assert!(h.width >= c.width);
        // never below the chosen level
        for min in 0..4 {
            assert!(make("https://www.amazon.com/dp/B0D1XD1ZV3", min).unwrap().level >= min);
        }
        assert!(make(&"x".repeat(3000), 0).is_err());
    }

    #[test]
    fn pictures() {
        let c = make("hello", 1).unwrap();
        let svg = c.svg();
        assert!(svg.starts_with("<svg") && svg.contains(&format!("viewBox=\"0 0 {0} {0}\"", c.width + 8)));
        let (rgba, size) = c.rgba(2, BORDER);
        assert_eq!(size, (c.width + 8) * 2);
        // the border is white, the top-left finder's corner is black
        assert_eq!(&rgba[..4], &[255, 255, 255, 255]);
        let i = (8 * size + 8) * 4;
        assert_eq!(&rgba[i..i + 4], &[0, 0, 0, 255]);
        assert!(c.png().unwrap().starts_with(b"\x89PNG"));
    }
}
