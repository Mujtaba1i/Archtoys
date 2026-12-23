//! The color names and search index, prebuilt and gzipped into the app (2.2 MB -> 1.5 MB).
//! Unpacked on first use into ~/.cache/archtoys and reused until the index changes. Nothing is parsed at startup.
//! Rebuild from `data/colornames.csv` and the CSS names: cargo test --locked write_name_index -- --ignored

use crate::color::Rgb;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static BIN_GZ: &[u8] = include_bytes!("../data/names-index.bin.gz");
static TEXT_GZ: &[u8] = include_bytes!("../data/names-index.txt.gz");
static INDEX: OnceLock<(&'static [u8], &'static str)> = OnceLock::new();

/// Unpacked once and kept for the app's life.
fn index() -> &'static (&'static [u8], &'static str) {
    INDEX.get_or_init(|| {
        let dir = cache_dir();
        let bin = unpacked(dir.as_deref(), "bin", BIN_GZ);
        // a cached .txt that isn't UTF-8 can only be tampered with: use our own
        let text = String::from_utf8(unpacked(dir.as_deref(), "txt", TEXT_GZ))
            .or_else(|_| String::from_utf8(inflate(TEXT_GZ)))
            .expect("names-index.txt.gz is UTF-8");
        (Box::leak(bin.into_boxed_slice()), Box::leak(text.into_boxed_str()))
    })
}
fn bin() -> &'static [u8] {
    index().0
}
fn text() -> &'static str {
    index().1
}

/// None in tests, so they never touch the real cache, and when there's no usable home.
fn cache_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_CACHE_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(".cache")))?;
    (!cfg!(test) && dir.is_absolute()).then(|| dir.join("archtoys"))
}

fn inflate(gz: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    flate2::read::GzDecoder::new(gz).read_to_end(&mut data).expect("the built-in names index unpacks");
    data
}

/// Reuses the cache file named after the gzip trailer's CRC-32 and length while it still matches, else unpacks
/// and caches it (memory only when `dir` can't be written). Cache files of an older index are removed.
fn unpacked(dir: Option<&Path>, ext: &str, gz: &[u8]) -> Vec<u8> {
    let le = |at: usize| u32::from_le_bytes(gz[at..at + 4].try_into().expect("4 bytes"));
    let (crc, len) = (le(gz.len() - 8), le(gz.len() - 4));
    let name = format!("names-index-{crc:08x}{len:08x}.{ext}");
    if let Some(data) = dir.and_then(|d| std::fs::read(d.join(&name)).ok()) {
        let mut sum = flate2::Crc::new();
        sum.update(&data);
        if data.len() == len as usize && sum.sum() == crc {
            return data;
        }
    }
    let data = inflate(gz);
    if let Some(dir) = dir {
        if std::fs::create_dir_all(dir).is_ok() && crate::config::write_atomic(&dir.join(&name), &data).is_ok() {
            for old in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let n = old.file_name().to_string_lossy().into_owned();
                if n != name && n.starts_with("names-index-") && n.ends_with(&format!(".{ext}")) {
                    let _ = std::fs::remove_file(old.path());
                }
            }
        }
    }
    data
}

// .bin, little-endian: "ATNI", u32 counts (names, CSS names, items, words), then the records:
//   name (20 B): OKLab f32 x3, r g b, text offset u32, len u8. CSV names by lightness, then the CSS names
//   item (22 B): name index u16, search-form offset u32, len u8, quality u8, alphabetical rank u16, OKLCH f32 x3
//   word  (7 B): offset u32, len u8, how many names use it u16. Sorted alphabetically
const HEADER: usize = 20;
const NAME: usize = 20;
const ITEM: usize = 22;
const WORD: usize = 7;

fn u32_at(o: usize) -> u32 {
    u32::from_le_bytes(*record::<4>(o))
}
fn f32_at(o: usize) -> f32 {
    f32::from_bits(u32_at(o))
}
fn f32x3_at(o: usize) -> [f32; 3] {
    [f32_at(o), f32_at(o + 4), f32_at(o + 8)]
}
/// One record, bounds-checked once (searching reads every record per keystroke).
fn record<const N: usize>(o: usize) -> &'static [u8; N] {
    bin()[o..o + N].try_into().expect("names-index.bin is cut short")
}
fn le_f32(r: &[u8], i: usize) -> f32 {
    f32::from_le_bytes([r[i], r[i + 1], r[i + 2], r[i + 3]])
}
fn le_text(r: &[u8], i: usize) -> &'static str {
    let start = u32::from_le_bytes([r[i], r[i + 1], r[i + 2], r[i + 3]]) as usize;
    &text()[start..start + usize::from(r[i + 4])]
}
fn count(n: usize) -> usize {
    u32_at(4 + 4 * n) as usize
}

