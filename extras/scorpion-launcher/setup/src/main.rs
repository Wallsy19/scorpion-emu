//! Scorpion EMU Setup: installs the launcher (with the emulator inside) where the user picks,
//! with Start menu and desktop shortcuts and an entry in Windows' installed apps.
#![windows_subsystem = "windows"]

#[path = "../../src/logo.rs"]
mod logo;

use eframe::egui::{self, Color32, RichText};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const APP: &str = "Scorpion AIO Launcher";
const EXE: &str = "Scorpion AIO Launcher.exe";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ScorpionEMU";
const NO_WINDOW: u32 = 0x0800_0000;
static LAUNCHER: &[u8] = include_bytes!("../../target/release/scorpion-launcher.exe");

fn main() -> eframe::Result {
    // Started by the launcher's "Update now": no window unless the update fails.
    let mut failed = None;
    if std::env::args().any(|a| a == "--update") {
        match quiet_update() {
            Ok(()) => return Ok(()),
            Err(e) => failed = Some(Err(format!("The update could not be put in place: {e}"))),
        }
    }
    let options = eframe::NativeOptions {
        viewport: logo::on_window(egui::ViewportBuilder::default())
            .with_title(format!("{APP} Setup {VERSION} (WIP)"))
            .with_inner_size([620.0, 520.0])
            .with_resizable(false),
        ..Default::default()
    };
    eframe::run_native("Scorpion AIO Launcher Setup", options, Box::new(|cc| {
        cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
        let mut setup = Setup::new(&cc.egui_ctx);
        setup.result = failed;
        Ok(Box::new(setup))
    }))
}

/// `--update`: installs over the last install (its shortcuts stay as they are), waiting up to
/// 15 s for the old launcher to close, then starts the new one.
fn quiet_update() -> Result<(), String> {
    let dir = installed_before().ok_or("no earlier install was found")?;
    let exe = install(&dir, false, false, Duration::from_secs(15))?;
    Command::new(&exe)
        .current_dir(&dir)
        .spawn()
        .map_err(|e| format!("it is installed, but {} could not be started: {e}", exe.display()))?;
    Ok(())
}

fn env_path(var: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).unwrap_or_default())
}

fn start_menu() -> PathBuf {
    env_path("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs").join(format!("{APP}.lnk"))
}

fn desktop() -> PathBuf {
    // The user's Desktop folder (OneDrive may have moved it).
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", "[Environment]::GetFolderPath('Desktop')"])
        .creation_flags(NO_WINDOW)
        .output();
    let dir = out.ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| !s.is_empty());
    dir.map_or_else(|| env_path("USERPROFILE").join("Desktop"), PathBuf::from).join(format!("{APP}.lnk"))
}

fn ps_quote(s: &Path) -> String {
    format!("'{}'", s.to_string_lossy().replace('\'', "''"))
}

fn shortcut(lnk: &Path, target: &Path) -> bool {
    let dir = target.parent().unwrap_or(Path::new("."));
    let script = format!(
        "$s = (New-Object -ComObject WScript.Shell).CreateShortcut({}); $s.TargetPath = {}; $s.WorkingDirectory = {}; $s.IconLocation = {}; $s.Save()",
        ps_quote(lnk), ps_quote(target), ps_quote(dir), ps_quote(target)
    );
    Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", &script])
        .creation_flags(NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success())
}

