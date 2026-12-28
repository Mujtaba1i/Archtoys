//! A copy of ha.mr's link compressor (https://github.com/p2r3/ha.mr, MIT, p2r3), so QRunner
//! makes the same short links offline. Each step follows docs/compress.js in the same order:
//! the whole link is one big number, built from the end of the link to its start, then
//! written in an output alphabet. hamr-vectors.txt holds what ha.mr itself gives for 46 links
//! (support/hamr-data.mjs), and a test checks this copy gives exactly the same.
use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

const ASCII: &str = "!#$&'()*+,-./0123456789:;=?~@ABCDEFGHIJKLMNOPQRSTUVWXYZ[]_abcdefghijklmnopqrstuvwxyz";
const QR: &str = "$*+-./:0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// Each also has the hyphen and underscore. The last is ha.mr's whole link alphabet without "/".
const SUBALPHABETS: [&str; 8] = [
    "0123456789-_",
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ-_",
    "abcdefghijklmnopqrstuvwxyz-_",
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_",
    "abcdefghijklmnopqrstuvwxyz0123456789-_",
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-_",
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_",
    "!#$&'()*+,-.0123456789:;=?~@ABCDEFGHIJKLMNOPQRSTUVWXYZ[]_abcdefghijklmnopqrstuvwxyz%",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Alphabet {
    /// the text link, ha.mr#...
    Ascii,
    /// the QR code's, HTTPS://HA.MR/...: QR's alphanumeric mode, the smallest code
    Qr,
    Emoji,
}

/// ha.mr's dictionaries, read from data/hamr.txt.gz the first time a link is shortened.
struct Data {
    tld: HashMap<String, String>,
    /// longest first, the order compress() tries them in
    sld: Vec<(String, String)>,
    domain: HashMap<String, String>,
    path: HashMap<String, String>,
    emoji: Vec<String>,
}

fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut text = String::new();
        flate2::read::GzDecoder::new(&include_bytes!("../../data/hamr.txt.gz")[..])
            .read_to_string(&mut text)
            .expect("data/hamr.txt.gz is built in");
        let mut sections: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut lines = text.lines();
        while let Some(head) = lines.next() {
            let mut words = head.split(' ');
            let (Some("=="), Some(name), Some(n)) = (words.next(), words.next(), words.next()) else { break };
            let n: usize = n.parse().unwrap_or(0);
            sections.insert(name, lines.by_ref().take(n).collect());
        }
        let pairs = |name: &str| -> Vec<(String, String)> {
            sections
                .get(name)
                .into_iter()
                .flatten()
                .filter_map(|l| l.split_once('\t'))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        Data {
            tld: pairs("tld").into_iter().collect(),
            sld: pairs("sld"),
            domain: pairs("domain").into_iter().collect(),
            path: pairs("path").into_iter().collect(),
            emoji: sections.get("emoji").into_iter().flatten().map(|s| s.to_string()).collect(),
        }
    })
}

/// A whole number of any size, as ha.mr's BigInt: 32-bit limbs, the lowest first.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Big(Vec<u32>);

impl Big {
    fn from(n: u128) -> Big {
        let mut b = Big((0..4).map(|i| (n >> (32 * i)) as u32).collect());
        b.trim();
        b
    }
    fn trim(&mut self) {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
    }
    fn is_zero(&self) -> bool {
        self.0.is_empty()
    }
    fn mul_add(&mut self, m: u32, a: u32) {
        let mut carry = a as u64;
        for limb in &mut self.0 {
            let v = *limb as u64 * m as u64 + carry;
            *limb = v as u32;
            carry = v >> 32;
        }
        if carry > 0 {
            self.0.push(carry as u32);
        }
        self.trim();
    }
    fn shl(&mut self, bits: u32) {
        for _ in 0..bits / 32 {
            self.0.insert(0, 0);
        }
        let r = bits % 32;
        if r > 0 {
            self.mul_add(1 << r, 0);
        }
        self.trim();
    }
    fn add(&mut self, n: u128) {
        let mut carry = 0u64;
        let mut i = 0;
        while i < 4 || carry > 0 {
            if i == self.0.len() {
                self.0.push(0);
            }
            let v = self.0[i] as u64 + if i < 4 { (n >> (32 * i)) as u32 as u64 } else { 0 } + carry;
            self.0[i] = v as u32;
            carry = v >> 32;
            i += 1;
        }
        self.trim();
    }
    /// self = self / d, giving back the remainder
    fn div_rem(&mut self, d: u32) -> u32 {
        let mut rem = 0u64;
        for limb in self.0.iter_mut().rev() {
            let v = (rem << 32) | *limb as u64;
            *limb = (v / d as u64) as u32;
            rem = v % d as u64;
        }
        self.trim();
        rem as u32
    }
    fn dec(&mut self) {
        for limb in &mut self.0 {
            let (v, borrow) = limb.overflowing_sub(1);
            *limb = v;
            if !borrow {
                break;
            }
        }
        self.trim();
    }
}

