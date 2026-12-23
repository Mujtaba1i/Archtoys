//! PowerRename without the window: the preview of new names, Problems, and the renames
//! (never over an existing file) with Undo. A picture given another format's extension is converted.

use super::meta::{Meta, Stamp};
use crate::resize::magick::{label, PICTURES};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Which part of a name changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Part {
    #[default]
    Name,
    Ext,
    Both,
}

/// The letters of the new part: as is, abc, ABC, Abc def, Abc Def.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Letters {
    #[default]
    AsIs,
    Lower,
    Upper,
    Sentence,
    Words,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub search: String,
    pub replace: String,
    /// Use patterns (regular expressions)
    pub regex: bool,
    /// Match all occurrences (off: the first)
    pub all: bool,
    pub case: bool,
    /// Number the files: ${...} in Replace with
    pub number: bool,
    pub part: Part,
    pub letters: Letters,
    pub files: bool,
    pub folders: bool,
    /// the files in the selected folders too
    pub subfolders: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            search: String::new(),
            replace: String::new(),
            regex: false,
            all: false,
            case: false,
            number: true,
            part: Part::Name,
            letters: Letters::AsIs,
            files: true,
            folders: true,
            subfolders: false,
        }
    }
}

/// One file or folder in the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    pub is_dir: bool,
    /// 0 for what was selected, 1 for what's in a selected folder...
    pub depth: usize,
    pub checked: bool,
}

/// One row of the preview.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Row {
    /// where it is in the item list
    pub item: usize,
    pub old: String,
    pub new: String,
    /// the new name differs and the box is ticked
    pub renamed: bool,
    /// the search (or new letters) changes it, ticked or not (the Renamed tab)
    pub hit: bool,
    pub problem: Option<String>,
    /// what changed, in `new` (bytes): from the first match to the end of the last
    pub mid: (usize, usize),
    /// a picture made anew in the format its new extension says: (its real
    /// format, the new one), as ImageMagick names them
    pub convert: Option<(&'static str, &'static str)>,
}

impl Row {
    /// The new name in three parts, the middle one what changed (the accent).
    pub fn parts(&self) -> (String, String, String) {
        let (a, b) = self.mid;
        if !self.renamed || a > b || b > self.new.len() || !self.new.is_char_boundary(a) || !self.new.is_char_boundary(b) {
            return (self.new.clone(), String::new(), String::new());
        }
        (self.new[..a].to_string(), self.new[a..b].to_string(), self.new[b..].to_string())
    }
}

/// What the variables need from one file.
pub trait Facts {
    fn meta(&mut self, path: &Path) -> Meta;
    /// when it was made: created, else last changed
    fn made(&mut self, path: &Path) -> Option<Stamp>;
    fn random(&mut self, buf: &mut [u8]);
    /// the picture format the file really is (its first bytes), None for anything else
    fn picture(&mut self, path: &Path) -> Option<&'static str>;
    /// ImageMagick is installed (it makes the pictures in a new format)
    fn imagemagick(&mut self) -> bool;
}

/// The real files.
#[derive(Default)]
pub struct Disk {
    metas: HashMap<PathBuf, Meta>,
    pictures: HashMap<PathBuf, Option<&'static str>>,
    magick: Option<bool>,
}

impl Facts for Disk {
    fn meta(&mut self, path: &Path) -> Meta {
        self.metas.entry(path.to_path_buf()).or_insert_with(|| super::meta::read(path)).clone()
    }
    fn made(&mut self, path: &Path) -> Option<Stamp> {
        let m = std::fs::metadata(path).ok()?;
        Stamp::local(m.created().or_else(|_| m.modified()).ok()?)
    }
    fn random(&mut self, buf: &mut [u8]) {
        if getrandom::fill(buf).is_err() {
            // no random source: still different per file
            let seed = nanos();
            for (i, b) in buf.iter_mut().enumerate() {
                *b = (seed >> ((i % 16) * 8)) as u8 ^ (i as u8).wrapping_mul(97);
            }
        }
    }
    fn picture(&mut self, path: &Path) -> Option<&'static str> {
        use crate::resize::magick::{read_head, sniff};
        *self.pictures.entry(path.to_path_buf()).or_insert_with(|| read_head(path).ok().and_then(|head| sniff(&head)))
    }
    fn imagemagick(&mut self) -> bool {
        // looked for once a window (running it on each keystroke would be slow)
        *self.magick.get_or_insert_with(|| crate::resize::magick::find_tool().is_some())
    }
}

/// The search, ready: a pattern, or plain text.
enum Finder {
    Pattern(regex_lite::Regex),
    Text(String),
}

/// Why a search pattern can't be used ("" when it can).
pub fn pattern_error(opts: &Options) -> String {
    if !opts.regex || opts.search.is_empty() {
        return String::new();
    }
    match finder(opts) {
        Ok(_) => String::new(),
        Err(err) => err,
    }
}

fn finder(opts: &Options) -> Result<Finder, String> {
    if opts.regex {
        regex_lite::RegexBuilder::new(&opts.search)
            .case_insensitive(!opts.case)
            .build()
            .map(Finder::Pattern)
            .map_err(|err| err.to_string().lines().last().unwrap_or("not a pattern").trim().to_string())
    } else {
        Ok(Finder::Text(opts.search.clone()))
    }
}

/// Where the plain text is in `hay`: (start, end) in bytes, the first or all.
fn text_matches(hay: &str, needle: &str, case: bool, all: bool) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    if needle.is_empty() {
        return found;
    }
    if case {
        let mut from = 0;
        while let Some(at) = hay[from..].find(needle) {
            found.push((from + at, from + at + needle.len()));
            from += at + needle.len();
            if !all {
                break;
            }
        }
        return found;
    }
    // any language's letters: compare letter by letter, lowercased
    let lower = |s: &str| s.chars().flat_map(char::to_lowercase).collect::<String>();
    let want = lower(needle);
    let starts: Vec<usize> = hay.char_indices().map(|(i, _)| i).collect();
    let mut i = 0;
    while i < starts.len() {
        let start = starts[i];
        let mut end = None;
        let mut got = String::new();
        for (j, &s) in starts.iter().enumerate().skip(i) {
            let next = starts.get(j + 1).copied().unwrap_or(hay.len());
            got.push_str(&lower(&hay[s..next]));
            if got == want {
                end = Some((j + 1, next));
                break;
            }
            if !want.starts_with(&got) {
                break;
            }
        }
        match end {
            Some((j, at)) => {
                found.push((start, at));
                if !all {
                    break;
                }
                i = j;
            }
            None => i += 1,
        }
    }
    found
}

/// The name as (the part that changes, before it, after it).
fn split(name: &str, is_dir: bool, part: Part) -> (&str, &str, &str) {
    let dot = if is_dir { None } else { name.rfind('.').filter(|&i| i > 0) };
    match (part, dot) {
        (Part::Both, _) | (Part::Name, None) => ("", name, ""),
        (Part::Name, Some(i)) => ("", &name[..i], &name[i..]),
        (Part::Ext, Some(i)) => (&name[..=i], &name[i + 1..], ""),
        (Part::Ext, None) => (name, "", ""),
    }
}

