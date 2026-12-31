//! File Locksmith's entry in the file managers' right-click menus (Dolphin, Thunar, Nemo, and a Nautilus script).

use crate::resize::menus::{
    data_dir, desktop_words, installed, shell_words, thunar_edit, thunar_merge_id, thunar_remove_id, write, xml_escape,
};

const DOLPHIN: &str = "kio/servicemenus/archtoys-file-locksmith.desktop";
const NEMO: &str = "nemo/actions/archtoys-file-locksmith.nemo_action";
const NAUTILUS: &str = "nautilus/scripts/File Locksmith";
const THUNAR_ID: &str = "archtoys-locksmith";
const NOTE: &str = "# File Locksmith, added by Archtoys. Turning it off in Archtoys removes this file.";

pub fn dolphin_file(program: &[String]) -> String {
    format!(
        "{NOTE}\n[Desktop Entry]\nType=Service\nMimeType=all/all;\n\
         X-KDE-ServiceTypes=KonqPopupMenu/Plugin\nIcon=archtoys\nActions=locksmith;\n\n\
         [Desktop Action locksmith]\nName=File Locksmith\nIcon=archtoys\nExec={} --locksmith %F\n",
        desktop_words(program)
    )
}

pub fn thunar_action(program: &[String]) -> String {
    format!(
        "<action>\n\t<icon>archtoys</icon>\n\t<name>File Locksmith</name>\n\t<submenu></submenu>\n\t\
         <unique-id>{THUNAR_ID}-1</unique-id>\n\t<command>{} --locksmith %F</command>\n\t\
         <description>See which programs are using it (Archtoys)</description>\n\t<range>*</range>\n\t<patterns>*</patterns>\n\t\
         <directories/>\n\t<audio-files/>\n\t<image-files/>\n\t<other-files/>\n\t<text-files/>\n\t<video-files/>\n</action>\n",
        xml_escape(&shell_words(program))
    )
}

pub fn nautilus_script(program: &[String]) -> String {
    format!(
        "#!/bin/sh\n{NOTE}\n# Nautilus gives the selected files one per line.\nset -f\nIFS='\n'\n\
         if [ -n \"$NAUTILUS_SCRIPT_SELECTED_FILE_PATHS\" ]; then\n  exec {p} --locksmith $NAUTILUS_SCRIPT_SELECTED_FILE_PATHS\nfi\n\
         exec {p} --locksmith \"$@\"\n",
        p = shell_words(program)
    )
}

pub fn nemo_action(program: &[String]) -> String {
    format!(
        "{NOTE}\n[Nemo Action]\nName=File Locksmith\nComment=See which programs are using the selected files and folders\n\
         Exec={} --locksmith %F\nIcon-Name=archtoys\nSelection=NotNone\nExtensions=any;dir;\n",
        shell_words(program)
    )
}

/// Installs in the file managers found, or in all of them when none is found.
pub fn install() -> Result<(), String> {
    let program = crate::sandbox::launch_command();
    let found: Vec<&str> = ["dolphin", "thunar", "nautilus", "nemo"].into_iter().filter(|p| installed(p)).collect();
    let want = |p: &str| found.is_empty() || found.contains(&p);
    if want("dolphin") {
        write(&data_dir().join(DOLPHIN), &dolphin_file(&program), true)?;
    }
    if want("thunar") {
        thunar_edit(|old| thunar_merge_id(old, &thunar_action(&program), THUNAR_ID))?;
    }
    if want("nautilus") {
        write(&data_dir().join(NAUTILUS), &nautilus_script(&program), true)?;
    }
    if want("nemo") {
        write(&data_dir().join(NEMO), &nemo_action(&program), false)?;
    }
    Ok(())
}

pub fn remove() {
    for file in [DOLPHIN, NAUTILUS, NEMO] {
        let _ = std::fs::remove_file(data_dir().join(file));
    }
    let _ = thunar_edit(|old| thunar_remove_id(old, THUNAR_ID));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_manager_gets_one_entry_and_thunar_keeps_the_others() {
        let p = vec!["/opt/My Apps/archtoys".to_string()];
        assert!(dolphin_file(&p).contains("Name=File Locksmith\nIcon=archtoys\nExec=\"/opt/My Apps/archtoys\" --locksmith %F"));
        assert!(dolphin_file(&p).contains("MimeType=all/all;"));
        assert!(nautilus_script(&p).contains("exec '/opt/My Apps/archtoys' --locksmith $NAUTILUS_SCRIPT_SELECTED_FILE_PATHS"));
        assert!(nemo_action(&p).contains("Exec='/opt/My Apps/archtoys' --locksmith %F"));
        assert!(nemo_action(&p).contains("Extensions=any;dir;"));
        let rename = thunar_merge_id("", &crate::rename::menus::thunar_action(&p), "archtoys-rename");
        let both = thunar_merge_id(&rename, &thunar_action(&p), THUNAR_ID);
        assert!(both.contains("<command>'/opt/My Apps/archtoys' --locksmith %F</command>"));
        assert!(both.contains("<directories/>"));
        assert_eq!(thunar_merge_id(&both, &thunar_action(&p), THUNAR_ID).matches("File Locksmith</name>").count(), 1);
        assert_eq!(thunar_remove_id(&both, THUNAR_ID), rename);
    }
}
