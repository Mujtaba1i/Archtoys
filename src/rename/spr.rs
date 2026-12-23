//! S.P.R (smart pattern recognition): what the selected names share, best first
//! (a word they start with, a date, a word they all have). It only fills Search for.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

/// Caps the names a selected folder is looked in, so a home folder can't keep it busy.
pub const MAX_NAMES: usize = 2000;
pub const MAX_DEPTH: usize = 3;

/// Looks inside the selected folders only with Subfolders on.
pub fn depth(subfolders: bool) -> usize {
    if subfolders {
        MAX_DEPTH
    } else {
        0
    }
}
/// suggestions under the arrow
const MAX_FOUND: usize = 6;

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub text: String,
    /// how many names have it
    pub count: usize,
    /// the tooltip's words before the pattern: "All 10 names start with"
    pub why: String,
}

/// The order they're suggested in: words the names start with first (what
/// people rename most: a camera's or an app's name), then dates, then words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Start,
    Date,
    Word,
}

/// The names to look at, (name, is a folder): the selected ones, then what's in the selected
/// folders, nearest first. Hidden ones, links and unreadable entries are skipped.
pub fn names(selected: &[PathBuf], max: usize, depth: usize) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut walk = VecDeque::new();
    for path in selected {
        let is_dir = std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir());
        if let Some(name) = path.file_name() {
            out.push((name.to_string_lossy().to_string(), is_dir));
        }
        if is_dir && depth > 0 {
            walk.push_back((path.clone(), 1));
        }
    }
    while let Some((dir, level)) = walk.pop_front() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for entry in read.flatten() {
            if out.len() >= max {
                return out;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
            if is_dir && level < depth {
                walk.push_back((entry.path(), level + 1));
            }
            out.push((name, is_dir));
        }
    }
    out
}

/// A file's name without its extension (a dot-name like .bashrc is all name).
fn stem(name: &str) -> &str {
    name.rfind('.').filter(|&i| i > 0).map_or(name, |i| &name[..i])
}

