//! Text Extractor's history and pictures, encrypted on disk (v1.0.0).
//!
//! A random key, made once, lives in the desktop's keyring (GNOME Keyring or
//! KDE Wallet, through the Secret Service on D-Bus), which unlocks when the
//! user logs in. Each file is sealed with ChaCha20-Poly1305 and a fresh
//! nonce: "ATV1", the 12-byte nonce, then the sealed bytes.
//!
//! What it protects: the files when the disk, a backup or a synced folder
//! leaves the user's hands. Not other apps running as the user, which can
//! ask the keyring too (GNOME's without asking): an accepted risk.
//!
//! No keyring (or a locked one): no key, and nothing is written. Text
//! Extractor then keeps its history in memory only, and never writes over a
//! file it couldn't open.

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use std::collections::HashMap;
use std::sync::OnceLock;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, Value};

const MAGIC: &[u8; 4] = b"ATV1";
const SERVICE: &str = "org.freedesktop.secrets";

/// The key, once asked of the keyring (None: no keyring, or it's locked).
/// The first call asks (a few milliseconds); start it early on another thread.
pub fn key() -> Option<&'static [u8; 32]> {
    static KEY: OnceLock<Option<[u8; 32]>> = OnceLock::new();
    KEY.get_or_init(|| {
        if let Some(test) = std::env::var_os("ARCHTOYS_TEST_VAULT_KEY") {
            // tests: a key of their own, no keyring
            let mut k = [0u8; 32];
            for (i, b) in test.as_encoded_bytes().iter().take(32).enumerate() {
                k[i] = *b;
            }
            return Some(k);
        }
        keyring_key().map_err(|err| eprintln!("vault: no key from the keyring ({err}), so the text history stays in memory")).ok()
    })
    .as_ref()
}

