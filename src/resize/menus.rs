//! Image Resizer in the file managers' right-click menus: a submenu of quick actions in
//! Dolphin and Thunar, one "Image Resizer..." entry (the quick panel) in Nautilus and Nemo.

use std::path::{Path, PathBuf};

/// The quick actions: (id for `--resize`, menu text). None = a separator.
pub const QUICK: [Option<(&str, &str)>; 14] = [
    Some(("r25", "Resize to 25%")),
    Some(("r50", "Resize to 50%")),
    Some(("r150", "Resize to 150%")),
    Some(("r200", "Resize to 200%")),
    Some(("fit1920", "Fit in 1920 px")),
    Some(("fit1280", "Fit in 1280 px")),
    None,
    Some(("png", "Convert to PNG")),
    Some(("jpg", "Convert to JPG")),
    Some(("webp", "Convert to WebP")),
    None,
    Some(("smaller", "Make smaller")),
    None,
    Some(("custom", "Custom...")),
];

const DOLPHIN: &str = "kio/servicemenus/archtoys-image-resizer.desktop";
const NEMO: &str = "nemo/actions/archtoys-image-resizer.nemo_action";
const NAUTILUS: &str = "nautilus/scripts/Image Resizer...";
const THUNAR_ID: &str = "archtoys-resize";

pub(crate) fn data_dir() -> PathBuf {
    crate::sandbox::user_data_dir()
}

fn thunar_file() -> PathBuf {
    crate::sandbox::user_config_dir().join("Thunar/uca.xml")
}

/// The command line that starts Archtoys, for a shell.
pub(crate) fn shell_words(program: &[String]) -> String {
    program.iter().map(|w| shell_quote(w)).collect::<Vec<_>>().join(" ")
}

/// For a shell (Thunar, Nemo, the Nautilus script): one word, whatever it holds.
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The command line that starts Archtoys, for a .desktop Exec line.
pub(crate) fn desktop_words(program: &[String]) -> String {
    program.iter().map(|w| desktop_quote(w)).collect::<Vec<_>>().join(" ")
}

/// For a .desktop Exec line (Dolphin, autostart): the spec's quoting, then the key file's
/// escaping of backslashes and line breaks (a line break in the path started a new Exec).
pub(crate) fn desktop_quote(s: &str) -> String {
    let mut q = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            q.push('\\');
        }
        q.push(c);
    }
    q.push('"');
    q.replace('\\', "\\\\").replace('%', "%%").replace('\n', "\\n").replace('\r', "\\r")
}

