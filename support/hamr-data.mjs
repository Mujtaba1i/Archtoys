// Makes QRunner's copy of ha.mr's dictionaries and the test answers, from ha.mr's own code.
//
//   node support/hamr-data.mjs <ha.mr checkout>
//
// Writes data/hamr.txt.gz (the 4 dictionaries and the emoji alphabet, read by
// src/qrunner/hamr.rs) and src/qrunner/hamr-vectors.txt (what ha.mr's compress() gives
// for each test link, so `cargo test` checks the Rust copy gives the same).
// ha.mr: https://github.com/p2r3/ha.mr (MIT, p2r3), data/hamr-LICENSE.txt.
import { readFileSync, writeFileSync } from "node:fs";
import { gzipSync } from "node:zlib";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const repo = process.argv[2];
if (!repo) {
  console.error("Usage: node support/hamr-data.mjs <ha.mr checkout>");
  process.exit(1);
}
const here = new URL("..", import.meta.url).pathname;
const js = readFileSync(join(repo, "docs/compress.js"), "utf8");

// The dictionaries aren't exported: run their 4 lines on their own.
const lines = js.split("\n").filter((l) => /^const (tld|sld|domain|path)Encode = \{/.test(l));
if (lines.length !== 4) throw new Error(`expected 4 dictionaries, found ${lines.length}`);
const d = new Function(lines.join("\n") + "\nreturn { tldEncode, sldEncode, domainEncode, pathEncode };")();
// compress() looks for the longest known SLD first, in this exact order (JS's sort is stable)
const sldList = Object.keys(d.sldEncode).sort((a, b) => b.length - a.length);

const { compress } = await import(pathToFileURL(join(repo, "docs/compress.js")));
const { outputAlphabetASCII, outputAlphabetQR, outputAlphabetEmoji } = await import(pathToFileURL(join(repo, "docs/alphabets.js")));

const out = [];
const section = (name, keys, dict) => {
  out.push(`== ${name} ${keys.length}`);
  for (const k of keys) {
    if (/[\t\n]/.test(k)) throw new Error(`a key with a tab or a new line: ${JSON.stringify(k)}`);
    out.push(dict ? `${k}\t${dict[k]}` : k);
  }
};
section("tld", Object.keys(d.tldEncode), d.tldEncode);
section("sld", sldList, d.sldEncode);
section("domain", Object.keys(d.domainEncode), d.domainEncode);
section("path", Object.keys(d.pathEncode), d.pathEncode);
section("emoji", outputAlphabetEmoji);
// the two short alphabets live in the Rust code, checked here
if (outputAlphabetASCII.join("") !== "!#$&'()*+,-./0123456789:;=?~@ABCDEFGHIJKLMNOPQRSTUVWXYZ[]_abcdefghijklmnopqrstuvwxyz") throw new Error("ASCII alphabet changed");
if (outputAlphabetQR.join("") !== "$*+-./:0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ") throw new Error("QR alphabet changed");
writeFileSync(join(here, "data/hamr.txt.gz"), gzipSync(out.join("\n") + "\n", { level: 9 }));

const links = [
  "https://github.com/p2r3/ha.mr",
  "https://www.amazon.com/dp/B0D1XD1ZV3",
  "https://www.amazon.com/dp/B0D1XD1ZV3?ref=nav_logo&th=1&psc=1",
  "http://example.com",
  "example.com",
  "example.com/",
  "https://example.com/a/b/c/",
  "https://EXAMPLE.com/Path/With/Case",
  "https://en.wikipedia.org/wiki/QR_code",
  "https://en.wikipedia.org/wiki/M%C3%BCnchen",
  "https://de.wikipedia.org/wiki/München",
  "https://münchen.de/stadt",
  "https://xn--mnchen-3ya.de/",
  "https://docs.google.com/forms/d/e/1FAIpQLSc/viewform?usp=sf_link",
  "https://youtu.be/dQw4w9WgXcQ",
  "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s",
  "https://example.com:8443/admin",
  "http://localhost:3000/",
  "http://192.168.1.10/index.html",
  "http://[2001:db8::1]:8080/x",
  "https://[::1]/",
  "https://example.org/index.php",
  "https://example.org/blog/index.html",
  "https://example.net/~user/page",
  "https://example.net/a%2Fb/c%3Fd",
  "https://example.net/a%2fb",
  "https://example.net/with%20space/and%25percent",
  "https://example.net/search?q=hello+world&lang=en",
  "https://example.net/search?flag",
  "https://example.net/search?a=1&b&c=",
  "https://example.net/#top",
  "https://example.net/page#section-2",
  "https://example.net/page?x=1#frag",
  "https://example.net?only=query",
  "https://example.net#only-hash",
  "https://sub.domain.example.co.uk/deep/path",
  "https://notgoogle.com/",
  "https://maps.google.com/?q=Lisbon",
  "https://a-b_c.example.io/x_y-z",
  "https://example.com/UPPER/lower/MiXeD123/456",
  "https://example.com/!$&'()*+,;=:@",
  "https://example.com/emoji/😀",
  "https://reddit.com/r/rust/comments/abc123/some_title/",
  "https://lisbonjazz.pt/tickets",
  "https://ha.mr",
  "https://example.com/%zz",
];
const vec = [];
for (const link of links) {
  const row = [link];
  for (const a of [outputAlphabetASCII, outputAlphabetQR, outputAlphabetEmoji]) {
    try {
      row.push(compress(link, a));
    } catch {
      row.push("ERROR");
    }
  }
  vec.push(row.join("\t"));
}
writeFileSync(join(here, "src/qrunner/hamr-vectors.txt"),
  "# link, then ha.mr's compress() with the ASCII, QR and emoji alphabets (support/hamr-data.mjs)\n" + vec.join("\n") + "\n");
console.log(`${out.length} data lines, ${vec.length} test links`);