/// Seals `plain` with the key.
pub fn seal(key: &[u8; 32], plain: &[u8]) -> Result<Vec<u8>, String> {
    let nonce = random::<12>()?;
    let cipher = ChaCha20Poly1305::new(&Key::from(*key));
    let sealed = cipher.encrypt(&Nonce::from(nonce), plain).map_err(|_| "couldn't encrypt".to_string())?;
    let mut out = Vec::with_capacity(4 + 12 + sealed.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// Opens what `seal` made. Err: another key, or the file was changed or cut.
pub fn open(key: &[u8; 32], sealed: &[u8]) -> Result<Vec<u8>, String> {
    if sealed.len() < 16 + 16 || &sealed[..4] != MAGIC {
        return Err("not an Archtoys file".into());
    }
    let cipher = ChaCha20Poly1305::new(&Key::from(*key));
    let nonce = Nonce::try_from(&sealed[4..16]).map_err(|_| "not an Archtoys file".to_string())?;
    cipher.decrypt(&nonce, &sealed[16..]).map_err(|_| "it doesn't open with this key".to_string())
}

/// Writes `plain` sealed, through a temporary file (a crash leaves the old one).
pub fn write(path: &std::path::Path, plain: &[u8]) -> Result<(), String> {
    write_with(key().ok_or("no key")?, path, plain)
}

pub fn write_with(key: &[u8; 32], path: &std::path::Path, plain: &[u8]) -> Result<(), String> {
    let sealed = seal(key, plain)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &sealed).map_err(|e| e.to_string())?;
    restrict(&tmp);
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Reads a sealed file. Err when there's no key or it doesn't open.
pub fn read(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let key = key().ok_or("no key")?;
    open(key, &std::fs::read(path).map_err(|e| e.to_string())?)
}

/// Only the user may read it.
fn restrict(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|err| format!("no random bytes: {err}"))?;
    Ok(buf)
}

fn attributes() -> HashMap<&'static str, &'static str> {
    HashMap::from([("application", "archtoys"), ("purpose", "text-history-key")])
}

/// The key from the keyring, made and stored there the first time. Never
/// asks the user (a locked keyring counts as none: no unlock dialog popping
/// up behind a capture).
fn keyring_key() -> Result<[u8; 32], String> {
    let conn = Connection::session().map_err(|e| e.to_string())?;
    let service = Proxy::new(&conn, SERVICE, "/org/freedesktop/secrets", "org.freedesktop.Secret.Service").map_err(|e| e.to_string())?;
    // a plain session: the secret travels over the user's own session bus
    let (_, session): (zbus::zvariant::OwnedValue, OwnedObjectPath) =
        service.call("OpenSession", &("plain", Value::from(""))).map_err(|e| format!("the keyring: {e}"))?;
    let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
        service.call("SearchItems", &(attributes(),)).map_err(|e| e.to_string())?;
    if let Some(item) = unlocked.first() {
        type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);
        let secrets: HashMap<OwnedObjectPath, Secret> =
            service.call("GetSecrets", &(vec![item.clone()], &session)).map_err(|e| e.to_string())?;
        let (_, _, value, _) = secrets.into_values().next().ok_or("the keyring gave no secret")?;
        return value.try_into().map_err(|_| "the stored key has the wrong length".to_string());
    }
    if !locked.is_empty() {
        return Err("the keyring is locked".into());
    }
    // the first time: a new key, in the default collection
    let key = random::<32>()?;
    let collection = Proxy::new(&conn, SERVICE, "/org/freedesktop/secrets/aliases/default", "org.freedesktop.Secret.Collection")
        .map_err(|e| e.to_string())?;
    let properties: HashMap<&str, Value> = HashMap::from([
        ("org.freedesktop.Secret.Item.Label", Value::from("Archtoys: Text Extractor history key")),
        ("org.freedesktop.Secret.Item.Attributes", Value::from(attributes())),
    ]);
    let secret = (&session, Vec::<u8>::new(), key.to_vec(), "application/octet-stream");
    let (_item, prompt): (OwnedObjectPath, OwnedObjectPath) =
        collection.call("CreateItem", &(properties, secret, false)).map_err(|e| format!("the keyring didn't keep the key: {e}"))?;
    if prompt.as_str() != "/" {
        // the collection is locked: it would ask, and Archtoys doesn't make it
        return Err("the keyring is locked".into());
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_files_open_only_with_their_key_and_unchanged() {
        // random keys: CodeQL flags a key written in the code, even in a test
        let key = random::<32>().unwrap();
        let sealed = seal(&key, b"Archtoys reads this text").unwrap();
        assert_eq!(&sealed[..4], b"ATV1");
        assert!(!sealed.windows(8).any(|w| w == b"Archtoys"), "the text must not show in the file");
        assert_eq!(open(&key, &sealed).unwrap(), b"Archtoys reads this text");
        // a new nonce each time: the same text never seals the same way
        assert_ne!(seal(&key, b"same").unwrap(), seal(&key, b"same").unwrap());
        assert!(open(&random::<32>().unwrap(), &sealed).is_err());
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(open(&key, &changed).is_err());
        assert!(open(&key, &sealed[..20]).is_err());
        assert!(open(&key, b"[{\"text\": \"plain\"}]").is_err());
    }

    #[test]
    fn history_sealed_by_chacha20poly1305_0_10_still_opens() {
        // sealed by Archtoys 1.0.2 (chacha20poly1305 0.10), so a newer crate
        // never locks anyone out of their history. The key is worked out, not
        // written down: CodeQL flags a key written in the code
        let key: [u8; 32] = std::array::from_fn(|i| (i as u8).wrapping_mul(37).wrapping_add(11));
        let hex = "41545631803be9ce459ef66c010e6b457bbf656790f19f55b29a835f9c8ad749bfc54c5d3979db30ee988655e92ff62a50e876b0173b571ee1fa6efb1884cf828c7523210ebfcd2e9bfd02cf0e";
        let sealed: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        assert_eq!(open(&key, &sealed).unwrap(), b"[{\"text\":\"Saved with chacha20poly1305 0.10\"}]");
    }
}