impl PartialOrd for Big {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Big {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.len().cmp(&other.0.len()).then_with(|| self.0.iter().rev().cmp(other.0.iter().rev()))
    }
}

/// Puts a Huffman code into the number, its last bit first (huffmanEncode).
fn huffman(n: &mut Big, code: Option<&String>) -> Result<(), String> {
    let code = code.ok_or("a character ha.mr can't shorten")?;
    for bit in code.bytes().rev() {
        n.shl(1);
        if bit == b'1' {
            n.add(1);
        }
    }
    Ok(())
}

/// decodeURI then encodeURI, on a part that has no escaped reserved character: every escape
/// is decoded (it must be UTF-8), then all but A-Z a-z 0-9 ;,/?:@&=+$-_.!~*'()# is escaped.
fn reencode(part: &str) -> Result<String, String> {
    let b = part.as_bytes();
    let mut bytes = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = part.get(i + 1..i + 3).filter(|h| h.bytes().all(|c| c.is_ascii_hexdigit())).ok_or("a broken % in the link")?;
            bytes.push(u8::from_str_radix(hex, 16).map_err(|e| e.to_string())?);
            i += 3;
        } else {
            bytes.push(b[i]);
            i += 1;
        }
    }
    let text = String::from_utf8(bytes).map_err(|_| "a broken % in the link")?;
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || ";,/?:@&=+$-_.!~*'()#".contains(c) {
            out.push(c);
        } else {
            let mut buf = [0; 4];
            for byte in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    Ok(out)
}

/// Splits on %23 %24 %26 %2B %2C %2F %3A %3B %3D %3F %40 (any case), keeps those as they are
/// and re-encodes the rest.
fn normalize(value: &str) -> Result<String, String> {
    const RESERVED: [&str; 11] = ["23", "24", "26", "2B", "2C", "2F", "3A", "3B", "3D", "3F", "40"];
    let (mut out, mut start, b) = (String::new(), 0, value.as_bytes());
    let mut i = 0;
    while i + 2 < b.len() {
        if b[i] == b'%' && value.get(i + 1..i + 3).is_some_and(|h| RESERVED.iter().any(|r| r.eq_ignore_ascii_case(h))) {
            out += &reencode(&value[start..i])?;
            out += &value[i..i + 3];
            i += 3;
            start = i;
        } else {
            i += 1;
        }
    }
    out += &reencode(&value[start..])?;
    Ok(out)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Path,
    Query,
    Hash,
}

fn parse(input: &str) -> Result<url::Url, String> {
    url::Url::parse(input).or_else(|_| url::Url::parse(&format!("http://{input}"))).map_err(|e| e.to_string())
}

