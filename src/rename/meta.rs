//! What PowerRename's variables read from a file: EXIF date taken and camera (JPEG and
//! TIFF-based raws) and a picture's size. Only the start of the file is read.
//! shortcut: HEIC/AVIF and PNG's eXIf aren't read (their date falls back to the file's), add them if people ask.

use std::io::Read;
use std::path::Path;

/// A date and time as the variables show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stamp {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// 0 Sunday
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub millis: u32,
}

impl Stamp {
    /// Weekday worked out from the date (EXIF gives none).
    pub fn new(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32, millis: u32) -> Self {
        Stamp { year, month, day, weekday: weekday(year, month, day), hour, minute, second, millis }
    }

    /// A file time, in local time.
    pub fn local(at: std::time::SystemTime) -> Option<Self> {
        let tm = crate::awake::clock::local_tm(at)?;
        let millis = at.duration_since(std::time::UNIX_EPOCH).ok()?.subsec_millis();
        Some(Stamp {
            year: tm.tm_year + 1900,
            month: (tm.tm_mon + 1) as u32,
            day: tm.tm_mday as u32,
            weekday: tm.tm_wday as u32,
            hour: tm.tm_hour as u32,
            minute: tm.tm_min as u32,
            second: tm.tm_sec as u32,
            millis,
        })
    }
}

/// 0 Sunday ... 6 Saturday (days since 1970-01-01, a Thursday).
fn weekday(year: i32, month: u32, day: u32) -> u32 {
    // days_from_civil (Howard Hinnant)
    let y = if month <= 2 { year - 1 } else { year } as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (days + 4).rem_euclid(7) as u32
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meta {
    pub taken: Option<Stamp>,
    pub camera: Option<String>,
    pub size: Option<(u32, u32)>,
}

/// Reads what it can. Never fails: what it can't read is None.
pub fn read(path: &Path) -> Meta {
    let mut head = Vec::new();
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.take(256 * 1024).read_to_end(&mut head);
    }
    parse(&head)
}

pub fn parse(b: &[u8]) -> Meta {
    let mut meta = Meta::default();
    if b.starts_with(&[0xFF, 0xD8]) {
        jpeg(b, &mut meta);
    } else if b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") {
        tiff(b, &mut meta, true);
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") && b.len() >= 24 {
        meta.size = Some((be32(&b[16..]), be32(&b[20..])));
    } else if (b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a")) && b.len() >= 10 {
        meta.size = Some((le16(&b[6..]) as u32, le16(&b[8..]) as u32));
    } else if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        meta.size = webp_size(b);
    } else if b.starts_with(b"BM") && b.len() >= 26 {
        let w = le32(&b[18..]) as i32;
        let h = le32(&b[22..]) as i32;
        meta.size = Some((w.unsigned_abs(), h.unsigned_abs()));
    }
    meta.size = meta.size.filter(|(w, h)| *w > 0 && *h > 0);
    meta
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

fn jpeg(b: &[u8], meta: &mut Meta) {
    let mut at = 2;
    while at + 4 <= b.len() {
        if b[at] != 0xFF {
            return;
        }
        let marker = b[at + 1];
        // fill bytes and markers without a length
        if marker == 0xFF || (0xD0..=0xD9).contains(&marker) || marker == 0x01 {
            at += if marker == 0xFF { 1 } else { 2 };
            continue;
        }
        let len = u16::from_be_bytes([b[at + 2], b[at + 3]]) as usize;
        if len < 2 {
            return;
        }
        let body = &b[at + 4..(at + 2 + len).min(b.len())];
        match marker {
            0xE1 if body.starts_with(b"Exif\0\0") => tiff(&body[6..], meta, false),
            // start of frame: the picture's size (not DHT C4, JPG C8, DAC CC)
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                if body.len() >= 5 {
                    let h = u16::from_be_bytes([body[1], body[2]]) as u32;
                    let w = u16::from_be_bytes([body[3], body[4]]) as u32;
                    meta.size = Some((w, h));
                }
                return;
            }
            // the picture data starts: nothing more to read
            0xDA => return,
            _ => {}
        }
        at += 2 + len;
    }
}

