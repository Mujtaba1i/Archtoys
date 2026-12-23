//! Hostile input for the "survives" tests next to each function that reads outside input.
//! They check nothing panics, because a release build aborts on panic.

/// Repeatable xorshift, so a failure can be run again exactly.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Rng(seed.max(1))
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub(crate) fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    pub(crate) fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.next() as u8).collect()
    }
}

/// Text no one should type, and some anyone might.
pub(crate) fn texts() -> Vec<String> {
    let mut out: Vec<String> = [
        "",
        " ",
        "\t\n\r",
        "\0",
        "#",
        "##",
        "#ffff",
        "#gggggg",
        "#12345678901234567890",
        "rgb(",
        "rgb()",
        "rgb(,,)",
        "rgb(255,255,255,255,255)",
        "rgb(-1,-1,-1)",
        "rgb(999999999999999999999,0,0)",
        "rgb(1e309,0,0)",
        "rgb(NaN,inf,-inf)",
        "hsl(360,100%,100%)",
        "hsl(-720, -5%, 500%)",
        "hsla(1,2,3,4,5)",
        "cmyk(100%,100%,100%,100%)",
        "cmyk(0,0,0)",
        "oklch(1 1 1 1)",
        "oklch(NaN NaN NaN)",
        "oklab(-1e30 1e30 0)",
        "hwb(0 200% 200%)",
        "%%%%",
        "((((((((",
        "))))",
        ",,,,,",
        "+",
        "++",
        "Ctrl+",
        "+C",
        "Ctrl++C",
        "Ctrl+Shift+Alt+Super+Meta+F99",
        "F0",
        "F255",
        "Key.Escape",
        "ÄÖÜ ß é",
        "日本語のテキスト",
        "مرحبا بالعالم",
        "שלום",
        "🎨🌈🔴",
        "\u{202e}reversed",
        "\u{fffd}\u{feff}",
        "a\u{0301}\u{0301}\u{0301}\u{0301}",
        "red red red red red red red red red red red red red red",
        "dark light pale deep red",
        "xqzvw",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    out.push("a".repeat(100_000));
    out.push("#".repeat(10_000));
    out.push("9".repeat(5_000));
    out.push("(".repeat(5_000));
    out.push("é".repeat(20_000));
    let pieces = ["#", "rgb(", ")", ",", "%", " ", "-", ".", "e", "1", "255", "0", "ff", "red", "+", "Ctrl", "日", "é", "\n", "NaN"];
    let mut rng = Rng::new(0x5eed);
    for _ in 0..2_000 {
        let n = rng.below(12) as usize;
        out.push((0..n).map(|_| pieces[rng.below(pieces.len() as u64) as usize]).collect());
    }
    for _ in 0..300 {
        let n = rng.below(40) as usize;
        out.push(String::from_utf8_lossy(&rng.bytes(n)).into_owned());
    }
    out
}

/// Files that aren't what they claim.
pub(crate) fn files() -> Vec<Vec<u8>> {
    let mut rng = Rng::new(0xf11e);
    let mut out = vec![
        vec![],
        vec![0],
        b"{".to_vec(),
        b"null".to_vec(),
        b"[]".to_vec(),
        b"\x89PNG\r\n\x1a\n".to_vec(),
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\xff\xff\xff\xff\xff\xff\xff\xff\x08\x06\0\0\0".to_vec(),
        b"\x1f\x8b\x08\0\0\0\0\0".to_vec(),
        b"ATFI".to_vec(),
    ];
    for len in [1, 7, 64, 1000, 100_000] {
        out.push(rng.bytes(len));
    }
    out
}

/// File names no one should give a file, and some anyone might. 255 bytes is the longest allowed.
pub(crate) fn names() -> Vec<std::ffi::OsString> {
    use std::os::unix::ffi::OsStringExt;
    let mut out: Vec<std::ffi::OsString> = [
        "a",
        "-rf",
        "--update",
        "..a",
        "...",
        ".hidden",
        ".archtoys-original-1-2-0",
        "a.",
        ".a.b.",
        "no extension",
        "two..dots.jpg",
        "line\nbreak.jpg",
        "tab\there.png",
        "\u{202e}gpj.exe",
        "e\u{301}\u{301}\u{301}.png",
        "😀🎨.webp",
        "日本語の写真.JPG",
        "مرحبا.png",
        "IMG_2026-12-18_001.jpg",
        "pic[0].png",
        "100%d.png",
        "$1 ${start=1} $$.txt",
        "it's \"quoted\" \\ back.txt",
        "*?{a,b}.png",
        " leading and trailing ",
        "ß.İ.ǅ.ﬁ",
    ]
    .iter()
    .map(std::ffi::OsString::from)
    .collect();
    out.push(format!("{}.png", "a".repeat(251)).into());
    out.push("é".repeat(127).into());
    for bytes in [&b"caf\xe9.jpg"[..], b"\xff\xfe", b"half \xe6\x97.png", b"\xc0\xaf.txt"] {
        out.push(std::ffi::OsString::from_vec(bytes.to_vec()));
    }
    let mut rng = Rng::new(0x0a3e5);
    for _ in 0..40 {
        let n = 1 + rng.below(40) as usize;
        // any byte but / and NUL, the only two a name can't have
        let bytes: Vec<u8> = rng.bytes(n).into_iter().map(|b| if b == b'/' || b == 0 { b'x' } else { b }).collect();
        out.push(std::ffi::OsString::from_vec(bytes));
    }
    out
}

/// A fresh hostile tree in `root`: every name of `names`, 40 deep, link loops, a dangling link,
/// an unreadable and a read-only folder, and `wide` files in one folder.
pub(crate) fn tree(root: &std::path::Path, wide: usize) {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let _ = std::fs::remove_dir_all(root);
    std::fs::create_dir_all(root.join("wide")).unwrap();
    for (i, name) in names().iter().enumerate() {
        let _ = std::fs::write(root.join(name), format!("file {i}"));
    }
    let mut deep = root.join("deep");
    for i in 0..40 {
        deep = deep.join(format!("d{i}"));
    }
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("bottom.txt"), "bottom").unwrap();
    let _ = symlink(".", root.join("loop"));
    let _ = symlink("..", root.join("deep/up"));
    let _ = symlink("/nowhere/at/all", root.join("dangling.png"));
    std::fs::create_dir_all(root.join("locked/inside")).unwrap();
    let _ = std::fs::set_permissions(root.join("locked"), std::fs::Permissions::from_mode(0o000));
    // read-only for a normal user (root may do anything)
    std::fs::create_dir_all(root.join("readonly")).unwrap();
    std::fs::write(root.join("readonly/kept.txt"), "kept").unwrap();
    let _ = std::fs::set_permissions(root.join("readonly"), std::fs::Permissions::from_mode(0o555));
    for i in 0..wide {
        std::fs::write(root.join("wide").join(format!("IMG_{i:05}.jpg")), "").unwrap();
    }
}