/// A color name from the names list (or a CSS name, for the search).
#[derive(Clone, Copy)]
pub(crate) struct Name {
    pub name: &'static str,
    pub rgb: Rgb,
    pub lab: [f32; 3],
}

/// How many names the nearest-name lookup uses (sorted by lightness).
pub(crate) fn name_count() -> usize {
    count(0)
}

fn name_offset(i: usize) -> usize {
    HEADER + i * NAME
}

/// OKLab lightness of name `i`: the nearest-name lookup's fast path.
#[inline]
pub(crate) fn lightness(i: usize) -> f32 {
    f32_at(name_offset(i))
}

#[inline]
pub(crate) fn name(i: usize) -> Name {
    let r: &[u8; NAME] = record(name_offset(i));
    Name { lab: [le_f32(r, 0), le_f32(r, 4), le_f32(r, 8)], rgb: (r[12], r[13], r[14]), name: le_text(r, 15) }
}

/// Matching reads only these fields. The name, color and OKLab come from the names table on demand.
#[derive(Clone, Copy)]
pub(crate) struct Item {
    name_index: u16,
    /// The name as `search::normalize` writes it, e.g. "a l orange" for "À l’Orange".
    pub norm: &'static str,
    /// OKLCH: lightness, chroma, hue in degrees.
    pub lch: [f32; 3],
    /// Points for a good name: 5 if marked "good name", 3 if a CSS name, 2 if short.
    pub quality: u8,
    /// Position in alphabetical order, the last tie-breaker.
    pub rank: u32,
}

pub(crate) fn item_count() -> usize {
    count(2)
}

fn items_start() -> usize {
    HEADER + (count(0) + count(1)) * NAME
}

impl Item {
    pub(crate) fn name(&self) -> &'static str {
        name(usize::from(self.name_index)).name
    }
    pub(crate) fn rgb(&self) -> Rgb {
        name(usize::from(self.name_index)).rgb
    }
    pub(crate) fn lab(&self) -> [f32; 3] {
        f32x3_at(name_offset(usize::from(self.name_index)))
    }
}

pub(crate) fn item(i: usize) -> Item {
    item_at(items_start() + i * ITEM)
}

#[inline]
fn item_at(o: usize) -> Item {
    let r: &[u8; ITEM] = record(o);
    Item {
        name_index: u16::from_le_bytes([r[0], r[1]]),
        norm: le_text(r, 2),
        quality: r[7],
        rank: u32::from(u16::from_le_bytes([r[8], r[9]])),
        lch: [le_f32(r, 10), le_f32(r, 14), le_f32(r, 18)],
    }
}

pub(crate) fn items() -> impl Iterator<Item = Item> {
    let start = items_start();
    (0..item_count()).map(move |i| item_at(start + i * ITEM))
}

fn words_start() -> usize {
    items_start() + item_count() * ITEM
}

/// Every distinct word in the search forms, alphabetical, with how many names use it.
pub(crate) fn words() -> impl Iterator<Item = (&'static str, u32)> {
    let start = words_start();
    (0..count(3)).map(move |i| word_at(start + i * WORD))
}

fn word(i: usize) -> (&'static str, u32) {
    word_at(words_start() + i * WORD)
}

#[inline]
fn word_at(o: usize) -> (&'static str, u32) {
    let r: &[u8; WORD] = record(o);
    (le_text(r, 0), u32::from(u16::from_le_bytes([r[5], r[6]])))
}

pub(crate) fn is_word(w: &str) -> bool {
    let (mut lo, mut hi) = (0, count(3));
    while lo < hi {
        let mid = (lo + hi) / 2;
        match word(mid).0.cmp(w) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => return true,
        }
    }
    false
}

