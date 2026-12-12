//! X11 hotkeys (v1.0.2), in place of the global-hotkey crate. It looked for
//! key presses and for new hotkeys every 50 ms: 20 wakeups a second while
//! idle, and a press could wait 50 ms to be seen. Here one thread waits on
//! the X server until a key comes, and keys are grabbed straight from the
//! thread that asks (x11rb's connection can be shared between threads).

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, GrabMode, ModMask, Window};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

const SHIFT: u16 = 1;
const CONTROL: u16 = 4;
const ALT: u16 = 8;
const SUPER: u16 = 64;
/// CapsLock (2) and NumLock (16), on or off: the hotkey works either way
const LOCKS: [u16; 4] = [0, 2, 16, 2 | 16];

/// The modifiers and the key (an X keysym), from text like "Ctrl+Super+C".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HotKey {
    mods: u16,
    keysym: u32,
}

impl HotKey {
    /// One number per hotkey: two shortcuts with the same keys have the same.
    pub fn id(&self) -> u32 {
        (u32::from(self.mods) << 24) | (self.keysym & 0x00ff_ffff)
    }
}

impl FromStr for HotKey {
    type Err = String;

    /// "Ctrl+Super+C", any case; also global-hotkey's names ("KeyC",
    /// "Digit1", "ArrowUp"), so the texts saved before v1.0.2 still work.
    fn from_str(text: &str) -> Result<Self, String> {
        let (mut mods, mut keysym) = (0, None);
        for token in text.split('+').map(str::trim) {
            match token.to_ascii_uppercase().as_str() {
                "" => return Err("an empty key".into()),
                "CTRL" | "CONTROL" => mods |= CONTROL,
                "SHIFT" => mods |= SHIFT,
                "ALT" | "OPTION" => mods |= ALT,
                "SUPER" | "META" | "CMD" | "COMMAND" | "WIN" | "WINDOWS" => mods |= SUPER,
                _ if keysym.is_some() => return Err(format!("two keys in `{text}`")),
                _ => keysym = Some(keysym_of(token).ok_or_else(|| format!("no key called `{token}`"))?),
            }
        }
        keysym.map(|keysym| HotKey { mods, keysym }).ok_or_else(|| "no key, only modifiers".into())
    }
}

/// A key's X keysym (X11/keysymdef.h): letters as lowercase, as X lists them.
fn keysym_of(token: &str) -> Option<u32> {
    let up = token.to_ascii_uppercase();
    let one = |rest: &str| rest.len() == 1;
    let name = up.strip_prefix("KEY").filter(|r| one(r)).or_else(|| up.strip_prefix("DIGIT").filter(|r| one(r))).unwrap_or(&up);
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphabetic() {
            return Some(u32::from(c.to_ascii_lowercase()));
        }
        if c.is_ascii_digit() || "`\\[],=-.';/".contains(c) {
            return Some(u32::from(c));
        }
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)) {
        return Some(0xffbe + n - 1);
    }
    Some(match name {
        "ESCAPE" | "ESC" => 0xff1b,
        "ENTER" | "RETURN" => 0xff0d,
        "TAB" => 0xff09,
        "SPACE" => 0x20,
        "BACKSPACE" => 0xff08,
        "DELETE" | "DEL" => 0xffff,
        "INSERT" => 0xff63,
        "HOME" => 0xff50,
        "END" => 0xff57,
        "PAGEUP" => 0xff55,
        "PAGEDOWN" => 0xff56,
        "ARROWUP" | "UP" => 0xff52,
        "ARROWDOWN" | "DOWN" => 0xff54,
        "ARROWLEFT" | "LEFT" => 0xff51,
        "ARROWRIGHT" | "RIGHT" => 0xff53,
        "BACKQUOTE" => 0x60,
        "BACKSLASH" => 0x5c,
        "BRACKETLEFT" => 0x5b,
        "BRACKETRIGHT" => 0x5d,
        "COMMA" => 0x2c,
        "EQUAL" => 0x3d,
        "MINUS" => 0x2d,
        "PERIOD" => 0x2e,
        "QUOTE" => 0x27,
        "SEMICOLON" => 0x3b,
        "SLASH" => 0x2f,
        _ => return None,
    })
}

/// The hotkeys taken from the X server, by (keycode, modifiers): their ids.
type Grabbed = Arc<Mutex<HashMap<(u8, u16), u32>>>;

pub struct Manager {
    conn: Arc<RustConnection>,
    root: Window,
    grabbed: Grabbed,
}

impl Manager {
    /// Connects, and starts the thread that waits for the keys: the id of
    /// each hotkey pressed comes out of the receiver.
    pub fn new() -> Result<(Self, Receiver<u32>), String> {
        let (conn, screen) = x11rb::connect(None).map_err(|e| e.to_string())?;
        let root = conn.setup().roots.get(screen).ok_or("no screen")?.root;
        let conn = Arc::new(conn);
        let grabbed: Grabbed = Arc::default();
        let (tx, rx) = channel();
        let (c, g) = (conn.clone(), grabbed.clone());
        std::thread::Builder::new().name("hotkeys-x11".into()).spawn(move || listen(&c, &g, &tx)).map_err(|e| e.to_string())?;
        Ok((Manager { conn, root, grabbed }, rx))
    }