fn letters(text: &str, how: Letters) -> String {
    match how {
        Letters::AsIs => text.to_string(),
        Letters::Lower => text.to_lowercase(),
        Letters::Upper => text.to_uppercase(),
        Letters::Sentence => {
            let lower = text.to_lowercase();
            let mut done = false;
            lower
                .chars()
                .flat_map(|c| {
                    if !done && c.is_alphabetic() {
                        done = true;
                        c.to_uppercase().collect::<Vec<_>>()
                    } else {
                        vec![c]
                    }
                })
                .collect()
        }
        Letters::Words => {
            let mut start = true;
            text.chars()
                .flat_map(|c| {
                    let out: Vec<char> = if start && c.is_alphabetic() {
                        c.to_uppercase().collect()
                    } else if c.is_alphabetic() {
                        c.to_lowercase().collect()
                    } else {
                        vec![c]
                    };
                    start = !c.is_alphanumeric() && c != '\'' && c != '\u{2019}';
                    out
                })
                .collect()
        }
    }
}

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// Replace with, the variables filled in for one file. `$` in what they give
/// is doubled for a pattern's replace (where `$1` means a group).
fn expand(template: &str, opts: &Options, path: &Path, count: u64, facts: &mut dyn Facts) -> String {
    let dollar = |s: String| if opts.regex { s.replace('$', "$$") } else { s };
    let mut out = String::new();
    let mut stamp: Option<Option<Stamp>> = None;
    let mut meta: Option<Meta> = None;
    let mut rest = template;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        // ${...}: the counter and the random ones (Number the files)
        if opts.number && tail.starts_with("${") {
            if let Some(end) = tail.find('}') {
                if let Some(value) = counter(&tail[2..end], count, facts) {
                    out.push_str(&dollar(value));
                    rest = &tail[end + 1..];
                    continue;
                }
            }
        }
        const DATE: [&str; 12] = ["$YYYY", "$YY", "$MMMM", "$MMM", "$MM", "$DDDD", "$DDD", "$DD", "$hh", "$mm", "$ss", "$fff"];
        if let Some(var) = DATE.iter().find(|v| tail.starts_with(**v)) {
            let when = *stamp.get_or_insert_with(|| facts.meta(path).taken.or_else(|| facts.made(path)));
            let value = match when {
                Some(t) => match *var {
                    "$YYYY" => format!("{:04}", t.year),
                    "$YY" => format!("{:02}", t.year.rem_euclid(100)),
                    "$MMMM" => MONTHS[(t.month as usize + 11) % 12].to_string(),
                    "$MMM" => MONTHS[(t.month as usize + 11) % 12][..3].to_string(),
                    "$MM" => format!("{:02}", t.month),
                    "$DDDD" => DAYS[t.weekday as usize % 7].to_string(),
                    "$DDD" => DAYS[t.weekday as usize % 7][..3].to_string(),
                    "$DD" => format!("{:02}", t.day),
                    "$hh" => format!("{:02}", t.hour),
                    "$mm" => format!("{:02}", t.minute),
                    "$ss" => format!("{:02}", t.second),
                    _ => format!("{:03}", t.millis),
                },
                None => String::new(),
            };
            out.push_str(&dollar(value));
            rest = &tail[var.len()..];
            continue;
        }
        let photo = ["$CAMERA_MODEL", "$WIDTH", "$HEIGHT"].into_iter().find(|v| tail.starts_with(*v));
        if let Some(var) = photo {
            let m = meta.get_or_insert_with(|| facts.meta(path));
            let value = match var {
                "$CAMERA_MODEL" => m.camera.clone().unwrap_or_default(),
                "$WIDTH" => m.size.map(|s| s.0.to_string()).unwrap_or_default(),
                _ => m.size.map(|s| s.1.to_string()).unwrap_or_default(),
            };
            out.push_str(&dollar(value));
            rest = &tail[var.len()..];
            continue;
        }
        // anything else ($1, $$) is left for the replace
        out.push('$');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

/// "start=10,increment=5,padding=3" (the counter), "rstringalnum=8",
/// "rstringdigit=4", "rstringalpha=6", "ruuidv4". None: not one of them.
fn counter(inside: &str, count: u64, facts: &mut dyn Facts) -> Option<String> {
    let inside = inside.trim();
    if inside == "ruuidv4" {
        let mut b = [0u8; 16];
        facts.random(&mut b);
        b[6] = (b[6] & 0x0F) | 0x40;
        b[8] = (b[8] & 0x3F) | 0x80;
        let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
        return Some(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]));
    }
    for (name, set) in [
        ("rstringalnum", "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"),
        ("rstringalpha", "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"),
        ("rstringdigit", "0123456789"),
    ] {
        if let Some(n) = inside.strip_prefix(name).and_then(|r| r.trim().strip_prefix('=')) {
            let n: usize = n.trim().parse().ok().filter(|n| (1..=255).contains(n))?;
            let mut b = vec![0u8; n];
            facts.random(&mut b);
            let set = set.as_bytes();
            return Some(b.iter().map(|x| set[*x as usize % set.len()] as char).collect());
        }
    }
    let (mut start, mut step, mut pad) = (1i64, 1i64, 0usize);
    for setting in inside.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (key, value) = setting.split_once('=')?;
        let value = value.trim();
        match key.trim() {
            "start" => start = value.parse().ok()?,
            "increment" => step = value.parse().ok()?,
            "padding" => pad = value.parse::<usize>().ok().filter(|p| *p <= 20)?,
            _ => return None,
        }
    }
    let n = start.saturating_add(step.saturating_mul(count as i64));
    let digits = format!("{:0pad$}", n.unsigned_abs());
    Some(if n < 0 { format!("-{digits}") } else { digits })
}

/// The items to show: what was selected, and with Subfolders what's in the
/// selected folders (at most `limit` in all, so a huge folder can't freeze it).
pub fn list(selected: &[PathBuf], opts: &Options, limit: usize) -> Vec<Item> {
    let mut out = Vec::new();
    let mut walk = Vec::new();
    for path in selected {
        let is_dir = std::fs::symlink_metadata(path).map(|m| m.is_dir()).unwrap_or(false);
        out.push(Item { path: path.clone(), is_dir, depth: 0, checked: true });
        if is_dir && opts.subfolders {
            walk.push((path.clone(), 1));
        }
    }
    while let Some((dir, depth)) = walk.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        let mut inside: Vec<(PathBuf, bool)> =
            read.flatten().map(|e| (e.path(), e.file_type().map(|t| t.is_dir()).unwrap_or(false))).collect();
        inside.sort();
        for (path, is_dir) in inside {
            if out.len() >= limit {
                return out;
            }
            if is_own_temp(&path) {
                continue;
            }
            if is_dir {
                walk.push((path.clone(), depth + 1));
            }
            out.push(Item { path, is_dir, depth, checked: true });
        }
    }
    out
}

/// Archtoys' own hidden working files (an original kept for Undo, a picture
/// being written): renaming one would lose it.
fn is_own_temp(path: &Path) -> bool {
    path.file_name().is_some_and(|n| {
        let n = n.as_encoded_bytes();
        n.starts_with(b".archtoys-original-") || n.starts_with(b".archtoys-part-")
    })
}

