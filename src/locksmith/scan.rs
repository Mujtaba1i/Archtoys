//! Which of your programs use the selected files and folders: their open files, their working
//! folder, the program file itself and the files they loaded (/proc, as lsof and fuser read it).
//! Other users' and the system's programs can't be read without admin rights: they're left out.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// How a program uses something in the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Use {
    Open,
    Folder,
    Runs,
    Loaded,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Holder {
    pub pid: i32,
    /// when it started (clock ticks after boot): a PID used again later is another program
    pub started: u64,
    pub name: String,
    /// what it uses, each once, in /proc's order
    pub uses: Vec<(PathBuf, Use)>,
    /// your desktop runs on it (or it started Archtoys): never ended, see `kept`
    pub kept: bool,
}

/// Programs your desktop runs on. They run as you, so the system lets you end them, but that
/// ends or breaks your session (or sound, or the screen). Also prefixes: "gnome-session" covers
/// gnome-session-binary. Better one kept too many than a crashed desktop.
const DESKTOP: &[&str] = &[
    "systemd",
    "dbus-daemon",
    "dbus-broker",
    "pipewire",
    "wireplumber",
    "pulseaudio",
    "gnome-shell",
    "gnome-session",
    "mutter",
    "gsd-",
    "gvfs",
    "at-spi",
    "xdg-desktop-",
    "xdg-document-",
    "xdg-permission-",
    "gnome-keyring",
    "polkit-",
    "plasmashell",
    "plasma_session",
    "startplasma",
    "ksmserver",
    "kwin",
    "kded",
    "kwalletd",
    "Xwayland",
    "Xorg",
    "xfce4-session",
    "xfce4-panel",
    "xfwm4",
    "xfdesktop",
    "xfsettingsd",
    "cinnamon",
    "muffin",
    "budgie-",
    "mate-session",
    "mate-panel",
    "marco",
    "lxqt-",
    "lxsession",
    "openbox",
    "sway",
    "Hyprland",
    "labwc",
    "wayfire",
    "river",
    "niri",
    "cosmic-",
    "weston",
    "sddm",
    "gdm",
    "lightdm",
    "login",
    "sshd",
];

/// Whether your desktop needs the program `comm` (its own name, 15 letters at most) or `exe`.
pub fn kept(comm: &str, exe: Option<&Path>) -> bool {
    let file = exe.and_then(|e| e.file_name()).map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    [comm, file.as_str()].iter().any(|n| {
        !n.is_empty()
            && DESKTOP.iter().any(|d| {
                n.starts_with(d) && (d.ends_with(['-', '_']) || n.len() == d.len() || !n[d.len()..].starts_with(char::is_alphabetic))
            })
    })
}

/// The programs that started `pid`, up to the first: ending one could end Archtoys' own session.
fn ancestors(pid: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let mut at = pid;
    while let Some(parent) = std::fs::read_to_string(format!("/proc/{at}/stat"))
        .ok()
        .and_then(|s| s.rfind(')').and_then(|i| s[i + 1..].split_whitespace().nth(1)?.parse::<i32>().ok()))
    {
        if parent <= 1 || out.contains(&parent) {
            break;
        }
        out.push(parent);
        at = parent;
    }
    out
}

#[derive(Debug, Default)]
pub struct Scan {
    pub holders: Vec<Holder>,
    /// your programs that were looked at
    pub checked: usize,
}

/// Whether `path` is one of `targets` or inside one (whole names: /a/b is not inside /a/bc).
pub fn inside(path: &Path, targets: &[PathBuf]) -> bool {
    targets.iter().any(|t| path.starts_with(t))
}

/// The paths as /proc shows them: through symlinks (Silverblue's /home is /var/home) and
/// from a relative path. One that's gone stays as it was.
pub fn real(targets: &[PathBuf]) -> Vec<PathBuf> {
    targets.iter().map(|t| std::fs::canonicalize(t).unwrap_or_else(|_| t.clone())).collect()
}

/// A /proc link's path. A deleted file reads "/x (deleted)": it's gone from the folder already.
fn link(path: &Path) -> Option<PathBuf> {
    let p = std::fs::read_link(path).ok()?;
    let s = p.to_string_lossy();
    (s.starts_with('/') && !s.ends_with(" (deleted)")).then_some(p)
}