/// ha.mr's compress(): the link's payload, without "ha.mr#" in front.
pub fn compress(input: &str, alphabet: Alphabet) -> Result<String, String> {
    let d = data();
    let url = parse(input)?;
    let mut n = Big::from(1);

    let host = url.host_str().unwrap_or("").to_lowercase();
    let ipv6 = match url.host() {
        Some(url::Host::Ipv6(a)) => Some(u128::from(a)),
        _ => None,
    };
    let port = url.port().unwrap_or(0) as u128;
    let tld = if ipv6.is_none() && host.contains('.') { host.rsplit('.').next().map(str::to_string) } else { None };
    let known_tld = tld.as_ref().filter(|t| d.tld.contains_key(*t));
    let mut hostname = host.clone();
    if known_tld.is_some() {
        hostname = host.rsplit_once('.').map(|(h, _)| h.to_string()).unwrap_or_default();
    }
    let https = url.scheme() == "https";
    let www = ipv6.is_none() && host.starts_with("www.");
    if www {
        hostname = hostname.get(4..).unwrap_or("").to_string();
    }
    let sld = if ipv6.is_none() { d.sld.iter().find(|(k, _)| hostname.ends_with(k.as_str())) } else { None };
    let known_sld = sld.map(|(k, _)| k.as_str()).unwrap_or("");
    // JS slice(0, -0) is empty: no subdomain without a known SLD
    let subdomain = if known_sld.is_empty() { "" } else { &hostname[..hostname.len() - known_sld.len()] };

    let mut path = url.path().to_string();
    let index_html = path.ends_with("/index.html");
    let index_php = path.ends_with("/index.php");
    // "/index.html" or "/index.php", its "/" too
    if index_html {
        path.truncate(path.len() - 11);
    } else if index_php {
        path.truncate(path.len() - 10);
    }
    let mut segments: Vec<(Kind, String)> = path.split('/').filter(|s| !s.is_empty()).map(|s| (Kind::Path, s.to_string())).collect();
    if !segments.is_empty() && !index_html && !index_php && path.ends_with('/') {
        segments.push((Kind::Path, String::new()));
    }
    if let Some(q) = url.query().filter(|q| !q.is_empty()) {
        for p in q.split('&') {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            segments.push((Kind::Query, k.to_string()));
            segments.push((Kind::Query, v.to_string()));
        }
    }
    if let Some(h) = url.fragment().filter(|h| !h.is_empty()) {
        segments.push((Kind::Hash, h.to_string()));
    }
    for s in &mut segments {
        s.1 = normalize(&s.1)?;
    }

    let mut last = segments.last().map(|s| s.0);
    let mut query_index = 0;
    for j in (0..segments.len()).rev() {
        let (kind, value) = (&segments[j].0, segments[j].1.as_bytes());
        let first = j == segments.len() - 1;
        if !first && query_index % 2 != 1 {
            n.shl(1);
            if last == Some(Kind::Hash) && *kind == Kind::Query {
                n.add(1);
            } else if last == Some(Kind::Hash) && *kind == Kind::Path {
                n.add(1);
                n.shl(1);
                n.add(1);
            } else if last != Some(*kind) {
                n.shl(1);
                n.add(1);
            }
            last = Some(*kind);
        }
        if *kind == Kind::Query {
            query_index += 1;
        }
        let sub = SUBALPHABETS.iter().position(|a| value.iter().all(|c| a.as_bytes().contains(c)));

        let mut huff = n.clone();
        if !first {
            huffman(&mut huff, d.path.get("#"))?;
        }
        let mut i = value.len();
        while i > 0 {
            i -= 1;
            if i >= 2 && value[i - 2] == b'%' {
                let byte = u8::from_str_radix(std::str::from_utf8(&value[i - 1..=i]).unwrap_or(""), 16).map_err(|e| e.to_string())?;
                huff.mul_add(256, byte as u32);
                huffman(&mut huff, d.path.get("%"))?;
                i -= 2;
            } else if value[i] == b'~' {
                // ha.mr's dictionary has no "~": it is sent as %7E
                huff.mul_add(256, 126);
                huffman(&mut huff, d.path.get("%"))?;
            } else {
                huffman(&mut huff, d.path.get(&(value[i] as char).to_string()))?;
            }
        }
        huff.mul_add(SUBALPHABETS.len() as u32 + 1, 0);
        let Some(si) = sub else {
            n = huff;
            continue;
        };
        let alphabet = SUBALPHABETS[si].as_bytes();
        let len = alphabet.len() as u32 + 1;
        let mut s = n.clone();
        if !first {
            s.mul_add(len, 0);
        }
        for c in value.iter().rev() {
            let pos = alphabet.iter().position(|a| a == c).unwrap_or(0) as u32;
            s.mul_add(len, pos + 1);
        }
        s.mul_add(SUBALPHABETS.len() as u32 + 1, si as u32 + 1);
        n = if huff < s { huff } else { s };
    }

    if let Some(first) = segments.first() {
        n.mul_add(
            3,
            match first.0 {
                Kind::Path => 0,
                Kind::Query => 1,
                Kind::Hash => 2,
            },
        );
    }

    let end = d.domain.get("END");
    if let Some(a) = ipv6 {
        n.shl(128);
        n.add(a);
        huffman(&mut n, end)?;
    } else if known_sld.is_empty() {
        if !segments.is_empty() {
            huffman(&mut n, end)?;
        }
        for c in hostname.chars().rev() {
            huffman(&mut n, d.domain.get(&c.to_string()))?;
        }
    } else {
        if !subdomain.is_empty() {
            if !segments.is_empty() {
                huffman(&mut n, end)?;
            }
            for c in subdomain.chars().rev() {
                huffman(&mut n, d.domain.get(&c.to_string()))?;
            }
        }
        huffman(&mut n, sld.map(|(_, v)| v))?;
    }

    if !known_sld.is_empty() {
        n.shl(1);
        if !subdomain.is_empty() {
            n.add(1);
        }
    }
    n.shl(1);
    if !known_sld.is_empty() {
        n.add(1);
    }
    n.shl(1);
    if index_php {
        n.add(1);
    }
    if index_html || index_php {
        n.shl(1);
        n.add(1);
    }
    n.shl(1);
    if https {
        n.add(1);
    }
    n.shl(1);
    if www {
        n.add(1);
    }
    huffman(&mut n, known_tld.and_then(|t| d.tld.get(t)).or(d.tld.get("")))?;
    if port > 0 {
        n.mul_add(65536, 0);
        n.add(port);
    }
    n.shl(1);
    if port > 0 {
        n.add(1);
    }
    // version 0: no 1 bits, then the 0
    n.shl(1);

    Ok(to_text(n, alphabet))
}