/// EXIF's TIFF structure: IFD0 (camera, size of a TIFF file) and the Exif IFD (date taken).
fn tiff(t: &[u8], meta: &mut Meta, whole_file: bool) {
    if t.len() < 8 {
        return;
    }
    let le = &t[..2] == b"II";
    let u16_at = |o: usize| t.get(o..o + 2).map(|s| if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) });
    let u32_at = |o: usize| {
        t.get(o..o + 4)
            .map(|s| if le { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) })
    };
    // an entry: tag, type, count, value (or where it is)
    let entries = |ifd: usize| -> Vec<(u16, u16, u32, usize)> {
        let Some(n) = u16_at(ifd) else { return Vec::new() };
        (0..n as usize)
            .filter_map(|i| {
                let e = ifd + 2 + i * 12;
                Some((u16_at(e)?, u16_at(e + 2)?, u32_at(e + 4)?, e + 8))
            })
            .collect()
    };
    let ascii = |kind: u16, count: u32, at: usize| -> Option<String> {
        if kind != 2 {
            return None;
        }
        let start = if count > 4 { u32_at(at)? as usize } else { at };
        let raw = t.get(start..start + count as usize)?;
        let text = String::from_utf8_lossy(raw).trim_matches(char::from(0)).trim().to_string();
        (!text.is_empty()).then_some(text)
    };
    let number = |kind: u16, at: usize| -> Option<u32> {
        match kind {
            3 => u16_at(at).map(u32::from),
            4 => u32_at(at),
            _ => None,
        }
    };
    let Some(ifd0) = u32_at(4) else { return };
    let mut exif_ifd = None;
    let mut changed = None;
    let mut size = (None, None);
    for (tag, kind, count, at) in entries(ifd0 as usize) {
        match tag {
            0x0110 => meta.camera = ascii(kind, count, at),
            0x0132 => changed = ascii(kind, count, at),
            0x8769 => exif_ifd = u32_at(at),
            0x0100 if whole_file => size.0 = number(kind, at),
            0x0101 if whole_file => size.1 = number(kind, at),
            _ => {}
        }
    }
    let mut taken = None;
    if let Some(ifd) = exif_ifd {
        for (tag, kind, count, at) in entries(ifd as usize) {
            match tag {
                0x9003 => taken = ascii(kind, count, at),
                0xA002 if meta.size.is_none() && size.0.is_none() => size.0 = number(kind, at),
                0xA003 if meta.size.is_none() && size.1.is_none() => size.1 = number(kind, at),
                _ => {}
            }
        }
    }
    meta.taken = taken.or(changed).as_deref().and_then(exif_date);
    if let (Some(w), Some(h)) = size {
        meta.size = Some((w, h));
    }
}