/// The preview: one row per item (the All tab lists everything selected).
/// Files and Folders only say what can change.
pub fn preview(items: &[Item], opts: &Options, facts: &mut dyn Facts) -> Vec<Row> {
    let find = finder(opts).ok();
    let mut rows = Vec::new();
    let mut count = 0u64;
    for (i, item) in items.iter().enumerate() {
        let left_out = (item.is_dir && !opts.folders) || (!item.is_dir && !opts.files);
        let old = item.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let (before, target, after) = split(&old, item.is_dir, opts.part);
        let mut changed_part = None;
        let mut hit = false;
        // the part's unchanged start and end (bytes), around the matches
        let (mut head, mut tail) = (0, 0);
        if !left_out && !opts.search.is_empty() {
            let matched = match &find {
                Some(Finder::Pattern(re)) => re.is_match(target),
                Some(Finder::Text(t)) => !text_matches(target, t, opts.case, false).is_empty(),
                None => false,
            };
            hit = matched;
            if matched && item.checked {
                let with = expand(&opts.replace, opts, &item.path, count, facts);
                count += 1;
                let spans: Vec<(usize, usize)> = match &find {
                    Some(Finder::Pattern(re)) if opts.all => re.find_iter(target).map(|m| (m.start(), m.end())).collect(),
                    Some(Finder::Pattern(re)) => re.find(target).map(|m| (m.start(), m.end())).into_iter().collect(),
                    Some(Finder::Text(t)) => text_matches(target, t, opts.case, opts.all),
                    None => Vec::new(),
                };
                if let (Some(first), Some(last)) = (spans.first(), spans.last()) {
                    head = first.0;
                    tail = target.len() - last.1;
                }
                changed_part = Some(match &find {
                    Some(Finder::Pattern(re)) if opts.all => re.replace_all(target, with.as_str()).into_owned(),
                    Some(Finder::Pattern(re)) => re.replace(target, with.as_str()).into_owned(),
                    Some(Finder::Text(t)) => {
                        let mut s = String::new();
                        let mut last = 0;
                        for (a, b) in text_matches(target, t, opts.case, opts.all) {
                            s.push_str(&target[last..a]);
                            s.push_str(&with);
                            last = b;
                        }
                        s.push_str(&target[last..]);
                        s
                    }
                    None => target.to_string(),
                });
            }
        } else if !left_out && opts.letters != Letters::AsIs {
            hit = letters(target, opts.letters) != target;
            if item.checked {
                changed_part = Some(target.to_string());
            }
        }
        let mut mid = (0, 0);
        let new = match changed_part {
            Some(part) => {
                let shaped = letters(&part, opts.letters);
                // new letters change the whole part
                if opts.letters != Letters::AsIs || shaped.len() < head + tail {
                    (head, tail) = (0, 0);
                }
                mid = (before.len() + head, before.len() + shaped.len() - tail);
                format!("{before}{shaped}{after}")
            }
            None => old.clone(),
        };
        let renamed = item.checked && new != old;
        let convert = if renamed && !item.is_dir { conversion(&old, &new, &item.path, facts) } else { None };
        rows.push(Row { item: i, old, new, renamed, hit: hit && (renamed || !item.checked), problem: None, mid, convert });
    }
    find_problems(items, &mut rows);
    for r in rows.iter_mut().filter(|r| r.problem.is_none()) {
        if let Some((_, to)) = r.convert.filter(|_| !facts.imagemagick()) {
            let why = format!("Making it a {} picture needs ImageMagick. Turn Image Resizer on in Archtoys to install it", label(to));
            r.problem = Some(why);
        }
    }
    rows
}

/// A picture whose new name ends in another picture format's extension: (its real format,
/// the new one). Not for a respelling (jpeg to jpg) or a file that isn't really a picture.
fn conversion(old: &str, new: &str, path: &Path, facts: &mut dyn Facts) -> Option<(&'static str, &'static str)> {
    let ext = |name: &str| name.rfind('.').filter(|&i| i > 0).map(|i| name[i + 1..].to_ascii_lowercase());
    let to = ext(new)?;
    if ext(old).as_deref() == Some(to.as_str()) {
        return None;
    }
    let (target, _) = PICTURES.iter().find(|(_, exts)| exts.contains(&to.as_str()))?;
    let real = facts.picture(path)?;
    (real != *target).then_some((real, *target))
}

/// What converting the pictures means, under the preview ("" when none is):
/// "2 pictures will be converted to JPG. See-through parts turn white."
pub fn convert_note(rows: &[Row]) -> String {
    let pairs: Vec<(&str, &str)> = rows.iter().filter(|r| r.renamed && r.problem.is_none()).filter_map(|r| r.convert).collect();
    if pairs.is_empty() {
        return String::new();
    }
    let mut into: Vec<&str> = pairs.iter().map(|p| label(p.1)).collect();
    into.sort_unstable();
    into.dedup();
    let n = pairs.len();
    let what = if n == 1 { "1 picture will be".to_string() } else { format!("{n} pictures will be") };
    let mut note = format!("{what} converted to {}.", into.join(" and "));
    if pairs.iter().any(|(from, to)| *to == "JPEG" && !matches!(*from, "JPEG" | "BMP")) {
        note.push_str(" See-through parts turn white.");
    }
    if pairs.iter().any(|(from, _)| matches!(*from, "GIF" | "WEBP")) {
        note.push_str(" An animated one keeps only its first frame.");
    }
    let lossy: Vec<&str> = into.iter().copied().filter(|f| matches!(*f, "JPG" | "WebP" | "HEIC" | "AVIF")).collect();
    if !lossy.is_empty() {
        note.push_str(&format!(" {} loses a little quality.", lossy.join(" and ")));
    }
    note
}

fn folder_name(dir: &Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| dir.display().to_string())
}

/// "Same new name as a.jpg and b.jpg", "A file with this name is already in Pictures"...
fn find_problems(items: &[Item], rows: &mut [Row]) {
    let parent = |r: &Row| items[r.item].path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut targets: HashMap<PathBuf, Vec<usize>> = HashMap::new();
    let leaving: HashSet<PathBuf> = rows.iter().filter(|r| r.renamed).map(|r| items[r.item].path.clone()).collect();
    for (i, r) in rows.iter_mut().enumerate() {
        if !r.renamed {
            continue;
        }
        let new = &r.new;
        r.problem = if items[r.item].path.file_name().and_then(|n| n.to_str()).is_none() {
            // its letters were shown as stand-ins: renaming would write those in
            Some("This name has letters Archtoys can't read. Rename it in your file manager".into())
        } else if new.is_empty() || new.chars().all(|c| c == ' ') {
            Some("The new name is empty".into())
        } else if new.contains('/') {
            Some("A name can't have a / in it".into())
        } else if new.contains('\0') {
            Some("A name can't have a NUL character in it".into())
        } else if new == "." || new == ".." {
            Some(format!("{new} can't be a name"))
        } else if new.len() > 255 {
            Some(format!("The new name is too long ({} bytes, 255 at most)", new.len()))
        } else {
            None
        };
        if r.problem.is_none() {
            targets.entry(parent(r).join(new)).or_default().push(i);
        }
    }
    // unchanged items keep their place: another's new name can't take it
    let staying: HashSet<PathBuf> = rows.iter().filter(|r| !r.renamed).map(|r| items[r.item].path.clone()).collect();
    for (target, who) in &targets {
        if who.len() > 1 {
            for &i in who {
                let others: Vec<String> = who.iter().filter(|&&j| j != i).map(|&j| rows[j].old.clone()).collect();
                let names = match others.as_slice() {
                    [a] => a.clone(),
                    [a, b] => format!("{a} and {b}"),
                    [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
                    [] => String::new(),
                };
                rows[i].problem = Some(format!("Same new name as {names}. Add a counter to tell them apart"));
            }
            continue;
        }
        let i = who[0];
        let source = &items[rows[i].item].path;
        let taken = staying.contains(target)
            || (!leaving.contains(target) && std::fs::symlink_metadata(target).is_ok_and(|m| !same_file(&m, source)));
        if taken {
            rows[i].problem = Some(format!(
                "A {} with this name is already in {}",
                if items[rows[i].item].is_dir { "folder" } else { "file" },
                folder_name(target.parent().unwrap_or(target))
            ));
        }
    }
}

/// A different spelling of the same file (a case-insensitive drive).
fn same_file(m: &std::fs::Metadata, other: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(other).is_ok_and(|o| o.ino() == m.ino() && o.dev() == m.dev())
}

/// What a rename did.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Done {
    /// (before, after, depth), in the order they were renamed
    pub renamed: Vec<(PathBuf, PathBuf, usize)>,
    /// (name, why)
    pub failed: Vec<(String, String)>,
    /// a picture made in a new format: (the new picture, where its original
    /// is kept hidden, for Undo, until the Done window closes)
    pub kept: Vec<(PathBuf, PathBuf)>,
}

