//! The icon and the version details of a Windows program, without `rc.exe`. Used by the build scripts
//! of the launcher and of its setup.

use std::path::{Path, PathBuf};
use std::{env, fs};

/// Links the Scorpion icon and the details into the package's program. `icon`: from the package's folder.
pub fn embed(icon: &str, title: &str, file: &str) {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={icon}");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let here = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let res = PathBuf::from(env::var("OUT_DIR").unwrap()).join("program.res");
    fs::write(&res, make(&here.join(icon), &env::var("CARGO_PKG_VERSION").unwrap(), title, file)).unwrap();
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

/// A compiled resource file (.res), as `rc.exe` would make it.
fn make(icon: &Path, version: &str, title: &str, file: &str) -> Vec<u8> {
    let mut res = Vec::new();
    entry(&mut res, 0, 0, 0, &[]);

    // The icon: its pictures one by one, then the list of them.
    let ico = fs::read(icon).unwrap();
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    let mut group = ico[..6].to_vec();
    for i in 0..count {
        let e = &ico[6 + 16 * usize::from(i)..][..16];
        let size = u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize;
        let at = u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize;
        entry(&mut res, 3, i + 1, 0x409, &ico[at..at + size]);
        group.extend(&e[..12]);
        group.extend((i + 1).to_le_bytes());
    }
    entry(&mut res, 14, 1, 0x409, &group);
    entry(&mut res, 16, 1, 0x409, &version_info(version, title, file));
    res
}

fn entry(res: &mut Vec<u8>, kind: u16, name: u16, language: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(32u32.to_le_bytes());
    for id in [kind, name] {
        res.extend(0xffffu16.to_le_bytes());
        res.extend(id.to_le_bytes());
    }
    res.extend(0u32.to_le_bytes());
    res.extend(if kind == 0 { 0u16 } else { 0x1030 }.to_le_bytes());
    res.extend(language.to_le_bytes());
    res.extend([0; 8]);
    res.extend(data);
    res.resize(res.len().next_multiple_of(4), 0);
}

/// What Windows shows under Properties, Details, and in Task Manager.
fn version_info(version: &str, title: &str, file: &str) -> Vec<u8> {
    let n: Vec<u32> = version.split('-').next().unwrap().split('.').map(|p| p.parse().unwrap()).collect();
    let (high, low) = (n[0] << 16 | n[1], n[2] << 16);
    let mut fixed = Vec::new();
    for v in [0xfeef04bd, 0x10000, high, low, high, low, 0x3f, 0, 0x40004, 1, 0, 0, 0u32] {
        fixed.extend(v.to_le_bytes());
    }
    let strings: Vec<u8> = [
        ("CompanyName", "Wallsy"),
        ("FileDescription", title),
        ("FileVersion", version),
        ("LegalCopyright", "GPL-3.0-or-later"),
        ("OriginalFilename", file),
        ("ProductName", "Scorpion EMU"),
        ("ProductVersion", version),
    ]
    .iter()
    .fold(Vec::new(), |mut all, (k, v)| {
        let text: Vec<u8> = v.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        all.resize(all.len().next_multiple_of(4), 0);
        all.extend(block(k, 1, text.len() / 2, &text, &[]));
        all
    });
    let table = block("040904B0", 1, 0, &[], &strings);
    let mut children = block("StringFileInfo", 1, 0, &[], &table);
    children.resize(children.len().next_multiple_of(4), 0);
    let translation = block("Translation", 0, 4, &[0x09, 0x04, 0xb0, 0x04], &[]);
    children.extend(block("VarFileInfo", 1, 0, &[], &translation));
    block("VS_VERSION_INFO", 0, fixed.len(), &fixed, &children)
}

fn block(key: &str, text: u16, value_len: usize, value: &[u8], children: &[u8]) -> Vec<u8> {
    let mut b = vec![0; 2];
    b.extend((value_len as u16).to_le_bytes());
    b.extend(text.to_le_bytes());
    b.extend(key.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    b.resize(b.len().next_multiple_of(4), 0);
    b.extend(value);
    if !children.is_empty() {
        b.resize(b.len().next_multiple_of(4), 0);
        b.extend(children);
    }
    let len = b.len() as u16;
    b[..2].copy_from_slice(&len.to_le_bytes());
    b
}
