//! What the PC has: graphics card, processor, memory, Windows, display.

use std::path::PathBuf;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::{HSTRING, PCWSTR};
use winreg::RegKey;
use winreg::enums::HKEY_LOCAL_MACHINE;

pub struct Specs {
    pub gpu: String,
    pub vendor: u32,
    pub vram_mb: u64,
    pub cpu: String,
    pub threads: usize,
    pub ram_gb: f64,
    pub win_build: u32,
    pub win_name: String,
    pub disp_w: u32,
    pub disp_h: u32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum GpuKind {
    /// An RTX card and its generation (20, 30, 40, 50).
    NvidiaRtx(u32),
    /// Another NVIDIA card: a GTX 16 (Turing: mesh shaders and bindless resources, without RT
    /// cores or DLSS; a fork measured a GTX 1650 4 GB at 5-7 fps) or one we cannot tell.
    NvidiaGtx,
    /// A GTX 10 card or older: no mesh shaders, which the game draws with, so it cannot run it.
    NvidiaGtxOld,
    Other,
}

impl Specs {
    pub fn read() -> Specs {
        let (gpu, vendor, vram_mb) = gpu();
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let cpu = hklm
            .open_subkey(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0")
            .and_then(|k| k.get_value::<String, _>("ProcessorNameString"))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "unknown".into());
        let threads = std::thread::available_parallelism().map_or(0, |n| n.get());
        let nt = hklm.open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion").ok();
        let win_build = nt
            .as_ref()
            .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber").ok())
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let version = nt.as_ref().and_then(|k| k.get_value::<String, _>("DisplayVersion").ok()).unwrap_or_default();
        let win_name = format!("Windows {} {version}", if win_build >= 22000 { 11 } else { 10 }).trim().to_string();
        let mut mem = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        // SAFETY: a properly sized structure.
        let ram_gb = if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok() { mem.ullTotalPhys as f64 / (1u64 << 30) as f64 } else { 0.0 };
        let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        // SAFETY: the primary display's current mode into a properly sized structure.
        let (disp_w, disp_h) =
            if unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool() { (dm.dmPelsWidth, dm.dmPelsHeight) } else { (0, 0) };
        Specs { gpu, vendor, vram_mb, cpu, threads, ram_gb, win_build, win_name, disp_w, disp_h }
    }

    pub fn gpu_kind(&self) -> GpuKind {
        if self.vendor != 0x10DE {
            return GpuKind::Other;
        }
        gpu_kind_of(&self.gpu)
    }
}

/// [`Specs::gpu_kind`] of an NVIDIA card's name.
fn gpu_kind_of(name: &str) -> GpuKind {
    let up = name.to_uppercase();
    let Some(i) = up.find("RTX") else {
        // GTX 970 or 1080 Ti: three digits, or four from 10. GTX 1650/1660 go on.
        let older = up.find("GTX").is_some_and(|g| {
            let digits: String = up[g + 3..].trim_start().chars().take_while(char::is_ascii_digit).collect();
            digits.len() == 3 || (digits.len() == 4 && digits.starts_with("10"))
        });
        return if older { GpuKind::NvidiaGtxOld } else { GpuKind::NvidiaGtx };
    };
    let digits: String = up[i + 3..].trim_start().chars().take_while(char::is_ascii_digit).collect();
    let generation = match digits.len() {
        4 => digits[..2].parse().unwrap_or(30),
        _ => 30, // workstation RTX (A4000, 2000 Ada...): treat as RTX 30
    };
    GpuKind::NvidiaRtx(generation)
}

#[cfg(test)]
mod tests {
    use super::{GpuKind, gpu_kind_of};

    #[test]
    fn gtx_16_cards_are_told_from_older_ones() {
        for gtx16 in ["NVIDIA GeForce GTX 1650", "NVIDIA GeForce GTX 1660 SUPER", "NVIDIA GeForce GTX 1660 Ti", "Quadro T1000"] {
            assert!(gpu_kind_of(gtx16) == GpuKind::NvidiaGtx, "{gtx16}");
        }
        for old in ["NVIDIA GeForce GTX 1080 Ti", "NVIDIA GeForce GTX 1060 6GB", "NVIDIA GeForce GTX 970"] {
            assert!(gpu_kind_of(old) == GpuKind::NvidiaGtxOld, "{old}");
        }
        assert!(gpu_kind_of("NVIDIA GeForce RTX 2060") == GpuKind::NvidiaRtx(20));
        assert!(gpu_kind_of("NVIDIA GeForce RTX 4070 Laptop GPU") == GpuKind::NvidiaRtx(40));
    }
}

/// The graphics card with the most video memory (not Microsoft's software one).
fn gpu() -> (String, u32, u64) {
    // SAFETY: plain DXGI calls.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return ("unknown".into(), 0, 0) };
        let mut best = ("unknown".to_string(), 0, 0u64);
        let mut i = 0;
        while let Ok(a) = factory.EnumAdapters1(i) {
            i += 1;
            let Ok(d) = a.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let mb = d.DedicatedVideoMemory as u64 / (1 << 20);
            if mb > best.2 {
                let n = d.Description.iter().position(|&c| c == 0).unwrap_or(d.Description.len());
                best = (String::from_utf16_lossy(&d.Description[..n]).trim().to_string(), d.VendorId, mb);
            }
        }
        best
    }
}

/// The PC's fixed (local hard) drives.
pub fn fixed_drives() -> Vec<PathBuf> {
    // SAFETY: plain calls.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .filter(|root| unsafe { GetDriveTypeW(&HSTRING::from(root.as_str())) } == 3)
        .map(PathBuf::from)
        .collect()
}

/// Whether Microsoft's Visual C++ 2015-2022 runtime the emulator needs is installed.
pub fn has_vc_runtime() -> bool {
    let sys = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from).join("System32");
    ["vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll"].iter().all(|f| sys.join(f).is_file())
}