/// Undoes `tree`'s unreadable folder, so the tree can be deleted.
pub(crate) fn untree(root: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    for folder in ["locked", "readonly"] {
        let _ = std::fs::set_permissions(root.join(folder), std::fs::Permissions::from_mode(0o755));
    }
    let _ = std::fs::remove_dir_all(root);
}

/// Pictures that aren't what they say, as (name, bytes). The names say what they claim.
pub(crate) fn pictures() -> Vec<(String, Vec<u8>)> {
    let png = |w: u32, h: u32| {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&h.to_be_bytes());
        b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        b
    };
    let mut out = vec![
        ("zero.png".to_string(), png(0, 0)),
        ("huge.png".to_string(), png(u32::MAX, u32::MAX)),
        ("wide.png".to_string(), png(1_000_000, 1)),
        ("cut.png".to_string(), png(4, 4)[..20].to_vec()),
        ("cut.jpg".to_string(), vec![0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF, b'E', b'x', b'i', b'f', 0, 0, b'M', b'M', 0, 42]),
        ("sof.jpg".to_string(), vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 2, 0xFF, 0xC0, 0, 3, 8]),
        ("gif.gif".to_string(), b"GIF89a\xff\xff".to_vec()),
        ("webp.webp".to_string(), b"RIFF\0\0\0\0WEBPVP8X".to_vec()),
        ("bmp.bmp".to_string(), b"BM\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x80\0\0\0\x80".to_vec()),
        ("tiff.tif".to_string(), b"II*\0\xff\xff\xff\xff".to_vec()),
        ("loop.tif".to_string(), b"MM\0*\0\0\0\x08\0\x01\x87\x69\0\x04\0\0\0\x01\0\0\0\x08".to_vec()),
        ("heic.heic".to_string(), b"\0\0\0\x18ftypheic".to_vec()),
        ("script.png".to_string(), b"#!/bin/sh\necho hi\n".to_vec()),
        ("empty.jpg".to_string(), Vec::new()),
        ("svg.png".to_string(), b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec()),
    ];
    let mut rng = Rng::new(0x9e7);
    let starts: Vec<Vec<u8>> = out.iter().map(|(_, b)| b.clone()).collect();
    for (i, start) in starts.iter().enumerate() {
        let mut b = start.clone();
        let n = 1 + rng.below(300) as usize;
        b.extend(rng.bytes(n));
        out.push((format!("garbage{i}.{}", ["png", "jpg", "gif", "webp", "bmp", "tif"][i % 6]), b));
    }
    out
}

/// JSON values of every wrong kind, for a setting of any type.
pub(crate) fn json_values() -> Vec<String> {
    let mut out: Vec<String> = [
        "null",
        "true",
        "0",
        "-1",
        "1e39",
        "-1e39",
        "1e400",
        "18446744073709551616",
        "-9223372036854775809",
        "0.5",
        "\"\"",
        "\"x\"",
        "[]",
        "{}",
        "[null]",
        "[[]]",
        "{\"\": 1}",
        "[1, \"a\", null, {}]",
        "\"Zone\"",
        "{\"Split\": 1}",
        "{\"Split\": {}}",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    out.push(format!("{}{}", "[".repeat(200), "]".repeat(200)));
    out.push(format!("\"{}\"", "a".repeat(100_000)));
    out
}
