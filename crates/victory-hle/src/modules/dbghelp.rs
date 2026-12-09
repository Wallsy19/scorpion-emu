//! `dbghelp.dll`: the host's, except that the title's crash dumps also keep
//! the data sections of the loaded images (`MiniDumpWithDataSegs`).
//!
//! The title's crash handler writes a minidump of registers, stacks and the
//! memory they point at. Its globals (the title image's `.data`, ~68 MB)
//! are not in it, so a crash in title code that reads through a global
//! table cannot be traced from the dump (runs 80 and 83, 12-07: a read at
//! image+0xa1fa8e through two tables). With the data sections a dump grows
//! from ~50 MB to ~150-250 MB. `VICTORY_DUMP_DATA=0` keeps the title's own
//! flags.
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;

use crate::HleModule;
use crate::hle_export;
use crate::modules::files::host;

/// `MINIDUMP_TYPE` flag: the data sections of every loaded image.
const MINIDUMP_WITH_DATA_SEGS: u32 = 0x1;

/// The dump type the title asked for, with the data sections unless
/// `VICTORY_DUMP_DATA=0`.
fn dump_type(asked: u32, env: Option<&std::ffi::OsStr>) -> u32 {
    if env.is_some_and(|v| v == "0") {
        asked
    } else {
        asked | MINIDUMP_WITH_DATA_SEGS
    }
}

pub extern "system" fn MiniDumpWriteDump(
    process: *mut c_void,
    process_id: u32,
    file: *mut c_void,
    kind: u32,
    exception: *const c_void,
    user_streams: *const c_void,
    callback: *const c_void,
) -> i32 {
    let kind = dump_type(kind, std::env::var_os("VICTORY_DUMP_DATA").as_deref());
    host!("dbghelp.dll", "MiniDumpWriteDump": extern "system" fn(
        *mut c_void,
        u32,
        *mut c_void,
        u32,
        *const c_void,
        *const c_void,
        *const c_void,
    ) -> i32)(process, process_id, file, kind, exception, user_streams, callback)
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "dbghelp",
        // A host DLL (the host policy passes it through): only lookups of
        // the functions below are ours, the module stays the host's.
        dlls: &["dbghelp.dll"],
        exports: vec![hle_export!(MiniDumpWriteDump)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dumps_keep_the_data_sections_unless_told_not_to() {
        assert_eq!(dump_type(0x2a1944, None), 0x2a1945);
        assert_eq!(dump_type(0x2a1945, None), 0x2a1945);
        assert_eq!(dump_type(0x2a1944, Some("1".as_ref())), 0x2a1945);
        assert_eq!(dump_type(0x2a1944, Some("0".as_ref())), 0x2a1944);
    }

    /// Both ways the title reaches the function give ours: an import bound
    /// by name, and `GetProcAddress` on the host's `dbghelp.dll`.
    #[test]
    fn the_title_gets_ours_and_the_dump_has_the_data_sections() {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};

        let ours = MiniDumpWriteDump as *const () as usize;
        assert_eq!(crate::registry::lookup("dbghelp.dll", "MiniDumpWriteDump"), Some(ours));
        assert_eq!(crate::registry::lookup("DbgHelp.dll", "MiniDumpWriteDump"), Some(ours));
        let wide: Vec<u16> = "dbghelp.dll".encode_utf16().chain([0]).collect();
        let module = crate::modules::kernel::LoadLibraryW(wide.as_ptr());
        assert!(!module.is_null());
        let found = crate::modules::kernel::GetProcAddress(module, c"MiniDumpWriteDump".as_ptr().cast());
        assert_eq!(found as usize, ours);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.dmp");
        let file = std::fs::File::create(&path).unwrap();
        // SAFETY: pseudo handle and id of this process; no exception, streams or callback.
        let (process, id) = unsafe { (GetCurrentProcess(), GetCurrentProcessId()) };
        let null = std::ptr::null();
        // MiniDumpNormal: the title's flags lack the data sections.
        let done = MiniDumpWriteDump(process, id, file.as_raw_handle(), 0, null, null, null);
        assert_ne!(done, 0, "{}", std::io::Error::last_os_error());
        drop(file);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..4], b"MDMP");
        // MINIDUMP_HEADER.Flags (the dump type) is the u64 at 24.
        let flags = u64::from_le_bytes(bytes[24..32].try_into().unwrap());
        assert_eq!(flags & u64::from(MINIDUMP_WITH_DATA_SEGS), 1);
    }
}