/// Makes the two files from the CSV and the CSS names.
#[cfg(test)]
fn build() -> (Vec<u8>, String) {
    use crate::color::rgb_to_oklab;
    use crate::names::CSS_NAMES;
    use crate::search::normalize;
    use std::collections::{HashMap, HashSet};

    const CSV: &str = include_str!("../data/colornames.csv");
    struct Row {
        name: &'static str,
        rgb: Rgb,
        lab: [f32; 3],
        good: bool,
    }
    let mut csv = vec![];
    for line in CSV.lines().skip(1) {
        // name,#rrggbb,good-name flag   (names contain no commas)
        let mut parts = line.split(',');
        let (Some(name), Some(hex)) = (parts.next(), parts.next()) else { continue };
        let good = parts.next().is_some_and(|flag| flag.trim() == "x");
        if let Some(rgb) = crate::color::parse_hex_flexible(hex) {
            csv.push(Row { name, rgb, lab: rgb_to_oklab(rgb), good });
        }
    }
    csv.sort_by(|a, b| a.lab[0].total_cmp(&b.lab[0]));

    // A CSS name keeps its CSS color (Crimson is #DC143C, as the color card says).
    // Same name and color is kept once, the same name with other colors keeps each.
    let good: HashSet<String> = csv.iter().filter(|e| e.good).map(|e| normalize(e.name)).collect();
    let css: HashSet<String> = CSS_NAMES.iter().map(|(n, _)| normalize(n)).collect();
    struct Pooled {
        name_index: usize,
        norm: String,
        lch: [f32; 3],
        quality: u8,
    }
    let mut pool: Vec<Pooled> = vec![];
    let mut seen: HashSet<(String, Rgb)> = HashSet::new();
    let mut add = |name_index: usize, name: &str, rgb: Rgb, is_css: bool| {
        let norm = normalize(name);
        if !seen.insert((norm.clone(), rgb)) {
            return;
        }
        let lab = rgb_to_oklab(rgb);
        let hue = lab[2].atan2(lab[1]).to_degrees().rem_euclid(360.0);
        let quality = if good.contains(&norm) { 5 } else { 0 } + if is_css { 3 } else { 0 } + if norm.len() <= 10 { 2 } else { 0 };
        pool.push(Pooled { name_index, norm, lch: [lab[0], lab[1].hypot(lab[2]), hue], quality });
    };
    for (k, (name, rgb)) in CSS_NAMES.iter().enumerate() {
        add(csv.len() + k, name, *rgb, true);
    }
    for (i, e) in csv.iter().enumerate() {
        if !css.contains(&normalize(e.name)) {
            add(i, e.name, e.rgb, false);
        }
    }
    let mut order: Vec<usize> = (0..pool.len()).collect();
    order.sort_by(|&a, &b| pool[a].norm.cmp(&pool[b].norm));
    let mut rank = vec![0usize; pool.len()];
    for (r, i) in order.into_iter().enumerate() {
        rank[i] = r;
    }

    let mut bin = b"ATNI".to_vec();
    let mut text = String::new();
    let mut put_text = |bin: &mut Vec<u8>, s: &str| {
        bin.extend((text.len() as u32).to_le_bytes());
        bin.push(u8::try_from(s.len()).expect("a name longer than 255 bytes"));
        text.push_str(s);
    };
    let names: Vec<(&str, Rgb, [f32; 3])> =
        csv.iter().map(|e| (e.name, e.rgb, e.lab)).chain(CSS_NAMES.iter().map(|(n, rgb)| (*n, *rgb, rgb_to_oklab(*rgb)))).collect();

    // the words, and where each first appears in a search form
    let mut word_counts: HashMap<String, (u32, usize)> = HashMap::new();
    {
        let mut at = names.iter().map(|n| n.0.len()).sum::<usize>(); // the search forms come after the names
        for p in &pool {
            let mut start = at;
            for w in p.norm.split(' ') {
                word_counts.entry(w.to_string()).or_insert((0, start)).0 += 1;
                start += w.len() + 1;
            }
            at += p.norm.len();
        }
    }
    let mut words: Vec<(String, u32, usize)> = word_counts.into_iter().map(|(w, (c, o))| (w, c, o)).collect();
    words.sort();

    for n in [csv.len(), CSS_NAMES.len(), pool.len(), words.len()] {
        bin.extend((n as u32).to_le_bytes());
    }
    for (name, rgb, lab) in &names {
        for v in lab {
            bin.extend(v.to_le_bytes());
        }
        bin.extend([rgb.0, rgb.1, rgb.2]);
        put_text(&mut bin, name);
    }
    for (p, r) in pool.iter().zip(&rank) {
        bin.extend(u16::try_from(p.name_index).expect("too many names").to_le_bytes());
        put_text(&mut bin, &p.norm);
        bin.push(p.quality);
        bin.extend(u16::try_from(*r).expect("too many names").to_le_bytes());
        for v in p.lch {
            bin.extend(v.to_le_bytes());
        }
    }
    for (w, c, o) in &words {
        bin.extend((*o as u32).to_le_bytes());
        bin.push(u8::try_from(w.len()).unwrap());
        bin.extend(u16::try_from(*c).unwrap_or(u16::MAX).to_le_bytes());
    }
    (bin, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_is_up_to_date() {
        let (bin, text) = build();
        assert!(
            bin == inflate(BIN_GZ) && text.as_bytes() == inflate(TEXT_GZ),
            "data/names-index.bin.gz/.txt.gz don't match data/colornames.csv and the CSS names (or how they're \
             made changed): cargo test --locked write_name_index -- --ignored"
        );
    }

    fn gzip(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        gz.write_all(data).unwrap();
        gz.finish().unwrap()
    }

    /// Writes data/names-index.bin.gz and .txt.gz.
    #[test]
    #[ignore]
    fn write_name_index() {
        let (bin, text) = build();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        std::fs::write(dir.join("names-index.bin.gz"), gzip(&bin)).unwrap();
        std::fs::write(dir.join("names-index.txt.gz"), gzip(text.as_bytes())).unwrap();
    }

    #[test]
    fn the_cache_is_made_once_reused_and_replaced_when_wrong() {
        let dir = std::env::temp_dir().join(format!("archtoys-names-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data = b"Red Green Blue ".repeat(1000);
        let gz = gzip(&data);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("names-index-00000000deadbeef.bin"), "an older index").unwrap();
        std::fs::write(dir.join("names-index-00000000deadbeef.txt"), "the other file").unwrap();

        // first use: unpacked, cached, the older index's .bin removed
        assert_eq!(unpacked(Some(&dir), "bin", &gz), data);
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(files.len(), 2, "{files:?}");
        let cached = files.iter().find(|p| p.extension().unwrap() == "bin").unwrap().clone();
        assert_eq!(std::fs::read(&cached).unwrap(), data);

        // later starts read the cache: the file is used as is, not written again
        use std::os::unix::fs::MetadataExt;
        let inode = std::fs::metadata(&cached).unwrap().ino();
        assert_eq!(unpacked(Some(&dir), "bin", &gz), data);
        assert_eq!(std::fs::metadata(&cached).unwrap().ino(), inode);

        // a damaged or cut cache file is unpacked again and replaced
        let mut bad = data.clone();
        bad[7] ^= 1;
        std::fs::write(&cached, &bad).unwrap();
        assert_eq!(unpacked(Some(&dir), "bin", &gz), data);
        assert_eq!(std::fs::read(&cached).unwrap(), data);
        std::fs::write(&cached, &data[..100]).unwrap();
        assert_eq!(unpacked(Some(&dir), "bin", &gz), data);
        assert_eq!(std::fs::read(&cached).unwrap(), data);

        // no cache folder that can be written: unpacked in memory every time
        assert_eq!(unpacked(None, "bin", &gz), data);
        std::fs::write(dir.join("a file"), "").unwrap();
        assert_eq!(unpacked(Some(&dir.join("a file").join("x")), "bin", &gz), data);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reads_back_what_was_written() {
        assert!(name_count() > 30_000);
        let red = (0..item_count()).map(item).find(|i| i.name() == "Red").unwrap();
        assert_eq!((red.rgb(), red.norm), ((255, 0, 0), "red"));
        assert!(is_word("barbie") && !is_word("barbi"));
        assert!(words().all(|(w, n)| !w.is_empty() && !w.contains(' ') && n > 0));
        // the whole index lies inside the file
        assert_eq!(words_start() + count(3) * WORD, bin().len());
    }
}
