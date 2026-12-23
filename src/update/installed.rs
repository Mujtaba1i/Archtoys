//! How this copy was installed, for the updater and the issue report: the package
//! manager is asked who owns the running file, never a guess from the path.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq)]
pub enum Installed {
    /// From the AUR, built from source (`archtoys`, or another name like `archtoys-git`)
    Aur(String),
    /// From the AUR, the ready-made build (`archtoys-bin`)
    AurBin,
    /// An RPM from COPR (Fedora, and openSUSE since v1.2.0: see `on_suse`)
    Rpm,
    /// The .deb from the release page
    Deb,
    /// The .deb from the APT repository: apt updates it
    Apt,
    /// The AppImage: the file to replace when updating
    AppImage(PathBuf),
    Flatpak,
    /// The tarball, or built from source by hand
    Other,
}

impl Installed {
    /// For the issue report: "AUR (archtoys-bin)", ".deb", ...
    pub fn label(&self) -> String {
        match self {
            Installed::Aur(name) => format!("AUR ({name})"),
            Installed::AurBin => "AUR (archtoys-bin)".into(),
            Installed::Rpm if on_suse() => "RPM (openSUSE COPR)".into(),
            Installed::Rpm => "RPM (Fedora COPR)".into(),
            Installed::Deb => ".deb".into(),
            Installed::Apt => "APT repository".into(),
            Installed::AppImage(_) => "AppImage".into(),
            Installed::Flatpak => "Flatpak".into(),
            Installed::Other => "tarball or built from source".into(),
        }
    }
}

/// Found once (each package manager is asked at most once per start).
pub fn installed() -> &'static Installed {
    static FOUND: OnceLock<Installed> = OnceLock::new();
    FOUND.get_or_init(detect)
}

/// openSUSE Tumbleweed or Leap (v1.2.0): an RPM there updates with zypper,
/// not dnf. Read from /etc/os-release the way Text Extractor's installer reads it.
pub fn on_suse() -> bool {
    static SUSE: OnceLock<bool> = OnceLock::new();
    *SUSE.get_or_init(|| matches!(crate::ocr::install::detect(), crate::ocr::install::Distro::Suse(_)))
}

fn detect() -> Installed {
    if let Some(file) = std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()) {
        return Installed::AppImage(PathBuf::from(file));
    }
    if std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists() {
        return Installed::Flatpak;
    }
    let Ok(exe) = std::env::current_exe().and_then(|p| p.canonicalize()) else { return Installed::Other };
    let exe = exe.to_string_lossy().into_owned();
    // a missing package manager, or one that doesn't own the file, fails: try the next
    if let Some(name) = ask("pacman", &["-Qqo", &exe]) {
        return from_pacman(&name);
    }
    if ask("rpm", &["-qf", "--qf", "%{NAME}", &exe]).is_some_and(|n| n.starts_with("archtoys")) {
        return Installed::Rpm;
    }
    if ask("dpkg", &["-S", &exe]).is_some_and(|out| from_dpkg(&out)) {
        return if apt_repo_added() { Installed::Apt } else { Installed::Deb };
    }
    Installed::Other
}

fn ask(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).env("LC_ALL", "C").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !text.is_empty()).then_some(text)
}

/// `pacman -Qqo` prints the owning package's name.
fn from_pacman(name: &str) -> Installed {
    match name.lines().next().unwrap_or("").trim() {
        "archtoys-bin" => Installed::AurBin,
        n if n.starts_with("archtoys") => Installed::Aur(n.to_string()),
        _ => Installed::Other,
    }
}

pub const APT_REPO: &str = "mujtaba1i.github.io/archtoys-apt";

/// Is the APT repository in apt's sources (one-line or deb822 files)?
fn apt_repo_added() -> bool {
    let mut files = vec![PathBuf::from("/etc/apt/sources.list")];
    if let Ok(dir) = std::fs::read_dir("/etc/apt/sources.list.d") {
        files.extend(dir.flatten().map(|e| e.path()));
    }
    files.iter().any(|f| std::fs::read_to_string(f).is_ok_and(|text| lists_repo(&text)))
}

/// A sources file that uses the repository (not in a comment).
fn lists_repo(text: &str) -> bool {
    text.lines().map(str::trim).any(|l| !l.starts_with('#') && l.to_ascii_lowercase().contains(APT_REPO))
}

/// `dpkg -S` prints "archtoys: /usr/bin/archtoys".
fn from_dpkg(out: &str) -> bool {
    out.lines().any(|line| line.split(':').next().is_some_and(|pkg| pkg.trim() == "archtoys"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacman_names_the_aur_package() {
        assert_eq!(from_pacman("archtoys\n"), Installed::Aur("archtoys".into()));
        assert_eq!(from_pacman("archtoys-bin"), Installed::AurBin);
        assert_eq!(from_pacman("archtoys-git"), Installed::Aur("archtoys-git".into()));
        assert_eq!(from_pacman("something-else"), Installed::Other);
        assert_eq!(from_pacman(""), Installed::Other);
    }

    #[test]
    fn dpkg_owner_must_be_archtoys() {
        assert!(from_dpkg("archtoys: /usr/bin/archtoys"));
        assert!(!from_dpkg("archtoys-other: /usr/bin/archtoys"));
        assert!(!from_dpkg("dpkg-query: no path found matching pattern /home/me/archtoys"));
    }

    #[test]
    fn the_apt_repository_is_found_in_either_sources_format() {
        assert!(lists_repo("deb [signed-by=/usr/share/keyrings/archtoys.gpg] https://mujtaba1i.github.io/archtoys-apt stable main\n"));
        assert!(lists_repo("Types: deb\nURIs: https://Mujtaba1i.github.io/archtoys-apt\nSuites: stable\n"));
        assert!(!lists_repo("# deb https://mujtaba1i.github.io/archtoys-apt stable main"));
        assert!(!lists_repo("deb http://archive.ubuntu.com/ubuntu noble main"));
    }

    #[test]
    fn labels_say_which_package() {
        assert_eq!(Installed::Aur("archtoys".into()).label(), "AUR (archtoys)");
        assert_eq!(Installed::AurBin.label(), "AUR (archtoys-bin)");
        assert_eq!(Installed::Deb.label(), ".deb");
        assert_eq!(Installed::Other.label(), "tarball or built from source");
    }
}

#[cfg(test)]
mod hunt_tests {
    #[test]
    fn package_queries_survive_garbage() {
        for t in crate::hunt::texts() {
            let _ = (super::lists_repo(&t), super::from_dpkg(&t));
        }
    }
}
