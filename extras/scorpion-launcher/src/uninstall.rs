//! Windows' "Uninstall" (Settings > Apps): shortcuts, the app list entry, the unpacked
//! emulator of older versions and this exe go; the storage folder (saves, settings, shaders, mods) stays.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ScorpionEMU";
const NO_WINDOW: u32 = 0x0800_0000;

pub fn run(launcher_data: &Path) {
    use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
    let storage = crate::load_list("storage").pop().map_or_else(|| "the storage folder".to_owned(), |p| p.display().to_string());
    let ask = MessageDialog::new()
        .set_level(MessageLevel::Info)
        .set_title("Uninstall Scorpion AIO Launcher")
        .set_description(format!("Remove Scorpion AIO Launcher from this PC?\n\nYour game is not touched, nor is {storage}: saves, settings, shaders and mods."))
        .set_buttons(MessageButtons::YesNo)
        .show();
    if ask != MessageDialogResult::Yes {
        return;
    }
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let _ = hkcu.delete_subkey_all(UNINSTALL_KEY);
    let appdata = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default());
    let _ = std::fs::remove_file(appdata.join(r"Microsoft\Windows\Start Menu\Programs\Scorpion AIO Launcher.lnk"));
    let desktop = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", "[Environment]::GetFolderPath('Desktop')"])
        .creation_flags(NO_WINDOW)
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    if let Some(d) = desktop.filter(|d| !d.is_empty()) {
        let _ = std::fs::remove_file(Path::new(&d).join("Scorpion AIO Launcher.lnk"));
    }
    let _ = std::fs::remove_dir_all(launcher_data);
    // This exe, and its folder only if nothing else is left in it, once this process has ended.
    if let Ok(me) = std::env::current_exe() {
        let dir = me.parent().map(Path::to_path_buf).unwrap_or_default();
        let cmd = format!("ping 127.0.0.1 -n 3 >nul & del /f /q \"{}\" & rmdir \"{}\"", me.display(), dir.display());
        let _ = Command::new("cmd.exe").raw_arg(format!("/c {cmd}")).creation_flags(NO_WINDOW).spawn();
    }
    MessageDialog::new().set_title("Uninstall Scorpion AIO Launcher").set_description("Scorpion AIO Launcher was removed.").set_buttons(MessageButtons::Ok).show();
}