/// Copies the launcher in, makes the shortcuts and the uninstall entry. The swap is retried for
/// `wait` while an old launcher is still closing.
fn install(dir: &Path, desk: bool, menu: bool, wait: Duration) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not make {}: {e}. Pick a folder you can write to.", dir.display()))?;
    let exe = dir.join(EXE);
    let part = dir.join("launcher.exe.part");
    std::fs::write(&part, LAUNCHER).map_err(|e| format!("Could not write into {}: {e}", dir.display()))?;
    let until = Instant::now() + wait;
    while let Err(e) = std::fs::rename(&part, &exe) {
        if Instant::now() >= until {
            let _ = std::fs::remove_file(&part);
            return Err(format!("Could not replace {} (is the launcher still open?): {e}", exe.display()));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if menu && !shortcut(&start_menu(), &exe) {
        return Err("Installed, but the Start menu shortcut could not be made.".into());
    }
    if desk && !shortcut(&desktop(), &exe) {
        return Err("Installed, but the desktop shortcut could not be made.".into());
    }
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(UNINSTALL_KEY).map_err(|e| format!("Installed, but Windows' app list entry failed: {e}"))?;
    let q = format!("\"{}\"", exe.display());
    let size_kb = (LAUNCHER.len() / 1024) as u32 + 47_000; // plus the emulator it unpacks
    let _ = key.set_value("DisplayName", &APP);
    let _ = key.set_value("DisplayVersion", &VERSION);
    let _ = key.set_value("Publisher", &"Wallsy");
    let _ = key.set_value("InstallLocation", &dir.display().to_string());
    let _ = key.set_value("DisplayIcon", &q);
    let _ = key.set_value("UninstallString", &format!("{q} --uninstall"));
    let _ = key.set_value("URLInfoAbout", &"https://github.com/Wallsy19/scorpion-emu");
    let _ = key.set_value("NoModify", &1u32);
    let _ = key.set_value("NoRepair", &1u32);
    let _ = key.set_value("EstimatedSize", &size_kb);
    Ok(exe)
}

/// Where it was installed before, if it was.
fn installed_before() -> Option<PathBuf> {
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let k = hkcu.open_subkey(UNINSTALL_KEY).ok()?;
    k.get_value::<String, _>("InstallLocation").ok().map(PathBuf::from)
}

struct Setup {
    dir: String,
    desk: bool,
    menu: bool,
    result: Option<Result<PathBuf, String>>,
    upgrade: bool,
    logo: Option<egui::TextureHandle>,
}

impl Setup {
    fn new(ctx: &egui::Context) -> Self {
        let before = installed_before();
        let upgrade = before.is_some();
        let dir = before.unwrap_or_else(|| env_path("LOCALAPPDATA").join("Programs").join(APP));
        Setup { dir: dir.display().to_string(), desk: true, menu: true, result: None, upgrade, logo: logo::texture(ctx) }
    }
}

impl eframe::App for Setup {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Frame::central_panel(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(t) = &self.logo {
                    ui.image((t.id(), egui::vec2(48.0, 48.0)));
                }
                ui.label(RichText::new(format!("{APP} Setup")).size(24.0).strong());
                ui.label(RichText::new(" WORK IN PROGRESS ").background_color(Color32::from_rgb(235, 190, 80)).color(Color32::BLACK).strong());
            });
            ui.label("Installs Scorpion AIO Launcher with the emulator built in. The launcher checks your PC, picks settings, finds the game and fetches what it needs.");
            ui.label(RichText::new("No files of the game are included: you need your own copy.").color(Color32::GRAY));
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Windows SmartScreen or an antivirus may warn about this setup. It is new and not code-signed, it carries the emulator inside, \
                     and the emulator works the way emulators do (it guards and rewrites program memory), which scanners can mistake for malware. \
                     That is a false positive. Compare the SHA-256 with the one on the GitHub release page. If you are not sure, don't use it.",
                )
                .color(Color32::from_rgb(235, 190, 80)),
            );
            ui.add_space(12.0);

            if let Some(r) = &self.result {
                match r {
                    Ok(exe) => {
                        ui.label(RichText::new("✔ Installed.").size(18.0).color(Color32::from_rgb(110, 200, 120)));
                        ui.label(exe.display().to_string());
                        ui.add_space(8.0);
                        ui.label("Uninstall it any time from Windows Settings > Apps.");
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if ui.button(RichText::new("  Open Scorpion AIO Launcher  ").size(16.0).strong()).clicked() {
                                let _ = Command::new(exe).current_dir(exe.parent().unwrap_or(Path::new("."))).spawn();
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            if ui.button("Close").clicked() {
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });
                    }
                    Err(e) => {
                        ui.label(RichText::new(e).color(Color32::from_rgb(235, 100, 90)));
                        if ui.button("Back").clicked() {
                            self.result = None;
                        }
                    }
                }
                return;
            }

            if self.upgrade {
                ui.label(RichText::new("Already installed: this updates it in the same folder (your settings stay).").color(Color32::from_rgb(150, 180, 230)));
            }
            ui.label(RichText::new("Install folder").strong());
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.dir).desired_width(440.0));
                if ui.button("Browse...").clicked()
                    && let Some(p) = rfd::FileDialog::new().set_title("Pick where to install").pick_folder()
                {
                    let p = if p.file_name().is_some_and(|n| n.to_string_lossy() == APP) { p } else { p.join(APP) };
                    self.dir = p.display().to_string();
                }
            });
            ui.label(RichText::new("Your own user folder needs no administrator rights. Program Files does not work without them.").color(Color32::GRAY));
            ui.add_space(8.0);
            ui.checkbox(&mut self.desk, "Desktop shortcut");
            ui.checkbox(&mut self.menu, "Start menu shortcut");
            ui.add_space(14.0);
            let label = if self.upgrade { "  Update  " } else { "  Install  " };
            if ui.add(egui::Button::new(RichText::new(label).size(18.0).strong()).fill(Color32::from_rgb(40, 120, 60))).clicked() {
                self.result = Some(install(Path::new(self.dir.trim()), self.desk, self.menu, Duration::ZERO));
            }
        });
    }
}