/// The paths in /proc/PID/maps: the files a program loaded (libraries, mapped files).
pub fn mapped(maps: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for line in maps.lines() {
        // address perms offset dev inode path: the path is the rest after 5 fields (may hold spaces)
        let mut rest = line;
        for _ in 0..5 {
            rest = rest.trim_start();
            rest = rest.find(' ').map_or("", |i| &rest[i..]);
        }
        let path = rest.trim_start();
        if path.starts_with('/') && !path.ends_with(" (deleted)") && out.last().is_none_or(|l| l.as_os_str() != path) {
            out.push(PathBuf::from(path));
        }
    }
    out
}

/// The start time in /proc/PID/stat (field 22, after the name in brackets, which may hold anything).
pub fn start_time(stat: &str) -> Option<u64> {
    let after = &stat[stat.rfind(')')? + 1..];
    after.split_whitespace().nth(19)?.parse().ok()
}

/// A zombie has ended: only its parent hasn't noticed yet.
fn ended(stat: &str) -> bool {
    stat.rfind(')').and_then(|i| stat[i + 1..].split_whitespace().next()) == Some("Z")
}

/// Whether the program `pid` that started at `started` still runs.
pub fn running(pid: i32, started: u64) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !ended(&stat) && start_time(&stat) == Some(started))
}

/// Looks through every program Archtoys may read, `skip` aside (Archtoys itself).
pub fn scan(targets: &[PathBuf], skip: i32, names: &Names) -> Scan {
    let mut out = Scan::default();
    let Ok(dir) = std::fs::read_dir("/proc") else { return out };
    let family = ancestors(skip);
    for entry in dir.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else { continue };
        if pid == skip {
            continue;
        }
        let base = entry.path();
        // another user's: its open files can't be read
        let Ok(fds) = std::fs::read_dir(base.join("fd")) else { continue };
        let Ok(stat) = std::fs::read_to_string(base.join("stat")) else { continue };
        if ended(&stat) {
            continue;
        }
        out.checked += 1;
        let mut uses: Vec<(PathBuf, Use)> = Vec::new();
        let mut add = |p: PathBuf, u: Use| {
            if inside(&p, targets) && !uses.iter().any(|(q, _)| *q == p) {
                uses.push((p, u));
            }
        };
        for fd in fds.flatten() {
            if let Some(p) = link(&fd.path()) {
                add(p, Use::Open);
            }
        }
        if let Some(p) = link(&base.join("cwd")) {
            add(p, Use::Folder);
        }
        let exe = link(&base.join("exe"));
        if let Some(p) = exe.clone() {
            add(p, Use::Runs);
        }
        for p in mapped(&std::fs::read_to_string(base.join("maps")).unwrap_or_default()) {
            add(p, Use::Loaded);
        }
        if uses.is_empty() {
            continue;
        }
        let comm = std::fs::read_to_string(base.join("comm")).unwrap_or_default().trim().to_string();
        let kept = kept(&comm, exe.as_deref()) || family.contains(&pid);
        out.holders.push(Holder { pid, started: start_time(&stat).unwrap_or(0), name: names.name(exe.as_deref(), &comm), uses, kept });
    }
    out.holders.sort_by_key(|h| (h.name.to_lowercase(), h.pid));
    out
}

/// Programs' names as the app menu shows them ("VLC media player", not vlc), from the
/// .desktop files: the program in each Exec line, by its file name.
#[derive(Default)]
pub struct Names(HashMap<String, String>);