    pub fn register(&self, key: HotKey) -> Result<(), String> {
        let code = self.keycode(key.keysym).ok_or("this keyboard has no such key")?;
        for (i, lock) in LOCKS.iter().enumerate() {
            let taken = self
                .conn
                .grab_key(false, self.root, ModMask::from(key.mods | lock), code, GrabMode::ASYNC, GrabMode::ASYNC)
                .map_err(|e| e.to_string())?
                .check();
            if let Err(err) = taken {
                for undo in &LOCKS[..i] {
                    let _ = self.conn.ungrab_key(code, self.root, ModMask::from(key.mods | undo));
                }
                let _ = self.conn.flush();
                return Err(format!("another app has it ({err:?})"));
            }
        }
        self.grabbed.lock().unwrap_or_else(|e| e.into_inner()).insert((code, key.mods), key.id());
        Ok(())
    }

    pub fn unregister(&self, key: HotKey) -> Result<(), String> {
        let code = self.keycode(key.keysym).ok_or("this keyboard has no such key")?;
        for lock in LOCKS {
            self.conn.ungrab_key(code, self.root, ModMask::from(key.mods | lock)).map_err(|e| e.to_string())?;
        }
        self.conn.flush().map_err(|e| e.to_string())?;
        self.grabbed.lock().unwrap_or_else(|e| e.into_inner()).remove(&(code, key.mods));
        Ok(())
    }

    /// All of them, or none (the first one another app has is the error).
    pub fn register_all(&self, keys: &[HotKey]) -> Result<(), String> {
        for (i, key) in keys.iter().enumerate() {
            if let Err(err) = self.register(*key) {
                for done in &keys[..i] {
                    let _ = self.unregister(*done);
                }
                return Err(err);
            }
        }
        Ok(())
    }

    /// The keyboard's key that types `keysym` (in any of its columns).
    fn keycode(&self, keysym: u32) -> Option<u8> {
        let (min, max) = (self.conn.setup().min_keycode, self.conn.setup().max_keycode);
        let map = self.conn.get_keyboard_mapping(min, max - min + 1).ok()?.reply().ok()?;
        let per = usize::from(map.keysyms_per_keycode).max(1);
        let index = map.keysyms.chunks(per).position(|syms| syms.contains(&keysym))?;
        min.checked_add(u8::try_from(index).ok()?)
    }
}

/// Waits for the hotkeys (no timer: the thread sleeps until one comes).
fn listen(conn: &RustConnection, grabbed: &Grabbed, tx: &Sender<u32>) {
    // X repeats a held key as a release and a press at the same moment: not a new press
    let mut released: HashMap<u8, u32> = HashMap::new();
    loop {
        match conn.wait_for_event() {
            Ok(Event::KeyPress(e)) => {
                if released.get(&e.detail) == Some(&e.time) {
                    continue;
                }
                let mods = u16::from(e.state) & (CONTROL | SHIFT | ALT | SUPER);
                let id = grabbed.lock().unwrap_or_else(|e| e.into_inner()).get(&(e.detail, mods)).copied();
                if let Some(id) = id {
                    if tx.send(id).is_err() {
                        return;
                    }
                }
            }
            Ok(Event::KeyRelease(e)) => {
                released.insert(e.detail, e.time);
            }
            Ok(_) => {}
            Err(err) => return eprintln!("hotkey: the X server connection ended ({err})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_texts_read_as_before() {
        let key = |t: &str| t.parse::<HotKey>().unwrap();
        assert_eq!(key("Ctrl+Super+C"), HotKey { mods: CONTROL | SUPER, keysym: u32::from(b'c') });
        // any case, and global-hotkey's names (texts saved before v1.0.2)
        assert_eq!(key("ctrl+super+c"), key("Ctrl+Super+KeyC"));
        assert_eq!(key("Alt+Shift+F5"), HotKey { mods: ALT | SHIFT, keysym: 0xffc2 });
        assert_eq!(key("Ctrl+Digit1"), key("Ctrl+1"));
        assert_eq!(key("Ctrl+/"), key("Ctrl+Slash"));
        assert_eq!(key("Super+PageUp").keysym, 0xff55);
        assert!("Ctrl+Shift".parse::<HotKey>().is_err() && "Ctrl+C+D".parse::<HotKey>().is_err());
        assert!("Ctrl+Nope".parse::<HotKey>().is_err() && "".parse::<HotKey>().is_err() && "Ctrl++".parse::<HotKey>().is_err());
        assert_ne!(key("Ctrl+Super+C").id(), key("Ctrl+Super+T").id());
        assert_ne!(key("Ctrl+C").id(), key("Shift+C").id());
    }
}
