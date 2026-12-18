//! PowerRename in the file managers' right-click menus (mockup 05): one
//! "Rename with PowerRename" entry for files and folders in Dolphin, Thunar,
//! Nautilus (a script, under Scripts) and Nemo. Each runs
//! `archtoys --rename FILES`. Turning it off removes them all.

use crate::resize::menus::{
    data_dir, desktop_quote, installed, shell_words, thunar_edit, thunar_merge_id, thunar_remove_id, write, xml_escape,
};

const DOLPHIN: &str = "kio/servicemenus/archtoys-powerrename.desktop";
const NEMO: &str = "nemo/actions/archtoys-powerrename.nemo_action";
const NAUTILUS: &str = "nautilus/scripts/Rename with PowerRename";
const THUNAR_ID: &str = "archtoys-rename";
const NOTE: &str = "# PowerRename, added by Archtoys. Turning it off in Archtoys removes this file.";

pub fn dolphin_file(program: &[String]) -> String {
    format!(
        "{NOTE}\n[Desktop Entry]\nType=Service\nMimeType=all/all;\n\
         X-KDE-ServiceTypes=KonqPopupMenu/Plugin\nIcon=archtoys\nActions=rename;\n\n\
         [Desktop Action rename]\nName=Rename with PowerRename\nIcon=archtoys\nExec={} --rename %F\n",
        program.iter().map(|w| desktop_quote(w)).collect::<Vec<_>>().join(" ")
    )
}

pub fn thunar_action(program: &[String]) -> String {
    format!(
        "<action>\n\t<icon>archtoys</icon>\n\t<name>Rename with PowerRename</name>\n\t<submenu></submenu>\n\t\
         <unique-id>{THUNAR_ID}-1</unique-id>\n\t<command>{} --rename %F</command>\n\t\
         <description>PowerRename (Archtoys)</description>\n\t<range>*</range>\n\t<patterns>*</patterns>\n\t\
         <directories/>\n\t<audio-files/>\n\t<image-files/>\n\t<other-files/>\n\t<text-files/>\n\t<video-files/>\n</action>\n",
        xml_escape(&shell_words(program))
    )
}

pub fn nautilus_script(program: &[String]) -> String {
    format!(
        "#!/bin/sh\n{NOTE}\n# Nautilus gives the selected files one per line.\nset -f\nIFS='\n'\n\
         if [ -n \"$NAUTILUS_SCRIPT_SELECTED_FILE_PATHS\" ]; then\n  exec {p} --rename $NAUTILUS_SCRIPT_SELECTED_FILE_PATHS\nfi\n\
         exec {p} --rename \"$@\"\n",
        p = shell_words(program)
    )
}

pub fn nemo_action(program: &[String]) -> String {
    format!(
        "{NOTE}\n[Nemo Action]\nName=Rename with PowerRename\nComment=Rename the selected files and folders at once\n\
         Exec={} --rename %F\nIcon-Name=archtoys\nSelection=NotNone\nExtensions=any;dir;\n",
        shell_words(program)
    )
}

/// Adds the entry to the file managers this computer has (all of them when it has none).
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
    fn every_file_manager_gets_one_entry_and_thunar_keeps_image_resizer() {
        let p = vec!["/opt/My Apps/archtoys".to_string()];
        assert!(dolphin_file(&p).contains("Name=Rename with PowerRename\nIcon=archtoys\nExec=\"/opt/My Apps/archtoys\" --rename %F"));
        assert!(dolphin_file(&p).contains("MimeType=all/all;"));
        assert!(nautilus_script(&p).contains("exec '/opt/My Apps/archtoys' --rename $NAUTILUS_SCRIPT_SELECTED_FILE_PATHS"));
        assert!(nemo_action(&p).contains("Exec='/opt/My Apps/archtoys' --rename %F"));
        let resizer = crate::resize::menus::thunar_merge("", &crate::resize::menus::thunar_actions(&p, &[]));
        let both = thunar_merge_id(&resizer, &thunar_action(&p), THUNAR_ID);
        assert!(both.contains("<command>'/opt/My Apps/archtoys' --rename %F</command>"));
        assert!(both.contains("Resize to 25%"));
        // again: replaced, not doubled; off: Image Resizer's stay
        assert_eq!(thunar_merge_id(&both, &thunar_action(&p), THUNAR_ID).matches("PowerRename</name>").count(), 1);
        assert_eq!(thunar_remove_id(&both, THUNAR_ID), resizer);
    }
}