impl Names {
    pub fn load() -> Self {
        let mut dirs: Vec<PathBuf> = Vec::new();
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        dirs.push(std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share")));
        let system = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
        let system = if system.is_empty() { "/usr/local/share:/usr/share".to_string() } else { system };
        dirs.extend(system.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
        let mut names = Names::default();
        // the first found wins, as the user's own come first
        for dir in dirs {
            let Ok(list) = std::fs::read_dir(dir.join("applications")) else { continue };
            for f in list.flatten() {
                if f.path().extension().is_some_and(|e| e == "desktop") {
                    if let Some((program, name)) = std::fs::read_to_string(f.path()).ok().and_then(|t| desktop_name(&t)) {
                        names.0.entry(program).or_insert(name);
                    }
                }
            }
        }
        names
    }

    /// The app's name for the program file, else what the program calls itself. That name
    /// is cut at 15 letters ("dbus-run-sessio"): the program file's whole name then.
    pub fn name(&self, exe: Option<&Path>, comm: &str) -> String {
        let file = exe.and_then(|e| e.file_name()).map(|f| f.to_string_lossy().to_string());
        if let Some(name) = file.as_ref().and_then(|f| self.0.get(f)) {
            return name.clone();
        }
        match file {
            Some(f) if comm.chars().count() >= 15 && f.starts_with(comm) => f,
            _ if comm.is_empty() => "A program".into(),
            _ => comm.into(),
        }
    }
}

/// (the Exec line's program file name, Name) of a .desktop file's main entry.
pub fn desktop_name(text: &str) -> Option<(String, String)> {
    let (mut name, mut exec, mut main) = (None, None, false);
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            if main {
                break;
            }
            main = line == "[Desktop Entry]";
        } else if main {
            if let Some(v) = line.strip_prefix("Name=") {
                name = Some(v.trim().to_string());
            } else if let Some(v) = line.strip_prefix("Exec=") {
                exec = Some(v.trim().to_string());
            }
        }
    }
    let exec = exec?;
    // skip what only starts the program: env FOO=1 prog, flatpak run, sh -c
    let program =
        exec.split_whitespace().map(|w| w.trim_matches('"')).find(|w| !w.contains('=') && !["env", "/usr/bin/env"].contains(w))?;
    let file = Path::new(program).file_name()?.to_string_lossy().to_string();
    if ["flatpak", "sh", "bash", "snap"].contains(&file.as_str()) {
        return None;
    }
    Some((file, name?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn inside_means_the_item_or_under_it_by_whole_names() {
        let t = paths(&["/m/Holiday 2026", "/m/notes.txt"]);
        assert!(inside(Path::new("/m/Holiday 2026"), &t));
        assert!(inside(Path::new("/m/Holiday 2026/beach.mp4"), &t));
        assert!(inside(Path::new("/m/notes.txt"), &t));
        assert!(!inside(Path::new("/m/Holiday 2026 old/a.mp4"), &t));
        assert!(!inside(Path::new("/m"), &t));
    }

    #[test]
    fn maps_give_each_loaded_file_once_spaces_kept() {
        let maps = "55d0-55d1 r--p 00000000 08:02 1 /usr/bin/vlc\n\
                    55d1-55d2 r-xp 00001000 08:02 1 /usr/bin/vlc\n\
                    7f00-7f01 rw-p 00000000 00:00 0 \n\
                    7f01-7f02 r--s 00000000 08:11 9 /m/Holiday 2026/beach.mp4\n\
                    7f02-7f03 rw-p 00000000 00:00 0 [heap]\n\
                    7f03-7f04 r--p 00000000 08:02 4 /tmp/gone.so (deleted)\n";
        assert_eq!(mapped(maps), paths(&["/usr/bin/vlc", "/m/Holiday 2026/beach.mp4"]));
    }

    #[test]
    fn the_start_time_is_read_after_any_name() {
        let stat = "4182 (my) prog (x) S 1 4182 4182 0 -1 4194560 2 0 0 0 1 0 0 0 20 0 1 0 987654 1 2";
        assert_eq!(start_time(stat), Some(987654));
        assert!(!ended(stat));
        assert!(ended("12 (z) Z 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 5 0 0"));
        assert_eq!(start_time("garbage"), None);
    }

    #[test]
    fn desktop_files_name_the_program_they_start() {
        let vlc = "[Desktop Entry]\nName=VLC media player\nExec=/usr/bin/vlc --started-from-file %U\n\
                   [Desktop Action play]\nName=Play\nExec=vlc --play\n";
        assert_eq!(desktop_name(vlc), Some(("vlc".into(), "VLC media player".into())));
        let env = "[Desktop Entry]\nExec=env GDK_BACKEND=x11 \"gimp-2.10\" %U\nName=GIMP\n";
        assert_eq!(desktop_name(env), Some(("gimp-2.10".into(), "GIMP".into())));
        assert_eq!(desktop_name("[Desktop Entry]\nName=Foo\nExec=flatpak run org.foo\n"), None);
        assert_eq!(desktop_name("[Desktop Entry]\nName=Foo\n"), None);
        let names = Names([("vlc".to_string(), "VLC media player".to_string())].into());
        assert_eq!(names.name(Some(Path::new("/usr/bin/vlc")), "vlc"), "VLC media player");
        assert_eq!(names.name(Some(Path::new("/usr/bin/bash")), "bash"), "bash");
        assert_eq!(names.name(None, ""), "A program");
        // the kernel keeps 15 letters of a program's own name
        assert_eq!(names.name(Some(Path::new("/usr/bin/dbus-run-session")), "dbus-run-sessio"), "dbus-run-session");
        assert_eq!(names.name(Some(Path::new("/usr/bin/python3.11")), "myscript"), "myscript");
    }

    #[test]
    fn the_desktops_own_programs_are_kept() {
        for (comm, exe) in [
            ("gnome-shell", "/usr/bin/gnome-shell"),
            ("gnome-session-b", "/usr/libexec/gnome-session-binary"),
            ("kwin_wayland", "/usr/bin/kwin_wayland"),
            ("plasmashell", "/usr/bin/plasmashell"),
            ("pipewire-pulse", "/usr/bin/pipewire-pulse"),
            ("systemd", "/usr/lib/systemd/systemd"),
            ("xdg-desktop-por", "/usr/libexec/xdg-desktop-portal-gnome"),
            ("Xwayland", "/usr/bin/Xwayland"),
            ("", "/usr/bin/Hyprland"),
        ] {
            assert!(kept(comm, Some(Path::new(exe))), "{comm} {exe}");
        }
        for (comm, exe) in [
            ("bash", "/usr/bin/bash"),
            ("vlc", "/usr/bin/vlc"),
            ("riverbed", "/opt/riverbed"),
            ("logind-viewer", "/x/y"),
            ("python3", "/usr/bin/python3.12"),
        ] {
            assert!(!kept(comm, Some(Path::new(exe))), "{comm} {exe}");
        }
    }

    /// A real program holding a file open, working in a folder: found, and ended by its PID.
    #[test]
    fn a_program_using_a_file_and_a_folder_is_found() {
        let dir = std::env::temp_dir().join(format!("archtoys-locksmith-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("in use")).unwrap();
        let file = dir.join("in use/report.txt");
        std::fs::write(&file, "x").unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        let mut child = std::process::Command::new("sh")
            .arg("-c")
            .arg("exec 3<report.txt; read never")
            .current_dir(dir.join("in use"))
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        let found = |targets: &[PathBuf]| {
            (0..50).find_map(|_| {
                let s = scan(targets, std::process::id() as i32, &Names::default());
                let h = s.holders.into_iter().find(|h| h.pid == pid && h.uses.iter().any(|u| u.1 == Use::Open));
                if h.is_none() {
                    std::thread::sleep(std::time::Duration::from_millis(40));
                }
                h
            })
        };
        let h = found(&[dir.join("in use")]).expect("the shell is found");
        assert!(h.uses.contains(&(dir.join("in use/report.txt"), Use::Open)), "{:?}", h.uses);
        assert!(h.uses.contains(&(dir.join("in use"), Use::Folder)), "{:?}", h.uses);
        assert!(running(pid, h.started));
        assert!(!h.kept, "a plain shell can be ended");
        // the program that started Archtoys (here the test's own parent) is never ended
        assert!(ancestors(std::process::id() as i32).contains(&(std::os::unix::process::parent_id() as i32)));
        assert!(found(&[dir.join("in use/report.txt")]).is_some());
        // through a symlink to the folder, as a file manager may give it
        std::os::unix::fs::symlink(dir.join("in use"), dir.join("link")).unwrap();
        assert!(found(&real(&[dir.join("link")])).is_some());
        assert!(scan(&[dir.join("elsewhere")], 0, &Names::default()).holders.iter().all(|h| h.pid != pid));
        let _ = child.kill();
        let _ = child.wait();
        assert!(!running(pid, h.started));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