/// numberToString: the number in the alphabet, its lowest digit first.
fn to_text(mut n: Big, alphabet: Alphabet) -> String {
    let symbols: Vec<&str> = match alphabet {
        Alphabet::Ascii => ASCII.split("").filter(|s| !s.is_empty()).collect(),
        Alphabet::Qr => QR.split("").filter(|s| !s.is_empty()).collect(),
        Alphabet::Emoji => data().emoji.iter().map(String::as_str).collect(),
    };
    let mut out = String::new();
    while !n.is_zero() {
        n.dec();
        out += symbols[n.div_rem(symbols.len() as u32) as usize];
    }
    out
}

/// The dictionaries the other way round, code to text, for expand() (decompress's inverted copies).
struct Decode {
    tld: HashMap<String, String>,
    sld: HashMap<String, String>,
    domain: HashMap<String, String>,
    path: HashMap<String, String>,
}

fn decode() -> &'static Decode {
    static DECODE: OnceLock<Decode> = OnceLock::new();
    DECODE.get_or_init(|| {
        let d = data();
        let flip = |m: &HashMap<String, String>| m.iter().map(|(k, v)| (v.clone(), k.clone())).collect();
        Decode {
            tld: flip(&d.tld),
            sld: d.sld.iter().map(|(k, v)| (v.clone(), k.clone())).collect(),
            domain: flip(&d.domain),
            path: flip(&d.path),
        }
    })
}

impl Big {
    fn odd(&self) -> bool {
        self.0.first().is_some_and(|l| l & 1 == 1)
    }
    /// number & 1, then number >>= 1
    fn take_bit(&mut self) -> bool {
        self.div_rem(2) == 1
    }
    fn above_one(&self) -> bool {
        self.0.len() > 1 || self.0.first().is_some_and(|&l| l > 1)
    }
}

/// huffmanDecode: bits from the low end until they make a code of `lookup`.
fn unhuffman(n: &mut Big, lookup: &HashMap<String, String>) -> Result<String, String> {
    let mut code = String::new();
    loop {
        code.push(if n.take_bit() { '1' } else { '0' });
        if let Some(text) = lookup.get(&code) {
            return Ok(text.clone());
        }
        if code.len() > 20 {
            return Err("not a ha.mr link".into());
        }
    }
}