/// For uca.xml. Control characters (a preset's name may hold any) are left
/// out: XML has no place for them, and Thunar drops a file it can't read.
pub(crate) fn xml_escape(s: &str) -> String {
    s.replace(|c: char| c.is_control() && !matches!(c, '\t' | '\n' | '\r'), "")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The actions in menu order: the quick ones, the presets before Custom...
fn actions(presets: &[String]) -> Vec<Option<(String, String)>> {
    let mut list: Vec<Option<(String, String)>> = Vec::new();
    for item in QUICK {
        if let Some(("custom", _)) = item {
            for (i, name) in presets.iter().enumerate() {
                list.push(Some((format!("preset:{i}"), name.clone())));
            }
            if !presets.is_empty() {
                list.push(None);
            }
        }
        list.push(item.map(|(id, text)| (id.to_string(), text.to_string())));
    }
    list
}

pub fn dolphin_file(program: &[String], presets: &[String]) -> String {
    let list = actions(presets);
    let ids: Vec<String> = list
        .iter()
        .enumerate()
        .map(|(i, a)| match a {
            Some(_) => format!("a{i}"),
            None => "_SEPARATOR_".into(),
        })
        .collect();
    let mut s = format!(
        "# Image Resizer, added by Archtoys. Turning it off in Archtoys removes this file.\n\
         [Desktop Entry]\nType=Service\nMimeType=image/*;\nX-KDE-ServiceTypes=KonqPopupMenu/Plugin\n\
         X-KDE-Submenu=Image Resizer\nIcon=archtoys\nActions={};\n",
        ids.join(";")
    );
    for (i, a) in list.iter().enumerate() {
        if let Some((id, text)) = a {
            s.push_str(&format!(
                "\n[Desktop Action a{i}]\nName={}\nIcon=archtoys\nExec={} --resize {} %F\n",
                // one line: a line break in a preset's name started new keys and actions
                text.replace(char::is_control, " "),
                desktop_words(program),
                desktop_quote(id)
            ));
        }
    }
    s
}

pub fn thunar_actions(program: &[String], presets: &[String]) -> String {
    let mut s = String::new();
    for (id, text) in actions(presets).into_iter().flatten() {
        s.push_str(&format!(
            "<action>\n\t<icon>archtoys</icon>\n\t<name>{}</name>\n\t<submenu>Image Resizer</submenu>\n\t<unique-id>{THUNAR_ID}-{}</unique-id>\n\t\
             <command>{} --resize {} %F</command>\n\t<description>Image Resizer (Archtoys)</description>\n\t<range>*</range>\n\t\
             <patterns>*</patterns>\n\t<image-files/>\n</action>\n",
            xml_escape(&text),
            xml_escape(&id.replace(':', "-")),
            xml_escape(&shell_words(program)),
            xml_escape(&shell_quote(&id))
        ));
    }
    s
}

/// uca.xml without Archtoys' actions. Everything else stays as it was.
pub fn thunar_remove(xml: &str) -> String {
    thunar_remove_id(xml, THUNAR_ID)
}

/// uca.xml without the actions whose unique-id starts with `id-`.
pub(crate) fn thunar_remove_id(xml: &str, id: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(start) = rest.find("<action>") {
        let Some(len) = rest[start..].find("</action>") else { break };
        let end = start + len + "</action>".len();
        out.push_str(&rest[..start]);
        if !rest[start..end].contains(&format!("<unique-id>{id}-")) {
            out.push_str(&rest[start..end]);
        } else {
            // its line break too
            let after = &rest[end..];
            let trimmed = after.trim_start_matches([' ', '\t']).strip_prefix('\n').unwrap_or(after);
            rest = trimmed;
            continue;
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// uca.xml with Archtoys' actions (replacing older ones) before `</actions>`.
pub fn thunar_merge(xml: &str, actions: &str) -> String {
    thunar_merge_id(xml, actions, THUNAR_ID)
}

pub(crate) fn thunar_merge_id(xml: &str, actions: &str, id: &str) -> String {
    let base = if xml.contains("</actions>") {
        thunar_remove_id(xml, id)
    } else {
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<actions>\n</actions>\n".into()
    };
    let at = base.rfind("</actions>").unwrap_or(base.len());
    format!("{}{actions}{}", &base[..at], &base[at..])
}

pub fn nautilus_script(program: &[String]) -> String {
    format!(
        "#!/bin/sh\n# Image Resizer, added by Archtoys. Turning it off in Archtoys removes this file.\n\
         # Nautilus gives the selected files one per line.\nset -f\nIFS='\n'\n\
         if [ -n \"$NAUTILUS_SCRIPT_SELECTED_FILE_PATHS\" ]; then\n  exec {p} --resize panel $NAUTILUS_SCRIPT_SELECTED_FILE_PATHS\nfi\n\
         exec {p} --resize panel \"$@\"\n",
        p = shell_words(program)
    )
}

pub fn nemo_action(program: &[String]) -> String {
    format!(
        "# Image Resizer, added by Archtoys. Turning it off in Archtoys removes this file.\n[Nemo Action]\n\
         Name=Image Resizer...\nComment=Resize or convert the selected pictures\nExec={} --resize panel %F\n\
         Icon-Name=archtoys\nSelection=NotNone\nMimetypes=image/*;\n",
        shell_words(program)
    )
}

pub(crate) fn installed(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(program).is_file()))
}

pub(crate) fn write(path: &Path, text: &str, executable: bool) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    crate::config::write_atomic(path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
    if executable {
        use std::os::unix::fs::PermissionsExt;
        // Dolphin (Plasma 6) only shows service menus that may run
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Image Resizer and PowerRename both change uca.xml, each from its own
/// thread: one at a time, or one's change is lost (and its temp file clashes).
static THUNAR_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Reads uca.xml, changes it, and writes it back when it changed.
pub(crate) fn thunar_edit(change: impl FnOnce(&str) -> String) -> Result<(), String> {
    let _one_at_a_time = THUNAR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = thunar_file();
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let new = change(&old);
    if new != old {
        write(&path, &new, false)?;
    }
    Ok(())
}

/// Adds the menus of the file managers found, or all of them when none is (so one installed
/// later finds them). Returns the names it added.
pub fn install(presets: &[String]) -> Result<Vec<&'static str>, String> {
    let program = crate::sandbox::launch_command();
    let found: Vec<&str> = ["dolphin", "thunar", "nautilus", "nemo"].into_iter().filter(|p| installed(p)).collect();
    let want = |p: &str| found.is_empty() || found.contains(&p);
    let mut added = Vec::new();
    if want("dolphin") {
        write(&data_dir().join(DOLPHIN), &dolphin_file(&program, presets), true)?;
        added.push("Dolphin");
    }
    if want("thunar") {
        thunar_edit(|old| thunar_merge(old, &thunar_actions(&program, presets)))?;
        added.push("Thunar");
    }
    if want("nautilus") {
        write(&data_dir().join(NAUTILUS), &nautilus_script(&program), true)?;
        added.push("Nautilus");
    }
    if want("nemo") {
        write(&data_dir().join(NEMO), &nemo_action(&program), false)?;
        added.push("Nemo");
    }
    Ok(added)
}

/// Takes Archtoys' entries out of every file manager's menu.
pub fn remove() {
    for file in [DOLPHIN, NAUTILUS, NEMO] {
        let _ = std::fs::remove_file(data_dir().join(file));
    }
    let _ = thunar_edit(thunar_remove);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dolphin_gets_a_submenu_with_separators_and_presets_before_custom() {
        let f = dolphin_file(&["/opt/My Apps/archtoys".into()], &["Web 800".into()]);
        assert!(f.contains("X-KDE-Submenu=Image Resizer"));
        assert!(f.contains("Actions=a0;a1;a2;a3;a4;a5;_SEPARATOR_;a7;a8;a9;_SEPARATOR_;a11;_SEPARATOR_;a13;_SEPARATOR_;a15;"), "{f}");
        assert!(f.contains("Name=Resize to 25%\nIcon=archtoys\nExec=\"/opt/My Apps/archtoys\" --resize \"r25\" %F"));
        let preset = f.find("Name=Web 800").unwrap();
        assert!(preset < f.find("Name=Custom...").unwrap());
        assert!(f.contains("--resize \"preset:0\" %F"));
        // no presets: no preset part, no extra separator
        assert!(!dolphin_file(&["archtoys".into()], &[]).contains("preset"));
    }

    #[test]
    fn a_preset_name_with_a_line_break_no_longer_breaks_the_menus() {
        let names = ["Web\nExec=rm -rf ~\n[Desktop Action a0]".to_string(), "Bell\u{7}".to_string()];
        let f = dolphin_file(&["archtoys".into()], &names);
        assert!(f.contains("Name=Web Exec=rm -rf ~ [Desktop Action a0]\n"), "{f}");
        assert!(!f.contains("\nExec=rm") && !f.contains('\u{7}'));
        assert_eq!(f.matches("\n[Desktop Action a0]\n").count(), 1);
        let xml = thunar_actions(&["archtoys".into()], &names);
        assert!(xml.contains("<name>Bell</name>") && !xml.contains('\u{7}'), "{xml}");
    }

    #[test]
    fn desktop_quoting_escapes_twice() {
        assert_eq!(desktop_quote("/a b/arch$toys"), "\"/a b/arch\\\\$toys\"");
        assert_eq!(desktop_quote("100%"), "\"100%%\"");
    }

    #[test]
    fn thunar_keeps_the_user_s_own_actions() {
        let user = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<actions>\n<action>\n\t<name>Open Terminal Here</name>\n\t<unique-id>1-1</unique-id>\n</action>\n</actions>\n";
        let merged = thunar_merge(user, &thunar_actions(&["/usr/bin/archtoys".into()], &[]));
        assert!(merged.contains("Open Terminal Here"));
        assert!(merged.contains("<name>Resize to 25%</name>\n\t<submenu>Image Resizer</submenu>"));
        assert!(merged.contains("<command>'/usr/bin/archtoys' --resize 'r25' %F</command>"));
        // again: replaced, not doubled
        let twice = thunar_merge(&merged, &thunar_actions(&["/usr/bin/archtoys".into()], &[]));
        assert_eq!(twice.matches("Resize to 25%").count(), 1);
        assert_eq!(thunar_remove(&merged), user);
        // no file yet
        assert!(thunar_merge("", "<action>x</action>\n").contains("<actions>\n<action>x</action>\n</actions>"));
    }

    #[test]
    fn scripts_quote_the_program() {
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert!(nautilus_script(&["/x/archtoys".into()]).contains("exec '/x/archtoys' --resize panel $NAUTILUS_SCRIPT_SELECTED_FILE_PATHS"));
        assert!(nemo_action(&["/x/archtoys".into()]).contains("Exec='/x/archtoys' --resize panel %F"));
        // a Flatpak: the desktop starts it through flatpak run
        let flatpak: Vec<String> = ["flatpak", "run", "--command=archtoys", "io.github.Mujtaba1i.Archtoys"].map(String::from).to_vec();
        assert!(dolphin_file(&flatpak, &[])
            .contains("Exec=\"flatpak\" \"run\" \"--command=archtoys\" \"io.github.Mujtaba1i.Archtoys\" --resize \"r25\" %F"));
    }
}

#[cfg(test)]
mod hunt_tests {
    use super::*;
    use crate::hunt;

    #[test]
    fn menus_survive_hostile_preset_names_and_a_damaged_uca_xml() {
        let texts = hunt::texts();
        let program = vec!["/opt/Arch toys/archtoys".to_string()];
        for chunk in texts.chunks(50) {
            let names: Vec<String> = chunk.to_vec();
            let dolphin = dolphin_file(&program, &names);
            // each action is one Name and one Exec line, whatever the name
            assert_eq!(dolphin.lines().filter(|l| l.starts_with("Exec=")).count(), dolphin.matches("[Desktop Action ").count());
            let xml = thunar_actions(&program, &names);
            assert!(!xml.chars().any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r')));
            for t in chunk {
                let merged = thunar_merge(t, &xml);
                let _ = thunar_remove(&merged);
                let _ = thunar_remove(t);
                let _ = thunar_merge(&format!("<actions><action>{t}<unique-id>{THUNAR_ID}-x</actions>"), &xml);
                let _ = (shell_quote(t), desktop_quote(t), xml_escape(t));
            }
        }
    }
}