/// The words in a name, letters of any language, 3 or more: (where, word).
fn words(s: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in s.char_indices().chain(std::iter::once((s.len(), ' '))) {
        match (c.is_alphabetic(), start) {
            (true, None) => start = Some(i),
            (false, Some(a)) => {
                if s[a..i].chars().count() >= 3 {
                    out.push((a, &s[a..i]));
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// The first date in a name: the month ("2026-12"), and the day when it says one. Only with
/// - _ or . between the parts: 8 digits in a row are as often a counter as a date.
fn date(s: &str) -> Option<(String, Option<String>)> {
    let b = s.as_bytes();
    let digits = |from: usize, n: usize| b.get(from..from + n).is_some_and(|d| d.iter().all(u8::is_ascii_digit));
    let two = |at: usize| (b[at] - b'0') * 10 + (b[at + 1] - b'0');
    for i in 0..b.len() {
        if (i > 0 && b[i - 1].is_ascii_digit()) || !digits(i, 4) || !matches!(&b[i..i + 2], b"19" | b"20") {
            continue;
        }
        let sep = match b.get(i + 4) {
            Some(&c) if matches!(c, b'-' | b'_' | b'.') => c,
            _ => continue,
        };
        if !digits(i + 5, 2) || !(1..=12).contains(&two(i + 5)) || b.get(i + 7).is_some_and(u8::is_ascii_digit) {
            continue;
        }
        // all ASCII up to i + 7, so these are whole characters
        let day = (b.get(i + 7) == Some(&sep)
            && digits(i + 8, 2)
            && (1..=31).contains(&two(i + 8))
            && !b.get(i + 10).is_some_and(u8::is_ascii_digit))
        .then(|| s[i..i + 10].to_string());
        return Some((s[i..i + 7].to_string(), day));
    }
    None
}

/// What the names share, best first (at most a few).
pub fn find(names: &[(String, bool)]) -> Vec<Found> {
    let total = names.len();
    // at least 2 names, and a quarter of them
    let enough = |n: usize| n >= 2 && n * 4 >= total;
    let how_many = |n: usize| match n {
        2 if total == 2 => "Both names".to_string(),
        _ if n == total => format!("All {n} names"),
        _ => format!("{n} names"),
    };
    // by the word in small letters: (as first written, names with it, names starting with it)
    let mut seen_words: HashMap<String, (String, usize, usize)> = HashMap::new();
    // by the month as written: (names with it, the days they say)
    let mut months: HashMap<String, (usize, HashSet<Option<String>>)> = HashMap::new();
    for (name, is_dir) in names {
        let name = if *is_dir { name.as_str() } else { stem(name) };
        let mut once = HashSet::new();
        for (at, word) in words(name) {
            let key = word.to_lowercase();
            if !once.insert(key.clone()) {
                continue;
            }
            let entry = seen_words.entry(key).or_insert_with(|| (word.to_string(), 0, 0));
            entry.1 += 1;
            if at == 0 {
                entry.2 += 1;
            }
        }
        if let Some((month, day)) = date(name) {
            let entry = months.entry(month).or_default();
            entry.0 += 1;
            entry.1.insert(day);
        }
    }
    let mut found: Vec<(Kind, Found)> = Vec::new();
    for (text, n, starting) in seen_words.into_values().filter(|w| enough(w.1)) {
        let (kind, verb) = if starting == n { (Kind::Start, "start with") } else { (Kind::Word, "have") };
        found.push((kind, Found { why: format!("{} {verb}", how_many(n)), text, count: n }));
    }
    for (month, (n, days)) in months.into_iter().filter(|m| enough(m.1 .0)) {
        // all on one day: that day
        let (text, what) = match days.into_iter().collect::<Vec<_>>().as_slice() {
            [Some(day)] => (day.clone(), "date"),
            _ => (month, "month"),
        };
        found.push((Kind::Date, Found { why: format!("{} hold the {what}", how_many(n)), text, count: n }));
    }
    found
        .sort_by(|(ka, a), (kb, b)| ka.cmp(kb).then(b.count.cmp(&a.count)).then(b.text.len().cmp(&a.text.len())).then(a.text.cmp(&b.text)));
    found.into_iter().take(MAX_FOUND).map(|(_, f)| f).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(names: &[&str]) -> Vec<(String, bool)> {
        names.iter().map(|n| (n.to_string(), false)).collect()
    }

    fn texts(found: &[Found]) -> Vec<&str> {
        found.iter().map(|f| f.text.as_str()).collect()
    }

    #[test]
    fn the_mockups_names() {
        // 01: one pattern (8 digits in a row aren't taken for a date)
        let shots: Vec<String> =
            ["091502", "091544", "093010", "101233", "101240"].iter().map(|t| format!("Screenshot_20261218_{t}.png")).collect();
        let found = find(&shots.iter().map(|n| (n.clone(), false)).collect::<Vec<_>>());
        assert_eq!(found, vec![Found { text: "Screenshot".into(), count: 5, why: "All 5 names start with".into() }]);
        // 02: several, words they start with first, then the month
        let mut names: Vec<String> =
            ["18_0915", "19_1012", "20_1147", "21_0930"].iter().map(|t| format!("Screenshot_2026-12-{t}.png")).collect();
        names.extend(["18_0812", "19_1730", "20_0945"].iter().map(|t| format!("IMG_2026-12-{t}.jpg")));
        let found = find(&names.iter().map(|n| (n.clone(), false)).collect::<Vec<_>>());
        assert_eq!(texts(&found), ["Screenshot", "IMG", "2026-12"]);
        assert_eq!(found[1].why, "3 names start with");
        assert_eq!(found[2].why, "All 7 names hold the month");
    }

    #[test]
    fn dates_words_and_odd_names() {
        // one day for all: the day
        let found = find(&files(&["trip 2026_08_14 a.jpg", "dinner 2026_08_14.jpg", "2026_08_14 beach.jpg"]));
        assert_eq!(found[0].text, "2026_08_14");
        assert_eq!(found[0].why, "All 3 names hold the date");
        // not dates: a 13th month, a longer number
        assert_eq!(date("2026-13-01"), None);
        assert_eq!(date("120261201"), None);
        assert_eq!(date("x2026.12y").map(|d| d.0), Some("2026.12".into()));
        // a word they all have, not at the start, in any language and case
        let found = find(&files(&["Été à Paris 1.jpg", "été à Lyon.jpg", "photos de l'été.png"]));
        assert_eq!(texts(&found), ["Été"]);
        assert_eq!(found[0].why, "All 3 names have");
        // no extension, dot-names, folders keep their dots, too few in common
        let odd = [("notes", false), (".notes", false), ("notes.d", true), ("misc.txt", false)];
        let found = find(&odd.map(|(n, d)| (n.to_string(), d)));
        assert_eq!(texts(&found), ["notes"]);
        assert_eq!(found[0].count, 3);
        assert!(find(&files(&["a.txt", "b.txt"])).is_empty());
        assert_eq!(find(&files(&["report draft.txt", "notes draft.txt"]))[0].why, "Both names have");
        assert!(find(&[]).is_empty());
    }

    #[test]
    fn folders_are_looked_in_up_to_the_caps() {
        let dir = std::env::temp_dir().join(format!("archtoys-spr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Trip/one/two/three")).unwrap();
        std::fs::create_dir_all(dir.join("Empty")).unwrap();
        std::fs::create_dir_all(dir.join("Trip/.git")).unwrap();
        for f in ["Trip/IMG_1.jpg", "Trip/one/IMG_2.jpg", "Trip/one/two/IMG_3.jpg", "Trip/one/two/three/IMG_4.jpg", "Trip/.hidden"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let selected = [dir.join("Trip"), dir.join("Empty"), dir.join("gone.txt")];
        let all = names(&selected, 100, 3);
        let listed: HashSet<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
        // three deep, not four. Hidden ones and their content left out, a vanished file is still a selected name
        assert!(listed.contains("IMG_3.jpg") && !listed.contains("IMG_4.jpg") && listed.contains("three"), "{listed:?}");
        assert!(!listed.contains(".git") && !listed.contains(".hidden") && listed.contains("gone.txt"));
        assert_eq!(names(&selected, 4, 3).len(), 4);
        assert_eq!(names(&selected, 100, 0).len(), 3);
        // Subfolders off: only the selected names, Subfolders on: inside too
        assert_eq!(names(&selected, 100, depth(false)), names(&selected, 100, 0));
        assert_eq!(names(&selected, 100, depth(true)), all);
        assert_eq!(find(&all)[0].text, "IMG");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod hunt_tests {
    use super::*;
    use crate::hunt;

    #[test]
    fn spr_survives_hostile_names_and_trees_within_its_caps() {
        let root = std::env::temp_dir().join(format!("archtoys-hunt-spr-{}", std::process::id()));
        hunt::tree(&root, 10_000);
        let started = std::time::Instant::now();
        let selected = [root.clone(), root.join("loop"), root.join("dangling.png"), root.join("deep"), PathBuf::from("/nowhere/at/all")];
        let list = names(&selected, MAX_NAMES, MAX_DEPTH);
        assert!(list.len() <= MAX_NAMES + selected.len(), "{}", list.len());
        assert!(list.iter().skip(selected.len()).all(|(n, _)| !n.starts_with('.')));
        let found = find(&list);
        assert!(found.len() <= MAX_FOUND && found.iter().all(|f| f.count >= 2 && !f.text.is_empty()));
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
        assert!(names(&selected, 0, 0).len() <= selected.len());
        hunt::untree(&root);
    }

    #[test]
    fn spr_survives_any_text_as_names() {
        let texts = hunt::texts();
        for t in &texts {
            let _ = (date(t), words(t), stem(t));
        }
        for chunk in texts.chunks(97) {
            let list: Vec<(String, bool)> = chunk.iter().enumerate().map(|(i, t)| (t.clone(), i % 2 == 0)).collect();
            assert!(find(&list).len() <= MAX_FOUND);
        }
        let all: Vec<(String, bool)> = hunt::names().iter().map(|n| (n.to_string_lossy().into_owned(), false)).collect();
        let _ = find(&all);
        let _ = find(&[]);
    }
}
