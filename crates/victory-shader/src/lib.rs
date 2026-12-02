//! Xbox Series shaders to host shaders.
//!
//! An Xbox Series shader is a standard DXBC container ([`dxbc`]). Its `DXIL`
//! part ([`dxil`]) may carry Xbox additions around the LLVM bitcode: an
//! `XDAT` table before it indexing blobs after it, among them `xbop`
//! (compiler options) and the zlib-compressed GFX10 code. The bitcode may use
//! console-only intrinsics, so the GFX10 code is translated in general.

pub mod bvh;
pub mod dxbc;
pub mod dxil;
pub mod emit;
pub mod fold;
pub mod gfx10;
pub mod io;
pub mod ir;
pub mod native;
pub mod resource;
pub mod spill;
pub mod structure;

pub use dxbc::{Container, FourCC, Part};
pub use dxil::{DxilProgram, ShaderKind, XboxExtras};
pub use native::{
    HwStage, LooseMetadata, NativeProgram, ResourceType, RootParam, RootType, UsedResource,
    loose_compute, loose_metadata, native_programs,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ShaderError {
    #[error("not a DXBC container")]
    NotDxbc,
    #[error("malformed shader: {0}")]
    Malformed(&'static str),
    #[error("GFX10 code at {offset:#x}: {reason}")]
    Isa { offset: usize, reason: &'static str },
    /// Valid code the translator cannot handle yet: an opcode name or a construct.
    #[error("GFX10 code at {offset:#x}: {what} is not supported")]
    Unsupported { offset: usize, what: &'static str },
}

/// The test executable asks for Microsoft's newer Direct3D 12 runtime from
/// `D3D12\` beside it, as victory.exe does (`apps/victory` main.rs and
/// build.rs): Windows 10's own stops at shader model 6.2 here, so every test
/// that runs a program on the card found no SM 6.6 device. Build the tests
/// with `VICTORY_TEST_AGILITY=1` (build.rs exports these) and copy the release
/// folder's `D3D12` next to the test executable in `deps`; without either,
/// Direct3D 12 uses Windows' own, as before. (RTX 2060, 2026-12-01: 544 of
/// 546 passed; the two WARP-only tests still need a WARP of SM 6.6.)
#[cfg(all(test, windows))]
mod agility {
    /// `D3D12SDKVersion`: the folder's `D3D12Core.dll` is 1.614.
    #[unsafe(no_mangle)]
    #[used]
    #[allow(non_upper_case_globals)]
    pub static D3D12SDKVersion: u32 = 614;

    /// A pointer to the path, as Direct3D 12 reads it.
    #[repr(transparent)]
    pub struct Path(*const u8);
    // SAFETY: a pointer to a static string, never written.
    unsafe impl Sync for Path {}

    /// `D3D12SDKPath`: `.\D3D12\`, beside the executable.
    #[unsafe(no_mangle)]
    #[used]
    #[allow(non_upper_case_globals)]
    pub static D3D12SDKPath: Path = Path(b".\\D3D12\\\0".as_ptr());
}