/// "2026:08:14 18:30:05" (EXIF's local time).
fn exif_date(s: &str) -> Option<Stamp> {
    let n = |range: std::ops::Range<usize>| s.get(range)?.parse::<u32>().ok();
    let (year, month, day) = (n(0..4)?, n(5..7)?, n(8..10)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || year == 0 {
        return None;
    }
    Some(Stamp::new(year as i32, month, day, n(11..13).unwrap_or(0), n(14..16).unwrap_or(0), n(17..19).unwrap_or(0), 0))
}

fn webp_size(b: &[u8]) -> Option<(u32, u32)> {
    let chunk = b.get(12..16)?;
    let d = b.get(20..30)?;
    match chunk {
        b"VP8 " => Some(((le16(&d[6..]) & 0x3FFF) as u32, (le16(&d[8..]) & 0x3FFF) as u32)),
        b"VP8L" => {
            let bits = le32(&d[1..]);
            Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
        }
        b"VP8X" => {
            let w = u32::from_le_bytes([d[4], d[5], d[6], 0]) + 1;
            let h = u32::from_le_bytes([d[7], d[8], d[9], 0]) + 1;
            Some((w, h))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A little-endian TIFF block: IFD0 with Model and a pointer to the
    /// Exif IFD holding DateTimeOriginal.
    fn exif_block() -> Vec<u8> {
        let mut t = Vec::new();
        t.extend_from_slice(b"II*\0");
        t.extend_from_slice(&8u32.to_le_bytes());
        // IFD0 at 8: 2 entries
        t.extend_from_slice(&2u16.to_le_bytes());
        let model = b"Pixel 9\0";
        let entry = |t: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
            t.extend_from_slice(&tag.to_le_bytes());
            t.extend_from_slice(&kind.to_le_bytes());
            t.extend_from_slice(&count.to_le_bytes());
            t.extend_from_slice(&value.to_le_bytes());
        };
        // IFD0 ends at 8 + 2 + 24 + 4 = 38, Model at 38, Exif IFD at 46
        entry(&mut t, 0x0110, 2, model.len() as u32, 38);
        entry(&mut t, 0x8769, 4, 1, 46);
        t.extend_from_slice(&0u32.to_le_bytes());
        t.extend_from_slice(model);
        // Exif IFD at 46: 1 entry, the date at 46 + 2 + 12 + 4 = 64
        t.extend_from_slice(&1u16.to_le_bytes());
        let date = b"2026:08:14 18:30:05\0";
        entry(&mut t, 0x9003, 2, date.len() as u32, 64);
        t.extend_from_slice(&0u32.to_le_bytes());
        t.extend_from_slice(date);
        t
    }

    #[test]
    fn a_jpeg_photo_gives_its_date_camera_and_size() {
        let exif = exif_block();
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE1];
        j.extend_from_slice(&((exif.len() + 8) as u16).to_be_bytes());
        j.extend_from_slice(b"Exif\0\0");
        j.extend_from_slice(&exif);
        // SOF0: length 17, precision 8, height 3000, width 4000
        j.extend_from_slice(&[0xFF, 0xC0, 0, 17, 8, 0x0B, 0xB8, 0x0F, 0xA0]);
        j.extend_from_slice(&[0; 12]);
        let m = parse(&j);
        assert_eq!(m.camera.as_deref(), Some("Pixel 9"));
        assert_eq!(m.taken, Some(Stamp::new(2026, 8, 14, 18, 30, 5, 0)));
        assert_eq!(m.taken.unwrap().weekday, 5); // a Friday
        assert_eq!(m.size, Some((4000, 3000)));
    }

    #[test]
    fn sizes_are_read_from_each_kind_of_picture() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend_from_slice(&640u32.to_be_bytes());
        png.extend_from_slice(&480u32.to_be_bytes());
        assert_eq!(parse(&png).size, Some((640, 480)));
        assert_eq!(parse(b"GIF89a\x20\x03\x58\x02rest").size, Some((800, 600)));
        let mut bmp = b"BM".to_vec();
        bmp.resize(18, 0);
        bmp.extend_from_slice(&100i32.to_le_bytes());
        bmp.extend_from_slice(&(-50i32).to_le_bytes());
        assert_eq!(parse(&bmp).size, Some((100, 50)));
        let mut webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
        webp.extend_from_slice(&[0x7F, 0x07, 0, 0x37, 0x04, 0]); // 1920 x 1080
        assert_eq!(parse(&webp).size, Some((1920, 1080)));
        // not a picture, or cut short: nothing, never a panic
        assert_eq!(parse(b"hello"), Meta::default());
        assert_eq!(parse(&[0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF]), Meta::default());
        assert_eq!(parse(b"II*\0\xff\xff\xff\xff"), Meta::default());
    }

    #[test]
    fn weekdays_are_right() {
        assert_eq!(weekday(1970, 1, 1), 4);
        assert_eq!(weekday(2026, 12, 18), 5);
        assert_eq!(weekday(2000, 2, 29), 2);
    }
}

#[cfg(test)]
mod hunt_tests {
    use super::*;
    use crate::hunt;

    #[test]
    fn photo_details_survive_broken_and_hostile_files() {
        for bytes in hunt::files() {
            let _ = parse(&bytes);
        }
        let mut rng = hunt::Rng::new(0x3e7a);
        for (_, bytes) in hunt::pictures() {
            let _ = parse(&bytes);
            // the start of each, with every later byte changed at random
            for _ in 0..50 {
                let mut b = bytes.clone();
                let n = rng.below(64) as usize;
                b.extend(rng.bytes(n));
                for _ in 0..4 {
                    let at = rng.below(b.len() as u64) as usize;
                    if at >= 4 {
                        b[at] = rng.next() as u8;
                    }
                }
                let _ = parse(&b);
            }
        }
        // EXIF in a JPEG, and TIFF blocks, made of random entries pointing anywhere
        for i in 0..3000 {
            let mut t = if i % 2 == 0 { b"II*\0".to_vec() } else { b"MM\0*".to_vec() };
            let n = 4 + rng.below(200) as usize;
            t.extend(rng.bytes(n));
            let _ = parse(&t);
            let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1, ((t.len() + 8) >> 8) as u8, (t.len() + 8) as u8];
            jpeg.extend_from_slice(b"Exif\0\0");
            jpeg.extend(&t);
            let _ = parse(&jpeg);
        }
        for text in hunt::texts() {
            let _ = exif_date(&text);
        }
        let _ = read(Path::new("/nowhere/at/all.jpg"));
        let _ = read(Path::new("/"));
    }
}