/// ha.mr's decompress(): the link a payload stands for. Each step follows docs/compress.js.
pub fn decompress(payload: &str, alphabet: Alphabet) -> Result<String, String> {
    let d = decode();
    let symbols: Vec<&str> = match alphabet {
        Alphabet::Ascii => ASCII.split("").filter(|s| !s.is_empty()).collect(),
        Alphabet::Qr => QR.split("").filter(|s| !s.is_empty()).collect(),
        Alphabet::Emoji => data().emoji.iter().map(String::as_str).collect(),
    };
    // stringToNumber: from the end, the longest symbol first (the emoji are listed that way)
    let mut n = Big(Vec::new());
    let mut rest = payload;
    while !rest.is_empty() {
        let i = symbols.iter().position(|s| rest.ends_with(s)).ok_or("not a ha.mr link")?;
        n.mul_add(symbols.len() as u32, i as u32 + 1);
        rest = &rest[..rest.len() - symbols[i].len()];
    }
    // the version, unused so far
    while n.take_bit() {}
    let port = n.take_bit().then(|| n.div_rem(65536));
    let tld = unhuffman(&mut n, &d.tld)?;
    let www = n.take_bit();
    let https = n.take_bit();
    // only a 1 is taken here: a 0 is the "index.php" bit's place, taken below
    let mut index = "";
    if n.odd() {
        n.take_bit();
        index = if n.odd() { "/index.php" } else { "/index.html" };
    }
    n.take_bit();
    let mut subdomain = String::new();
    let domain = if n.take_bit() {
        let sub = n.take_bit();
        let sld = unhuffman(&mut n, &d.sld)?;
        while sub && n.above_one() {
            match unhuffman(&mut n, &d.domain)? {
                end if end == "END" => break,
                c => subdomain += &c,
            }
        }
        sld
    } else {
        let mut domain = unhuffman(&mut n, &d.domain)?;
        if domain == "END" {
            let mut low = 0u128;
            for (i, limb) in n.0.iter().take(4).enumerate() {
                low |= (*limb as u128) << (32 * i);
            }
            n.0.drain(..n.0.len().min(4));
            domain = format!("[{}]", std::net::Ipv6Addr::from(low));
        } else {
            while n.above_one() {
                match unhuffman(&mut n, &d.domain)? {
                    end if end == "END" => break,
                    c => domain += &c,
                }
            }
        }
        domain
    };
    let mut kind = n.div_rem(3);
    let mut path = String::new();
    let mut param = 0;
    while n.above_one() {
        match kind {
            0 => path.push('/'),
            2 => path.push('#'),
            _ => {
                path.push(if param % 2 == 1 {
                    '='
                } else if param == 0 {
                    '?'
                } else {
                    '&'
                });
                param += 1;
            }
        }
        match n.div_rem(SUBALPHABETS.len() as u32 + 1) as usize {
            0 => {
                while n.above_one() {
                    let c = unhuffman(&mut n, &d.path)?;
                    if c == "#" && kind != 2 {
                        break;
                    }
                    path += &c;
                    if c == "%" {
                        path += &format!("{:02x}", n.div_rem(256));
                    }
                }
            }
            v => {
                let letters = SUBALPHABETS[v - 1].as_bytes();
                while n.above_one() {
                    let i = n.div_rem(letters.len() as u32 + 1) as usize;
                    if i == 0 {
                        break;
                    }
                    path.push(letters[i - 1] as char);
                }
            }
        }
        // inside a query's key and value: no change of part
        if param % 2 == 1 {
            continue;
        }
        if n.odd() {
            if kind == 0 {
                n.take_bit();
                kind = if n.odd() { 2 } else { 1 };
            } else {
                kind = 2;
            }
        }
        n.take_bit();
    }
    let split = path.find(['?', '#']).unwrap_or(path.len());
    Ok(format!(
        "{}{}{subdomain}{domain}{}{}{}{index}{}",
        if https { "https://" } else { "http://" },
        if www { "www." } else { "" },
        if tld.is_empty() { String::new() } else { format!(".{tld}") },
        port.map(|p| format!(":{p}")).unwrap_or_default(),
        &path[..split],
        &path[split..],
    ))
}

/// The link a ha.mr link leads to, as ha.mr's page finds it (main.js): "ha.mr#..." in the ASCII
/// or the emoji alphabet, "HA.MR/..." (a QR code's) in the QR one. None for anything else.
pub fn expand(link: &str) -> Option<String> {
    let t = link.trim();
    let lower = t.to_ascii_lowercase();
    let at = ["https://www.ha.mr", "http://www.ha.mr", "https://ha.mr", "http://ha.mr", "www.ha.mr", "ha.mr"]
        .iter()
        .find(|p| lower.starts_with(*p))?
        .len();
    let (payload, qr) = match t.as_bytes().get(at) {
        Some(b'#') => (&t[at + 1..], false),
        Some(b'/') => (&t[at + 1..], true),
        _ => return None,
    };
    // decodeURIComponent, then no spaces
    let mut bytes = Vec::new();
    let mut i = 0;
    while i < payload.len() {
        let b = payload.as_bytes()[i];
        match (b, payload.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(v)) => {
                bytes.push(v);
                i += 3;
            }
            _ => {
                bytes.push(b);
                i += 1;
            }
        }
    }
    let payload = String::from_utf8(bytes).ok()?.replace(' ', "");
    if payload.trim().is_empty() {
        return None;
    }
    let alphabet = if qr {
        Alphabet::Qr
    } else if payload.chars().all(|c| ASCII.contains(c)) {
        Alphabet::Ascii
    } else {
        Alphabet::Emoji
    };
    decompress(&payload, alphabet).ok()
}

