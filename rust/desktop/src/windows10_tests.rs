//! Shovel must start on Windows 10 22H2 (build 19045). A DLL that Windows lacks stops the
//! whole start with a loader error before any fallback can run, so every DLL this binary
//! imports at load time must ship with Windows 10 22H2. Newer Windows features (DWM corner
//! and backdrop attributes, Segoe UI Variable, `icu.dll`) are not imported: they would need
//! `GetProcAddress` and a fallback.
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
};

/// DLLs present on Windows 10 22H2. Before adding one, check that it ships there; a new
/// export of a listed DLL must exist there too, or be loaded with `GetProcAddress`.
const WINDOWS_10_DLLS: &[&str] = &[
    "advapi32.dll",
    "api-ms-win-core-synch-l1-2-0.dll",
    "api-ms-win-core-winrt-error-l1-1-0.dll",
    "api-ms-win-shcore-scaling-l1-1-1.dll",
    "bcrypt.dll",
    "bcryptprimitives.dll",
    "combase.dll",
    "comctl32.dll",
    "dwmapi.dll",
    "dwrite.dll",
    "dxgi.dll",
    "gdi32.dll",
    // Windows ICU, since Windows 10 1703 (the combined icu.dll needs 1903).
    "icuuc.dll",
    "imm32.dll",
    "kernel32.dll",
    "ntdll.dll",
    "ole32.dll",
    "oleaut32.dll",
    "opengl32.dll",
    "setupapi.dll",
    "shell32.dll",
    "uiautomationcore.dll",
    "user32.dll",
    "userenv.dll",
    "uxtheme.dll",
    "ws2_32.dll",
];

/// The C runtime of test builds. Releases link it statically, and the packaging check
/// (`Test-NativeExecutable.ps1`) refuses VCRUNTIME; the Universal CRT ships with Windows 10.
fn test_runtime(dll: &str) -> bool {
    dll.starts_with("api-ms-win-crt-") || matches!(dll, "vcruntime140.dll" | "vcruntime140_1.dll")
}

struct Image(File);
impl Image {
    fn bytes(&mut self, offset: u64, len: usize) -> Vec<u8> {
        let mut bytes = vec![0; len];
        self.0.seek(SeekFrom::Start(offset)).unwrap();
        self.0.read_exact(&mut bytes).unwrap();
        bytes
    }
    fn u16(&mut self, offset: u64) -> u16 {
        u16::from_le_bytes(self.bytes(offset, 2).try_into().unwrap())
    }
    fn u32(&mut self, offset: u64) -> u32 {
        u32::from_le_bytes(self.bytes(offset, 4).try_into().unwrap())
    }
    fn text(&mut self, offset: u64) -> String {
        let bytes = self.bytes(offset, 260);
        let end = bytes.iter().position(|&b| b == 0).expect("terminated DLL name");
        String::from_utf8(bytes[..end].to_vec()).unwrap()
    }
}

/// The DLL names in the load-time and delay-load import tables of a PE32+ file, lowercase.
fn imported_dlls(path: &std::path::Path) -> Vec<String> {
    let mut image = Image(File::open(path).unwrap());
    let pe = u64::from(image.u32(0x3c));
    assert_eq!(image.bytes(pe, 4), b"PE\0\0");
    let sections = image.u16(pe + 6);
    let optional = pe + 24;
    assert_eq!(image.u16(optional), 0x20b, "PE32+");
    let table = optional + u64::from(image.u16(pe + 20));
    let ranges: Vec<_> = (0..u64::from(sections))
        .map(|i| {
            let header = table + i * 40;
            let size = image.u32(header + 8).max(image.u32(header + 16));
            (image.u32(header + 12), size, image.u32(header + 20))
        })
        .collect();
    let offset = |rva: u32| {
        let (start, _, raw) = ranges
            .iter()
            .find(|(start, size, _)| (*start..start + size).contains(&rva))
            .expect("RVA inside a section");
        u64::from(raw + (rva - start))
    };
    let mut dlls = vec![];
    // Data directory 1 is the import table (20-byte rows, name RVA at 12); 13 is the
    // delay-load table (32-byte rows, name RVA at 4). Both end with an all-zero row.
    for (directory, row, field) in [(1, 20, 12), (13, 32, 4)] {
        let rva = image.u32(optional + 112 + directory * 8);
        if rva == 0 {
            continue;
        }
        let mut at = offset(rva);
        while image.bytes(at, row).iter().any(|&b| b != 0) {
            let name = offset(image.u32(at + field));
            dlls.push(image.text(name).to_ascii_lowercase());
            at += row as u64;
        }
    }
    dlls
}

#[test]
fn every_load_time_import_ships_with_windows_10_22h2() {
    let dlls = imported_dlls(&std::env::current_exe().unwrap());
    assert!(dlls.iter().any(|dll| dll == "kernel32.dll"), "{dlls:?}");
    let missing: Vec<_> = dlls
        .iter()
        .filter(|dll| !WINDOWS_10_DLLS.contains(&dll.as_str()) && !test_runtime(dll))
        .collect();
    assert!(missing.is_empty(), "imports not known to ship with Windows 10 22H2: {missing:?}");
}