/// What one job does.
#[derive(Debug, Clone, PartialEq)]
enum How {
    Rename,
    /// makes the picture in the new format (real format, new format)
    Convert(&'static str, &'static str),
    /// Undo of that: the kept original back, the new picture gone
    Restore(PathBuf),
}

/// Makes a picture in another format with ImageMagick, as Image Resizer does:
/// only its first frame, turned upright, its metadata kept, never over a file.
fn convert_picture(src: &Path, to: &Path, from: &str, into: &str) -> std::io::Result<()> {
    use crate::resize::magick::{find_tool, make_hidden, ON_WHITE};
    let fail = |why: String| std::io::Error::other(why);
    let tool = find_tool().ok_or_else(|| fail("ImageMagick isn't installed. Turn Image Resizer on in Archtoys to install it".into()))?;
    let mut args: Vec<String> = ["-delete", "1--1", "-auto-orient"].map(String::from).into();
    if into == "JPEG" {
        args.extend(ON_WHITE.map(String::from));
    }
    let part = make_hidden(tool, src, from, &args, to, into, "ImageMagick couldn't make the new picture").map_err(fail)?;
    rename_new(&part, to).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

fn nanos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}

/// Renames without ever replacing a file (renameat2 NOREPLACE, or a check just before on a
/// filesystem without it).
pub(crate) fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let a = CString::new(from.as_os_str().as_bytes()).map_err(|_| std::io::ErrorKind::InvalidInput)?;
    let b = CString::new(to.as_os_str().as_bytes()).map_err(|_| std::io::ErrorKind::InvalidInput)?;
    // SAFETY: two valid C strings, read only during the call
    let r = unsafe { libc::renameat2(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_NOREPLACE) };
    if r == 0 {
        return Ok(());
    }
    let err = std::io::Error::last_os_error();
    if matches!(err.raw_os_error(), Some(libc::EINVAL) | Some(libc::ENOSYS)) {
        if std::fs::symlink_metadata(to).is_ok() {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        return std::fs::rename(from, to);
    }
    Err(err)
}

/// Why a rename didn't work, for the Done window.
fn why(err: &std::io::Error, dir: &Path) -> String {
    use std::os::unix::fs::MetadataExt;
    let folder = folder_name(dir);
    match err.kind() {
        std::io::ErrorKind::NotFound => "It was moved or deleted after the list was made".into(),
        std::io::ErrorKind::AlreadyExists => format!("A file with this name is already in {folder}"),
        std::io::ErrorKind::PermissionDenied => {
            // SAFETY: getuid can't fail
            let me = unsafe { libc::getuid() };
            if std::fs::metadata(dir).is_ok_and(|m| m.uid() != me) {
                format!("You can't change files in {folder} (it belongs to another user)")
            } else {
                format!("You aren't allowed to change files in {folder}")
            }
        }
        _ if err.raw_os_error() == Some(libc::EROFS) => format!("{folder} is read-only"),
        _ => err.to_string(),
    }
}

/// Renames the ticked rows without a problem. The deepest first (so a
/// folder's files are done before the folder).
pub fn apply(items: &[Item], rows: &[Row]) -> Done {
    let jobs = rows
        .iter()
        .filter(|r| r.renamed && r.problem.is_none())
        .map(|r| {
            let from = items[r.item].path.clone();
            let to = from.with_file_name(&r.new);
            let how = r.convert.map_or(How::Rename, |(real, into)| How::Convert(real, into));
            (items[r.item].depth, from, to, how)
        })
        .collect();
    run(jobs, true)
}

/// Undo: every name back, folders first (their files' paths are under the old name), and each
/// converted picture back to its original. One that can't go back stays kept, `forget` won't delete it.
pub fn undo(done: &mut Done) -> Done {
    let jobs = done.renamed.iter().map(|(before, after, depth)| {
        let how = done.kept.iter().find(|(made, _)| made == after).map_or(How::Rename, |(_, kept)| How::Restore(kept.clone()));
        (*depth, after.clone(), before.clone(), how)
    });
    let back = run(jobs.collect(), false);
    done.kept.clear();
    back
}

/// The Done window closed: the originals kept for Undo go. Each is where
/// it was put, or in the folder a rename around it moved it to.
pub fn forget(done: &Done) {
    for (_, kept) in &done.kept {
        let mut now = kept.clone();
        // done.renamed is deepest first: a folder's own rename comes after its files'
        for (before, after, _) in &done.renamed {
            if let Some(rest) = now.strip_prefix(before).ok().filter(|r| !r.as_os_str().is_empty()) {
                now = after.join(rest);
            }
        }
        let _ = std::fs::remove_file(now);
    }
}