/// What QRunner checks before shortening, as ha.mr's page does: only http and https, no
/// user name or password. A link without "http://" gets it.
pub fn check(input: &str) -> Result<url::Url, &'static str> {
    let has_scheme = input.find("://").is_some_and(|i| i > 0 && input[..i].bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'));
    let url = url::Url::parse(&if has_scheme { input.to_string() } else { format!("http://{input}") }).map_err(|_| "not a link")?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err("only http and https links");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("a link with a user name or password");
    }
    Ok(url)
}

/// More than one part after the "?": ha.mr warns they often only track clicks.
pub fn tracking(url: &url::Url) -> bool {
    url.query_pairs().count() > 1
}

/// The same link without its "?" part, for "Remove them".
pub fn without_query(url: &url::Url) -> String {
    let mut u = url.clone();
    u.set_query(None);
    u.to_string()
}

/// How much shorter "ha.mr#" + the payload is than the link without http(s)://, in percent
/// (ha.mr's own count: 6 for "ha.mr#", emoji count one each). Below 0: longer.
pub fn saved_percent(input: &str, payload: &str, alphabet: Alphabet) -> i32 {
    let lower = input.to_lowercase();
    let bare = if lower.starts_with("https://") {
        &input[8..]
    } else if lower.starts_with("http://") {
        &input[7..]
    } else {
        input
    };
    let symbols = match alphabet {
        Alphabet::Emoji => {
            let emoji = &data().emoji;
            let mut rest = payload;
            let mut count = 0;
            while !rest.is_empty() {
                let cut = emoji
                    .iter()
                    .find(|e| rest.ends_with(e.as_str()))
                    .map(|e| e.len())
                    .unwrap_or_else(|| rest.chars().last().map_or(1, char::len_utf8));
                rest = &rest[..rest.len() - cut];
                count += 1;
            }
            count
        }
        _ => payload.chars().count(),
    };
    let len = bare.encode_utf16().count().max(1) as f64;
    let ratio = (1.0 - (symbols + 6) as f64 / len) * 100.0;
    if ratio > 0.0 {
        ratio.ceil() as i32
    } else {
        -((-ratio).floor() as i32)
    }
}

/// The short link and the QR code's text, or None for ha.mr's own address ("That's me!"),
/// which stays as it is.
pub struct Short {
    pub link: String,
    pub qr: String,
    pub percent: i32,
}