/// One depth at a time. A name another file is still leaving goes through a temporary name first,
/// so swaps and chains work. A converted picture always does: its original stays there for Undo.
fn run(mut jobs: Vec<(usize, PathBuf, PathBuf, How)>, deepest_first: bool) -> Done {
    let mut done = Done::default();
    jobs.sort_by(|a, b| if deepest_first { b.0.cmp(&a.0) } else { a.0.cmp(&b.0) });
    let mut at = 0;
    while at < jobs.len() {
        let depth = jobs[at].0;
        let level: Vec<(PathBuf, PathBuf, How)> =
            jobs[at..].iter().take_while(|j| j.0 == depth).map(|j| (j.1.clone(), j.2.clone(), j.3.clone())).collect();
        at += level.len();
        let sources: HashSet<PathBuf> = level.iter().map(|(f, _, _)| f.clone()).collect();
        let mut moves = Vec::new();
        for (n, (from, to, how)) in level.into_iter().enumerate() {
            let aside = matches!(how, How::Convert(..));
            if aside || sources.contains(&to) {
                let tmp = if aside {
                    from.with_file_name(format!(".archtoys-original-{}-{}-{n}", std::process::id(), nanos()))
                } else {
                    from.with_file_name(format!(".archtoys-rename-{}-{n}", std::process::id()))
                };
                match rename_new(&from, &tmp) {
                    Ok(()) => moves.push((from, tmp, to, how)),
                    Err(err) => done.failed.push((name_of(&from), why(&err, from.parent().unwrap_or(&from)))),
                }
            } else {
                moves.push((from.clone(), from, to, how));
            }
        }
        for (original, now, to, how) in moves {
            let result = match &how {
                How::Rename => rename_new(&now, &to),
                How::Convert(real, into) => convert_picture(&now, &to, real, into),
                // the original back first: the new picture goes only once it's there
                How::Restore(kept) => rename_new(kept, &to).map(|()| {
                    let _ = std::fs::remove_file(&now);
                }),
            };
            match result {
                Ok(()) => {
                    if matches!(how, How::Convert(..)) {
                        done.kept.push((to.clone(), now));
                    }
                    done.renamed.push((original, to, depth));
                }
                Err(err) => {
                    if now != original {
                        let _ = rename_new(&now, &original);
                    }
                    done.failed.push((name_of(&original), why(&err, original.parent().unwrap_or(&original))));
                }
            }
        }
    }
    done
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made-up facts: every file taken 2026-08-14 18:30:05 with a Pixel 9, 4000 x 3000.
    struct Fake;
    impl Facts for Fake {
        fn meta(&mut self, _: &Path) -> Meta {
            Meta { taken: Some(Stamp::new(2026, 8, 14, 18, 30, 5, 0)), camera: Some("Pixel 9".into()), size: Some((4000, 3000)) }
        }
        fn made(&mut self, _: &Path) -> Option<Stamp> {
            None
        }
        fn random(&mut self, buf: &mut [u8]) {
            buf.iter_mut().enumerate().for_each(|(i, b)| *b = i as u8);
        }
        /// what its extension says, except a "fake" one
        fn picture(&mut self, path: &Path) -> Option<&'static str> {
            let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
            let name = path.file_name()?.to_string_lossy();
            PICTURES.iter().find(|(_, exts)| exts.contains(&ext.as_str())).map(|(f, _)| *f).filter(|_| !name.starts_with("fake"))
        }
        fn imagemagick(&mut self) -> bool {
            true
        }
    }

    /// Fake, on a computer without ImageMagick.
    struct NoMagick;
    impl Facts for NoMagick {
        fn meta(&mut self, path: &Path) -> Meta {
            Fake.meta(path)
        }
        fn made(&mut self, path: &Path) -> Option<Stamp> {
            Fake.made(path)
        }
        fn random(&mut self, buf: &mut [u8]) {
            Fake.random(buf)
        }
        fn picture(&mut self, path: &Path) -> Option<&'static str> {
            Fake.picture(path)
        }
        fn imagemagick(&mut self) -> bool {
            false
        }
    }

    fn items(names: &[&str]) -> Vec<Item> {
        names.iter().map(|n| Item { path: PathBuf::from("/nowhere/Pictures").join(n), is_dir: false, depth: 0, checked: true }).collect()
    }

    fn news(rows: &[Row]) -> Vec<String> {
        rows.iter().map(|r| r.new.clone()).collect()
    }

    #[test]
    fn the_mockups_rename_with_a_pattern_a_date_and_a_counter() {
        let opts = Options {
            search: r"IMG_(\d+)".into(),
            replace: "Lisbon $YYYY-$MM-$DD ${start=1,padding=3}".into(),
            regex: true,
            ..Default::default()
        };
        let mut list = items(&["IMG_2041.jpg", "IMG_2042.jpg", "IMG_2043.jpg", "notes.txt"]);
        list[1].checked = false;
        let rows = preview(&list, &opts, &mut Fake);
        assert_eq!(news(&rows), ["Lisbon 2026-08-14 001.jpg", "IMG_2042.jpg", "Lisbon 2026-08-14 002.jpg", "notes.txt"]);
        assert_eq!(rows.iter().map(|r| r.renamed).collect::<Vec<_>>(), [true, false, true, false]);
        assert_eq!(rows[0].parts(), (String::new(), "Lisbon 2026-08-14 001".into(), ".jpg".into()));
        assert_eq!(rows[1].parts(), ("IMG_2042.jpg".into(), String::new(), String::new()));
        // only what was found is lit: "beach day 7" with "day" -> "night"
        let opts = Options { search: "day".into(), replace: "night".into(), ..Default::default() };
        let rows = preview(&items(&["beach day 7.png"]), &opts, &mut Fake);
        assert_eq!(rows[0].parts(), ("beach ".into(), "night".into(), " 7.png".into()));
    }

    #[test]
    fn groups_variables_and_dollars_work_together() {
        let opts = Options {
            search: r"(\w+)-(\d+)".into(),
            replace: "$2 $1 $DDDD $$ $CAMERA_MODEL".into(),
            regex: true,
            number: false,
            ..Default::default()
        };
        let rows = preview(&items(&["beach-7.jpg"]), &opts, &mut Fake);
        assert_eq!(rows[0].new, "7 beach Friday $ Pixel 9.jpg");
        // a variable's value with a $ stays a $ (not a group)
        let mut opts = Options { search: "x".into(), replace: "${rstringdigit=3}$WIDTH x $HEIGHT".into(), ..Default::default() };
        assert_eq!(preview(&items(&["x.png"]), &opts, &mut Fake)[0].new, "0124000 x 3000.png");
        opts.number = false;
        assert_eq!(preview(&items(&["x.png"]), &opts, &mut Fake)[0].new, "${rstringdigit=3}4000 x 3000.png");
    }

    #[test]
    fn plain_text_ignores_case_in_any_language_and_matches_once_or_all() {
        let mut opts = Options { search: "straße".into(), replace: "Weg".into(), ..Default::default() };
        let rows = preview(&items(&["STRASSE Straße straße.txt"]), &opts, &mut Fake);
        assert_eq!(rows[0].new, "STRASSE Weg straße.txt");
        opts.all = true;
        assert_eq!(preview(&items(&["STRASSE Straße straße.txt"]), &opts, &mut Fake)[0].new, "STRASSE Weg Weg.txt");
        opts.case = true;
        assert_eq!(preview(&items(&["Straße straße.txt"]), &opts, &mut Fake)[0].new, "Straße Weg.txt");
        let opts = Options { search: "ÉTÉ".into(), replace: "summer".into(), ..Default::default() };
        assert_eq!(preview(&items(&["photo été.jpg"]), &opts, &mut Fake)[0].new, "photo summer.jpg");
    }

    #[test]
    fn the_part_and_the_letters() {
        let mut opts = Options { search: "jpeg".into(), replace: "jpg".into(), part: Part::Ext, ..Default::default() };
        assert_eq!(news(&preview(&items(&["jpeg photo.JPEG"]), &opts, &mut Fake)), ["jpeg photo.jpg"]);
        opts.part = Part::Name;
        assert_eq!(news(&preview(&items(&["jpeg photo.JPEG"]), &opts, &mut Fake)), ["jpg photo.JPEG"]);
        opts.part = Part::Both;
        opts.all = true;
        assert_eq!(news(&preview(&items(&["jpeg photo.JPEG"]), &opts, &mut Fake)), ["jpg photo.jpg"]);
        // no search: only the letters change, the extension stays
        let mut opts = Options { letters: Letters::Words, ..Default::default() };
        assert_eq!(news(&preview(&items(&["my HOLIDAY photo's-best.JPG"]), &opts, &mut Fake)), ["My Holiday Photo's-Best.JPG"]);
        opts.letters = Letters::Sentence;
        assert_eq!(news(&preview(&items(&["2026 MY trip.jpg"]), &opts, &mut Fake)), ["2026 My trip.jpg"]);
        opts.letters = Letters::Upper;
        assert_eq!(news(&preview(&items(&[".bashrc", "notes"]), &opts, &mut Fake)), [".BASHRC", "NOTES"]);
    }

    #[test]
    fn counters_count_the_renamed_ones_in_order() {
        let opts = Options { search: "a".into(), replace: "${start=10,increment=5,padding=3}".into(), ..Default::default() };
        let rows = preview(&items(&["a1", "b2", "a3"]), &opts, &mut Fake);
        assert_eq!(news(&rows), ["0101", "b2", "0153"]);
        assert_eq!(counter("padding=2", 0, &mut Fake).as_deref(), Some("01"));
        assert_eq!(counter("start=-1,increment=1", 0, &mut Fake).as_deref(), Some("-1"));
        assert_eq!(counter("ruuidv4", 0, &mut Fake).as_deref(), Some("00010203-0405-4607-8809-0a0b0c0d0e0f"));
        assert_eq!(counter("rstringalnum=4", 0, &mut Fake).as_deref(), Some("abcd"));
        assert_eq!(counter("color=red", 0, &mut Fake), None);
        assert_eq!(counter("padding=999", 0, &mut Fake), None);
    }

    #[test]
    fn problems_are_found_before_anything_changes() {
        let dir = std::env::temp_dir().join(format!("archtoys-rename-problems-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["IMG_1.jpg", "IMG_2.jpg", "IMG_3.jpg", "taken.jpg", "keep.jpg", "b.jpg", "c.jpg"] {
            std::fs::write(dir.join(f), f).unwrap();
        }
        let item = |n: &str| Item { path: dir.join(n), is_dir: false, depth: 0, checked: true };
        let list = vec![item("IMG_1.jpg"), item("IMG_2.jpg"), item("IMG_3.jpg"), item("keep.jpg")];
        // all three become "trip.jpg"
        let opts = Options { search: r"IMG_\d".into(), replace: "trip".into(), regex: true, ..Default::default() };
        let rows = preview(&list, &opts, &mut Fake);
        assert_eq!(rows[0].problem.as_deref(), Some("Same new name as IMG_2.jpg and IMG_3.jpg. Add a counter to tell them apart"));
        assert!(rows[2].problem.is_some() && rows[3].problem.is_none());
        // a name that's taken on disk, a / and an empty name
        let opts = Options { search: "IMG_1".into(), replace: "taken".into(), ..Default::default() };
        let rows = preview(&list, &opts, &mut Fake);
        assert_eq!(
            rows[0].problem.as_deref(),
            Some(&*format!("A file with this name is already in {}", dir.file_name().unwrap().to_string_lossy()))
        );
        let opts = Options { search: "IMG_2".into(), replace: "Lisbon/".into(), ..Default::default() };
        assert_eq!(preview(&list, &opts, &mut Fake)[1].problem.as_deref(), Some("A name can't have a / in it"));
        let opts = Options { search: "IMG_3.jpg".into(), part: Part::Both, ..Default::default() };
        assert_eq!(preview(&list, &opts, &mut Fake)[2].problem.as_deref(), Some("The new name is empty"));
        // a name another file in the list is leaving is free: b -> c, c -> d
        let list = vec![item("b.jpg"), item("c.jpg")];
        let mut swap = preview(&list, &Options::default(), &mut Fake);
        swap[0].new = "c.jpg".into();
        swap[1].new = "d.jpg".into();
        swap.iter_mut().for_each(|r| r.renamed = true);
        find_problems(&list, &mut swap);
        assert!(swap.iter().all(|r| r.problem.is_none()), "{swap:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renames_never_replace_a_file_and_undo_puts_every_name_back() {
        let dir = std::env::temp_dir().join(format!("archtoys-rename-apply-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Trip")).unwrap();
        for f in ["a.txt", "b.txt", "Trip/c.txt"] {
            std::fs::write(dir.join(f), f).unwrap();
        }
        let item = |n: &str, is_dir: bool, depth: usize| Item { path: dir.join(n), is_dir, depth, checked: true };
        let list = vec![item("a.txt", false, 0), item("b.txt", false, 0), item("Trip", true, 0), item("Trip/c.txt", false, 1)];
        let row = |i: usize, new: &str| Row {
            item: i,
            old: String::new(),
            new: new.into(),
            renamed: true,
            hit: true,
            problem: None,
            mid: (0, 0),
            convert: None,
        };
        // a and b swap, the folder and the file in it both change
        let rows = vec![row(0, "b.txt"), row(1, "a.txt"), row(2, "Lisbon"), row(3, "c2.txt")];
        let done = apply(&list, &rows);
        assert!(done.failed.is_empty(), "{:?}", done.failed);
        assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "a.txt");
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "b.txt");
        assert_eq!(std::fs::read_to_string(dir.join("Lisbon/c2.txt")).unwrap(), "Trip/c.txt");
        // nothing left behind
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
        // a file that appeared meanwhile is never replaced
        std::fs::write(dir.join("new.txt"), "keep me").unwrap();
        let later = vec![item("a.txt", false, 0)];
        let failed = apply(&later, &[row(0, "new.txt")]);
        assert_eq!(failed.failed.len(), 1);
        assert_eq!(std::fs::read_to_string(dir.join("new.txt")).unwrap(), "keep me");
        // and a file that's gone says so
        let gone = apply(&[item("nothere.txt", false, 0)], &[row(0, "x.txt")]);
        assert_eq!(gone.failed[0].1, "It was moved or deleted after the list was made");
        // Undo
        let back = undo(&mut done.clone());
        assert!(back.failed.is_empty(), "{:?}", back.failed);
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "a.txt");
        assert_eq!(std::fs::read_to_string(dir.join("Trip/c.txt")).unwrap(), "Trip/c.txt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn subfolders_add_what_is_inside_and_files_and_folders_filter() {
        let dir = std::env::temp_dir().join(format!("archtoys-rename-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("A/B")).unwrap();
        std::fs::write(dir.join("A/one.txt"), "").unwrap();
        std::fs::write(dir.join("A/B/two.txt"), "").unwrap();
        let mut opts = Options::default();
        assert_eq!(list(&[dir.join("A")], &opts, 100).len(), 1);
        opts.subfolders = true;
        let all = list(&[dir.join("A")], &opts, 100);
        assert_eq!(all.len(), 4);
        assert_eq!(all.iter().map(|i| i.depth).max(), Some(2));
        assert_eq!(list(&[dir.join("A")], &opts, 2).len(), 2);
        // nothing searched: All lists every item
        assert_eq!(preview(&all, &opts, &mut Fake).len(), 4);
        // Folders off: the folders stay in All, only the files change
        opts.folders = false;
        opts.search = "o".into();
        let rows = preview(&all, &opts, &mut Fake);
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|r| r.renamed != all[r.item].is_dir), "{rows:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_picture_extension_converts_a_real_picture() {
        let opts = Options { search: "png".into(), replace: "jpg".into(), part: Part::Ext, ..Default::default() };
        let rows = preview(&items(&["a.png", "b.PNG", "fake.png", "c.jpg"]), &opts, &mut Fake);
        assert_eq!(news(&rows), ["a.jpg", "b.jpg", "fake.jpg", "c.jpg"]);
        assert_eq!(rows.iter().map(|r| r.convert).collect::<Vec<_>>(), [Some(("PNG", "JPEG")), Some(("PNG", "JPEG")), None, None]);
        assert_eq!(convert_note(&rows), "2 pictures will be converted to JPG. See-through parts turn white. JPG loses a little quality.");
        // the same format spelled another way is only a new name
        let opts = Options { search: "jpeg".into(), replace: "jpg".into(), part: Part::Ext, ..Default::default() };
        assert_eq!(preview(&items(&["d.jpeg"]), &opts, &mut Fake)[0].convert, None);
        let opts = Options { search: "gif".into(), replace: "png".into(), part: Part::Both, ..Default::default() };
        let rows = preview(&items(&["moving.gif"]), &opts, &mut Fake);
        assert_eq!(convert_note(&rows), "1 picture will be converted to PNG. An animated one keeps only its first frame.");
        // without ImageMagick: a problem, so it's never just renamed
        let rows = preview(&items(&["moving.gif"]), &opts, &mut NoMagick);
        assert!(rows[0].problem.as_deref().is_some_and(|p| p.contains("needs ImageMagick")), "{rows:?}");
        assert_eq!(convert_note(&rows), "");
    }

    #[test]
    fn a_converted_picture_keeps_its_original_until_done_and_undo_brings_it_back() {
        if crate::resize::magick::find_tool().is_none() {
            eprintln!("no ImageMagick here: skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("archtoys-rename-convert-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        image::RgbaImage::new(4, 4).save(dir.join("pic.png")).unwrap();
        let list = vec![Item { path: dir.join("pic.png"), is_dir: false, depth: 0, checked: true }];
        let opts = Options { search: "png".into(), replace: "jpg".into(), part: Part::Ext, ..Default::default() };
        let rows = preview(&list, &opts, &mut Disk::default());
        assert_eq!(rows[0].convert, Some(("PNG", "JPEG")));
        let done = apply(&list, &rows);
        assert!(done.failed.is_empty(), "{:?}", done.failed);
        let jpg = std::fs::read(dir.join("pic.jpg")).unwrap();
        assert!(jpg.starts_with(&[0xFF, 0xD8, 0xFF]));
        assert!(!dir.join("pic.png").exists() && done.kept[0].1.exists());
        // Undo: the original back, the new picture gone
        let back = undo(&mut done.clone());
        assert!(back.failed.is_empty(), "{:?}", back.failed);
        assert!(dir.join("pic.png").exists() && !dir.join("pic.jpg").exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        // Done closed: the kept original goes
        let done = apply(&list, &rows);
        forget(&done);
        assert_eq!(std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect::<Vec<_>>(), ["pic.jpg"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_that_isnt_utf8_is_no_longer_mangled() {
        use std::os::unix::ffi::OsStrExt;
        let dir = std::env::temp_dir().join(format!("archtoys-rename-bytes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let odd = dir.join(std::ffi::OsStr::from_bytes(b"caf\xe9 IMG.jpg"));
        std::fs::write(&odd, "photo").unwrap();
        std::fs::write(dir.join("plain IMG.jpg"), "photo").unwrap();
        let list = list(&[odd.clone(), dir.join("plain IMG.jpg")], &Options::default(), 10);
        let opts = Options { search: "IMG".into(), replace: "Photo".into(), ..Default::default() };
        let rows = preview(&list, &opts, &mut Fake);
        assert!(rows[0].problem.as_deref().is_some_and(|p| p.contains("can't read")), "{rows:?}");
        assert_eq!(rows[1].problem, None);
        let done = apply(&list, &rows);
        assert_eq!(done.renamed.len(), 1);
        assert!(odd.exists() && dir.join("plain Photo.jpg").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_original_that_undo_couldnt_put_back_is_no_longer_deleted() {
        let dir = std::env::temp_dir().join(format!("archtoys-rename-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // pic.png was made pic.jpg, its original kept hidden, then a new pic.png came
        let kept = dir.join(".archtoys-original-1-2-0");
        std::fs::write(&kept, "the original").unwrap();
        std::fs::write(dir.join("pic.jpg"), "the new picture").unwrap();
        std::fs::write(dir.join("pic.png"), "someone else's").unwrap();
        let mut done = Done {
            renamed: vec![(dir.join("pic.png"), dir.join("pic.jpg"), 0)],
            kept: vec![(dir.join("pic.jpg"), kept.clone())],
            ..Default::default()
        };
        let back = undo(&mut done);
        assert_eq!(back.failed.len(), 1);
        // the Done window closes
        forget(&done);
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "the original");
        assert_eq!(std::fs::read_to_string(dir.join("pic.png")).unwrap(), "someone else's");
        assert_eq!(std::fs::read_to_string(dir.join("pic.jpg")).unwrap(), "the new picture");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_pattern_says_why_and_renames_nothing() {
        let opts = Options { search: "IMG_(".into(), regex: true, replace: "x".into(), ..Default::default() };
        assert!(!pattern_error(&opts).is_empty());
        assert!(preview(&items(&["IMG_(1).jpg"]), &opts, &mut Fake).iter().all(|r| !r.renamed));
        assert_eq!(pattern_error(&Options { search: "IMG_(".into(), ..Default::default() }), "");
    }
}

#[cfg(test)]
mod hunt_tests {
    use super::*;
    use crate::hunt;

    /// Facts at every edge: a date that can't be, the widest random bytes, any picture.
    struct Odd;
    impl Facts for Odd {
        fn meta(&mut self, _: &Path) -> Meta {
            Meta { taken: Some(Stamp::new(-5, 0, 0, 99, 99, 99, 9999)), camera: Some("$1 ${x} /\n".into()), size: Some((0, u32::MAX)) }
        }
        fn made(&mut self, _: &Path) -> Option<Stamp> {
            None
        }
        fn random(&mut self, buf: &mut [u8]) {
            buf.fill(0xff);
        }
        fn picture(&mut self, _: &Path) -> Option<&'static str> {
            Some("PNG")
        }
        fn imagemagick(&mut self) -> bool {
            false
        }
    }

    const TEMPLATES: [&str; 6] = [
        "${start=-9223372036854775808,increment=9223372036854775807,padding=20}",
        "${rstringalnum=255}${rstringdigit=0}${rstringalpha=256}${ruuidv4}",
        "$YYYY$YY$MMMM$MMM$MM$DDDD$DDD$DD$hh$mm$ss$fff$CAMERA_MODEL$WIDTH$HEIGHT",
        "$1$$$0${",
        "${padding=99999999999999999999}${start=}${=}${,,,}",
        "a/b\0c",
    ];

    /// What a renamed row without a problem would be called: a real name.
    fn sane(r: &Row) {
        if r.renamed && r.problem.is_none() {
            assert!(!r.new.is_empty() && r.new.len() <= 255 && !r.new.contains(['/', '\0']) && r.new != "." && r.new != "..", "{r:?}");
        }
    }

    #[test]
    fn the_preview_survives_hostile_names_patterns_and_variables() {
        let items: Vec<Item> = hunt::names()
            .into_iter()
            .enumerate()
            .map(|(i, n)| Item { path: Path::new("/nowhere").join(n), is_dir: i % 5 == 0, depth: i % 3, checked: i % 7 != 0 })
            .collect();
        let parts = [Part::Name, Part::Ext, Part::Both];
        let letters = [Letters::AsIs, Letters::Lower, Letters::Upper, Letters::Sentence, Letters::Words];
        let texts = hunt::texts();
        for (i, text) in texts.iter().enumerate() {
            let replace = if i % 3 == 0 { TEMPLATES[i % TEMPLATES.len()].to_string() } else { texts[(i * 7) % texts.len()].clone() };
            // a long text searched in every name is slow: the first names are enough for it
            let some = if text.len() > 1000 { &items[..4] } else { &items[..] };
            let opts = Options {
                search: if i % 17 == 0 { String::new() } else { text.clone() },
                replace,
                regex: i % 2 == 0,
                all: i % 3 == 0,
                case: i % 4 == 0,
                number: i % 5 != 0,
                part: parts[i % 3],
                letters: letters[i % 5],
                files: i % 11 != 0,
                folders: i % 13 != 0,
                subfolders: false,
            };
            let _ = pattern_error(&opts);
            let rows = preview(some, &opts, &mut Odd);
            rows.iter().for_each(sane);
            rows.iter().for_each(|r| drop(r.parts()));
            let _ = convert_note(&rows);
        }
    }

    #[test]
    fn counters_and_variables_survive_any_text() {
        let path = Path::new("/nowhere/a.jpg");
        for text in hunt::texts().iter().chain(TEMPLATES.iter().map(|t| t.to_string()).collect::<Vec<_>>().iter()) {
            for count in [0, 1, u64::MAX] {
                let _ = counter(text, count, &mut Odd);
                let opts = Options { regex: count == 1, ..Default::default() };
                let _ = expand(text, &opts, path, count, &mut Odd);
            }
        }
    }

    /// Every regular file under `root` (links not followed): its bytes, sorted.
    fn contents(root: &Path) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let mut walk = vec![root.to_path_buf()];
        while let Some(dir) = walk.pop() {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                match e.file_type() {
                    Ok(t) if t.is_dir() => walk.push(e.path()),
                    Ok(t) if t.is_file() => out.push(std::fs::read(e.path()).unwrap_or_default()),
                    _ => {}
                }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn renames_on_a_hostile_tree_never_lose_or_overwrite_a_file() {
        let root = std::env::temp_dir().join(format!("archtoys-hunt-rename-{}", std::process::id()));
        hunt::tree(&root, 3000);
        let mut before = contents(&root);
        let opts = Options { letters: Letters::Upper, part: Part::Both, subfolders: true, ..Default::default() };
        let started = std::time::Instant::now();
        let items = list(std::slice::from_ref(&root), &opts, 5000);
        assert!(items.len() <= 5000 && items.len() > 3000, "{}", items.len());
        // the folder itself stays as it is: only what's in it
        let items: Vec<Item> = items.into_iter().map(|i| Item { checked: i.depth > 0, ..i }).collect();
        let rows = preview(&items, &opts, &mut Disk::default());
        rows.iter().for_each(sane);
        // meanwhile: one file is renamed by someone else, another's new name is taken
        let moved = rows.iter().find(|r| r.renamed && r.problem.is_none() && !items[r.item].is_dir).unwrap();
        std::fs::rename(&items[moved.item].path, root.join("moved away")).unwrap();
        let taken = rows.iter().rev().find(|r| r.renamed && r.problem.is_none() && !items[r.item].is_dir).unwrap();
        std::io::Write::write_all(&mut std::fs::File::create_new(items[taken.item].path.with_file_name(&taken.new)).unwrap(), b"intruder")
            .unwrap();
        before.push(b"intruder".to_vec());
        before.sort();
        let mut done = apply(&items, &rows);
        assert!(done.failed.len() >= 2, "{:?}", done.failed);
        assert_eq!(contents(&root), before, "a file was lost or written over");
        let back = undo(&mut done);
        assert!(back.failed.is_empty(), "{:?}", back.failed);
        assert_eq!(contents(&root), before);
        assert!(root.join("deep/d0/d1").is_dir() && root.join("wide/IMG_00042.jpg").exists());
        assert!(started.elapsed() < std::time::Duration::from_secs(20), "{:?}", started.elapsed());
        hunt::untree(&root);
    }

    #[test]
    fn a_broken_picture_given_another_extension_keeps_its_name_and_bytes() {
        if crate::resize::magick::find_tool().is_none() {
            return eprintln!("no ImageMagick here: skipped");
        }
        let dir = std::env::temp_dir().join(format!("archtoys-hunt-convert-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pictures = hunt::pictures();
        let items: Vec<Item> = pictures
            .iter()
            .map(|(name, bytes)| {
                std::fs::write(dir.join(name), bytes).unwrap();
                Item { path: dir.join(name), is_dir: false, depth: 0, checked: true }
            })
            .collect();
        // every extension made .webp (.png for a WebP one): each real picture start is converted
        let opts = Options {
            search: r"^(png|jpg|gif|bmp|tif|heic)$".into(),
            regex: true,
            replace: "webp".into(),
            part: Part::Ext,
            ..Default::default()
        };
        let mut rows = preview(&items, &opts, &mut Disk::default());
        let webp = Options { search: "webp".into(), replace: "png".into(), part: Part::Ext, ..Default::default() };
        let more = preview(&items, &webp, &mut Disk::default());
        for (r, m) in rows.iter_mut().zip(more) {
            if m.renamed {
                *r = m;
            }
        }
        assert!(rows.iter().filter(|r| r.convert.is_some()).count() > 10);
        let mut done = apply(&items, &rows);
        for (name, bytes) in &pictures {
            let still = std::fs::read(dir.join(name));
            let converted = done.renamed.iter().any(|(b, _, _)| b == &dir.join(name));
            assert!(converted || still.as_deref().ok() == Some(&bytes[..]), "{name} was lost");
        }
        undo(&mut done);
        forget(&done);
        // every picture is back as it was, and nothing hidden is left
        for (name, bytes) in &pictures {
            assert_eq!(std::fs::read(dir.join(name)).ok().as_deref(), Some(&bytes[..]), "{name}");
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), pictures.len());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_kept_original_is_no_longer_listed_for_a_second_rename() {
        // pic.jpg was converted, its original kept hidden while Done is open
        let dir = std::env::temp_dir().join(format!("archtoys-own-temp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["pic.jpg", ".archtoys-original-1-2-0", ".archtoys-part-1-0", ".hidden"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let opts = Options { subfolders: true, ..Options::default() };
        let names: Vec<String> = list(std::slice::from_ref(&dir), &opts, 100)
            .iter()
            .skip(1)
            .map(|i| i.path.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names, [".hidden", "pic.jpg"]);
    }
}