pub fn shorten(input: &str, https: bool, emoji: bool) -> Result<Short, String> {
    let url = check(input).map_err(str::to_string)?;
    let (scheme, upper) = if https { ("https", "HTTPS") } else { ("http", "HTTP") };
    let empty = |s: Option<&str>| s.is_none_or(str::is_empty);
    if url.host_str() == Some("ha.mr") && url.port().is_none() && url.path() == "/" && empty(url.query()) && empty(url.fragment()) {
        return Ok(Short { link: format!("{scheme}://ha.mr"), qr: format!("{upper}://HA.MR"), percent: 0 });
    }
    let alphabet = if emoji { Alphabet::Emoji } else { Alphabet::Ascii };
    // the checked link: "localhost:3000" alone would read as a "localhost:" link
    let payload = compress(url.as_str(), alphabet)?;
    Ok(Short {
        percent: saved_percent(input, &payload, alphabet),
        link: format!("{scheme}://ha.mr#{payload}"),
        qr: format!("{upper}://HA.MR/{}", compress(url.as_str(), Alphabet::Qr)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_as_hamr_itself() {
        let vectors = include_str!("hamr-vectors.txt");
        let mut n = 0;
        for line in vectors.lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = line.split('\t').collect();
            for (i, a) in [Alphabet::Ascii, Alphabet::Qr, Alphabet::Emoji].into_iter().enumerate() {
                let got = compress(f[0], a).unwrap_or_else(|_| "ERROR".into());
                assert_eq!(got, f[i + 1], "{} with {a:?}", f[0]);
                n += 1;
            }
        }
        assert_eq!(n, 46 * 3);
    }

    #[test]
    fn expands_back_to_the_link() {
        assert_eq!(expand("https://ha.mr#OhvUjZg4]p;g").as_deref(), Some("https://github.com/p2r3/ha.mr"));
        assert_eq!(expand("HTTPS://HA.MR/9KK/TR/NJ82/S4$").as_deref(), Some("https://github.com/p2r3/ha.mr"));
        assert_eq!(expand("http://ha.mr#.Uk6").as_deref(), Some("http://example.com"));
        assert_eq!(expand("https://example.com/ha.mr"), None);
        assert_eq!(expand("https://ha.mr"), None);
        assert_eq!(expand("https://ha.mr#"), None);
        // every link ha.mr itself shortened: its payloads in all three alphabets give it back
        let vectors = include_str!("hamr-vectors.txt");
        for line in vectors.lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = line.split('\t').collect();
            if f[1] == "ERROR" {
                continue;
            }
            for (i, a) in [Alphabet::Ascii, Alphabet::Qr, Alphabet::Emoji].into_iter().enumerate() {
                let back = decompress(f[i + 1], a).unwrap_or_else(|e| panic!("{} with {a:?}: {e}", f[0]));
                assert_eq!(compress(&back, a).as_deref(), Ok(f[i + 1]), "{} with {a:?} came back as {back}", f[0]);
            }
            let hash = format!("https://ha.mr#{}", f[1]);
            let qr = format!("HTTPS://HA.MR/{}", f[2]);
            assert_eq!(expand(&hash), expand(&qr), "{}", f[0]);
        }
    }

    #[test]
    fn big_numbers() {
        // against u128 while it fits
        let (mut b, mut r) = (Big::from(0x1234_5678_9abc_def0), 0x1234_5678_9abc_def0u128);
        b.mul_add(1000, 7);
        r = r * 1000 + 7;
        b.shl(33);
        r <<= 33;
        b.add(u64::MAX as u128);
        r += u64::MAX as u128;
        b.dec();
        r -= 1;
        assert_eq!(b, Big::from(r));
        assert_eq!(b.clone().div_rem(85), (r % 85) as u32);
        // past it: 128 bits up and back down
        b.shl(128);
        for _ in 0..8 {
            assert_eq!(b.div_rem(65536), 0);
        }
        assert_eq!(b, Big::from(r));
        assert!(Big::from(1 << 40) > Big::from(u32::MAX as u128));
        assert!(Big::from(0).is_zero());
    }

    #[test]
    fn checks_like_the_site() {
        assert!(check("example.com/a").is_ok());
        assert_eq!(check("ftp://example.com").unwrap_err(), "only http and https links");
        assert_eq!(check("https://me:pw@example.com").unwrap_err(), "a link with a user name or password");
        let u = check("https://www.amazon.com/dp/B0D1XD1ZV3?ref=nav_logo&th=1&psc=1").unwrap();
        assert!(tracking(&u));
        assert_eq!(without_query(&u), "https://www.amazon.com/dp/B0D1XD1ZV3");
        assert!(!tracking(&check("https://youtu.be/x?t=4").unwrap()));
    }

    #[test]
    fn short_links() {
        let s = shorten("https://github.com/p2r3/ha.mr", true, false).unwrap();
        assert_eq!(s.link, "https://ha.mr#OhvUjZg4]p;g");
        assert_eq!(s.qr, "HTTPS://HA.MR/9KK/TR/NJ82/S4$");
        // ha.mr's page: 1 - (12 + 6) / 21 = 14.3%, shown rounded up
        assert_eq!(s.percent, 15);
        assert_eq!(shorten("http://example.com", false, false).unwrap().link, "http://ha.mr#.Uk6");
        assert_eq!(shorten("https://ha.mr", true, false).unwrap().qr, "HTTPS://HA.MR");
        assert!(shorten("https://a-b_c.example.io/", true, false).is_err());
    }
}
