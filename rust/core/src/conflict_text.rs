//! Strict conflict text transport. Preserve the original encoding, one transport
//! BOM and every line ending; reject binary, LFS and ambiguous content.
//!
//! Every decode is verified by encoding the text again: a file is editable only
//! when saving it unedited reproduces its exact bytes. Guesses (BOM-less UTF-16,
//! the system ANSI code page) are conservative and refuse rather than guess.
use crate::operation::Error;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Globalization::{
    CPINFO, GetACP, GetCPInfo, IsValidCodePage, MB_ERR_INVALID_CHARS, MultiByteToWideChar,
    WC_NO_BEST_FIT_CHARS, WideCharToMultiByte,
};
pub const MAX_BYTES: usize = 512 * 1024;
const UTF8_BOM: [u8; 3] = [0xef, 0xbb, 0xbf];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16LittleEndianBom,
    Utf16BigEndianBom,
    /// BOM-less UTF-16, declared by `working-tree-encoding` or detected.
    Utf16LittleEndian,
    Utf16BigEndian,
    /// A Windows single- or double-byte code page: the path's declared
    /// `working-tree-encoding`, or the system ANSI code page for non-UTF-8 text.
    CodePage(u32),
}
/// A `working-tree-encoding` value the editor can write back exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Declared {
    Utf8,
    /// Git's `UTF-16` requires a BOM of either byte order.
    Utf16Bom,
    Utf16LittleEndianBom,
    /// Git's `UTF-16LE`/`UTF-16BE` prohibit a BOM.
    Utf16LittleEndian,
    Utf16BigEndian,
    CodePage(u32),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Content {
    pub text: String,
    pub encoding: Encoding,
}
fn supported(text: &str) -> bool {
    !text.contains('\0')
        && !text.starts_with("version https://git-lfs.github.com/spec/v1")
        && text.bytes().filter(|b| *b == b'\n').count() <= 20000
        && text
            .split('\n')
            .all(|line| line.encode_utf16().count() <= 16384)
}
/// Guessed encodings must also look like text: no controls besides line
/// breaks, tabs and form feeds, and no byte-swapped BOM noncharacters.
fn plausible(text: &str) -> bool {
    !text.chars().any(|c| {
        (c.is_control() && !matches!(c, '\t' | '\n' | '\r' | '\x0c'))
            || matches!(c, '\u{fffe}' | '\u{ffff}')
    })
}
/// Code pages Windows converts with byte-exact, error-reporting tables.
/// Excludes pseudo code pages, Unicode, UTF-7/8, ISO-2022 and GB18030.
pub fn legacy_code_page(code_page: u32) -> bool {
    if matches!(
        code_page,
        0..=3 | 42 | 1200 | 1201 | 12000 | 12001 | 50000..=59999 | 65000 | 65001
    ) {
        return false;
    }
    let mut info = CPINFO {
        MaxCharSize: 0,
        DefaultChar: [0; 2],
        LeadByte: [0; 12],
    };
    // SAFETY: plain value arguments and a valid out-pointer to a local struct.
    let valid = unsafe { IsValidCodePage(code_page) != 0 && GetCPInfo(code_page, &mut info) != 0 };
    valid && matches!(info.MaxCharSize, 1 | 2)
}
/// The system ANSI code page, unless it is UTF-8 or otherwise not legacy.
pub fn system_code_page() -> Option<u32> {
    // SAFETY: no arguments.
    let code_page = unsafe { GetACP() };
    legacy_code_page(code_page).then_some(code_page)
}
/// Parses a Git `working-tree-encoding` value. Unknown names return `None`
/// and the path stays read-only in the editor.
pub fn declared(label: &str) -> Option<Declared> {
    let name = label.trim().to_ascii_uppercase().replace('_', "-");
    let code_page = match name.as_str() {
        "UTF-8" | "UTF8" => return Some(Declared::Utf8),
        "UTF-16" | "UTF16" => return Some(Declared::Utf16Bom),
        "UTF-16LE-BOM" | "UTF16LE-BOM" => return Some(Declared::Utf16LittleEndianBom),
        "UTF-16LE" | "UTF16LE" => return Some(Declared::Utf16LittleEndian),
        "UTF-16BE" | "UTF16BE" => return Some(Declared::Utf16BigEndian),
        "KOI8-R" => 20866,
        "KOI8-U" => 21866,
        _ => {
            let number = |prefix: &str| {
                name.strip_prefix(prefix)
                    .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                    .and_then(|n| n.parse::<u32>().ok())
            };
            if let Some(part) = number("ISO-8859-").or_else(|| number("ISO8859-")) {
                matches!(part, 1..=9 | 13 | 15).then_some(28590 + part)?
            } else {
                number("CP").or_else(|| number("WINDOWS-"))?
            }
        }
    };
    legacy_code_page(code_page).then_some(Declared::CodePage(code_page))
}
fn units(bytes: &[u8], little: bool) -> Option<Vec<u16>> {
    let (pairs, remainder) = bytes.as_chunks::<2>();
    remainder.is_empty().then(|| {
        pairs
            .iter()
            .map(|pair| {
                if little {
                    u16::from_le_bytes(*pair)
                } else {
                    u16::from_be_bytes(*pair)
                }
            })
            .collect()
    })
}
/// BOM-less UTF-16 is accepted only when most code units are ASCII with the
/// zero byte on one side. A strict majority can hold for at most one byte
/// order (a non-zero ASCII unit swapped is never ASCII), so the guess is
/// unambiguous or refused; the result must also decode and look like text.
fn guess_utf16(bytes: &[u8]) -> Option<Encoding> {
    [Encoding::Utf16LittleEndian, Encoding::Utf16BigEndian]
        .into_iter()
        .find(|encoding| {
            units(bytes, *encoding == Encoding::Utf16LittleEndian).is_some_and(|units| {
                let ascii = units.iter().filter(|u| (1..0x80).contains(*u)).count();
                ascii * 2 > units.len()
                    && String::from_utf16(&units).is_ok_and(|text| plausible(&text))
            })
        })
}
fn detect(bytes: &[u8], ansi: Option<u32>) -> Option<Encoding> {
    if bytes.starts_with(&[0xff, 0xfe, 0, 0]) || bytes.starts_with(&[0, 0, 0xfe, 0xff]) {
        None // UTF-32
    } else if bytes.starts_with(&[0xff, 0xfe]) {
        Some(Encoding::Utf16LittleEndianBom)
    } else if bytes.starts_with(&[0xfe, 0xff]) {
        Some(Encoding::Utf16BigEndianBom)
    } else if bytes.starts_with(&UTF8_BOM) {
        Some(Encoding::Utf8Bom)
    } else if bytes.contains(&0) {
        guess_utf16(bytes)
    } else if std::str::from_utf8(bytes).is_ok() {
        Some(Encoding::Utf8)
    } else {
        let code_page = ansi?;
        from_code_page(bytes, code_page)
            .is_some_and(|text| plausible(&text))
            .then_some(Encoding::CodePage(code_page))
    }
}
fn text(bytes: &[u8], encoding: Encoding) -> Option<String> {
    match encoding {
        Encoding::Utf8 => std::str::from_utf8(bytes).ok().map(str::to_owned),
        Encoding::Utf8Bom => std::str::from_utf8(bytes.strip_prefix(&UTF8_BOM)?)
            .ok()
            .map(str::to_owned),
        Encoding::Utf16LittleEndianBom => {
            String::from_utf16(&units(bytes.strip_prefix(&[0xff, 0xfe])?, true)?).ok()
        }
        Encoding::Utf16BigEndianBom => {
            String::from_utf16(&units(bytes.strip_prefix(&[0xfe, 0xff])?, false)?).ok()
        }
        Encoding::Utf16LittleEndian => String::from_utf16(&units(bytes, true)?).ok(),
        Encoding::Utf16BigEndian => String::from_utf16(&units(bytes, false)?).ok(),
        Encoding::CodePage(code_page) => from_code_page(bytes, code_page),
    }
}
/// Decodes an index blob or an undeclared working file, falling back to the
/// system ANSI code page for text that is not UTF-8.
pub fn decode(bytes: &[u8]) -> Option<Content> {
    decode_as(bytes, None)
}
/// Decodes with the path's `working-tree-encoding`, when one is declared.
pub fn decode_as(bytes: &[u8], declared: Option<Declared>) -> Option<Content> {
    decode_with(bytes, declared, system_code_page())
}
fn decode_with(bytes: &[u8], declared: Option<Declared>, ansi: Option<u32>) -> Option<Content> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let encoding = match declared {
        None => detect(bytes, ansi)?,
        Some(Declared::Utf8) if bytes.starts_with(&UTF8_BOM) => Encoding::Utf8Bom,
        Some(Declared::Utf8) => Encoding::Utf8,
        Some(Declared::Utf16Bom | Declared::Utf16LittleEndianBom)
            if bytes.starts_with(&[0xff, 0xfe]) =>
        {
            Encoding::Utf16LittleEndianBom
        }
        Some(Declared::Utf16Bom) if bytes.starts_with(&[0xfe, 0xff]) => Encoding::Utf16BigEndianBom,
        Some(Declared::Utf16Bom | Declared::Utf16LittleEndianBom) => return None,
        Some(Declared::Utf16LittleEndian) => Encoding::Utf16LittleEndian,
        Some(Declared::Utf16BigEndian) => Encoding::Utf16BigEndian,
        Some(Declared::CodePage(code_page)) => Encoding::CodePage(code_page),
    };
    let text = text(bytes, encoding)?;
    (supported(&text) && encode(&text, encoding).ok()? == bytes)
        .then_some(Content { text, encoding })
}
fn from_code_page(bytes: &[u8], code_page: u32) -> Option<String> {
    if bytes.is_empty() {
        return Some(String::new());
    }
    let length = i32::try_from(bytes.len()).ok()?;
    // SAFETY: the input slice outlives both calls; the first call only sizes,
    // the second writes at most `size` units into a buffer of that length.
    unsafe {
        let flags = MB_ERR_INVALID_CHARS;
        let size = MultiByteToWideChar(code_page, flags, bytes.as_ptr(), length, null_mut(), 0);
        if size <= 0 {
            return None;
        }
        let mut wide = vec![0u16; size as usize];
        let written = MultiByteToWideChar(
            code_page,
            flags,
            bytes.as_ptr(),
            length,
            wide.as_mut_ptr(),
            size,
        );
        (written == size).then_some(())?;
        String::from_utf16(&wide).ok()
    }
}
/// Encodes without best-fit or default characters, then proves the bytes
/// decode back to the same text.
fn to_code_page(text: &str, code_page: u32) -> Option<Vec<u8>> {
    if text.is_empty() {
        return Some(vec![]);
    }
    let wide = text.encode_utf16().collect::<Vec<_>>();
    let length = i32::try_from(wide.len()).ok()?;
    let mut used_default = 0;
    // SAFETY: as above; `used_default` is a valid out-pointer for both calls.
    let bytes = unsafe {
        let flags = WC_NO_BEST_FIT_CHARS;
        let size = WideCharToMultiByte(
            code_page,
            flags,
            wide.as_ptr(),
            length,
            null_mut(),
            0,
            null(),
            &mut used_default,
        );
        if size <= 0 || used_default != 0 {
            return None;
        }
        let mut bytes = vec![0u8; size as usize];
        let written = WideCharToMultiByte(
            code_page,
            flags,
            wide.as_ptr(),
            length,
            bytes.as_mut_ptr(),
            size,
            null(),
            &mut used_default,
        );
        (written == size && used_default == 0).then_some(bytes)?
    };
    (from_code_page(&bytes, code_page)? == text).then_some(bytes)
}
fn push_utf16(bytes: &mut Vec<u8>, text: &str, little: bool) {
    for unit in text.encode_utf16() {
        bytes.extend(if little {
            unit.to_le_bytes()
        } else {
            unit.to_be_bytes()
        });
    }
}
pub fn encode(text: &str, encoding: Encoding) -> Result<Vec<u8>, Error> {
    // Every supported encoding needs at least one byte per four UTF-8 bytes,
    // so this bounds the work before the exact byte limit below.
    if !supported(text) || text.len() > 4 * MAX_BYTES {
        return Err(Error::Code("ConflictTextLimit"));
    }
    let mut bytes = vec![];
    match encoding {
        Encoding::Utf8 => bytes.extend_from_slice(text.as_bytes()),
        Encoding::Utf8Bom => {
            bytes.extend_from_slice(&UTF8_BOM);
            bytes.extend_from_slice(text.as_bytes());
        }
        Encoding::Utf16LittleEndianBom => {
            bytes.extend([0xff, 0xfe]);
            push_utf16(&mut bytes, text, true);
        }
        Encoding::Utf16BigEndianBom => {
            bytes.extend([0xfe, 0xff]);
            push_utf16(&mut bytes, text, false);
        }
        // A leading U+FEFF would read back as a BOM, which Git also prohibits
        // for UTF-16LE/BE.
        Encoding::Utf16LittleEndian | Encoding::Utf16BigEndian if text.starts_with('\u{feff}') => {
            return Err(Error::Code("ConflictEncodingUnrepresentable"));
        }
        Encoding::Utf16LittleEndian => push_utf16(&mut bytes, text, true),
        Encoding::Utf16BigEndian => push_utf16(&mut bytes, text, false),
        Encoding::CodePage(code_page) => {
            bytes = to_code_page(text, code_page)
                .ok_or(Error::Code("ConflictEncodingUnrepresentable"))?;
        }
    }
    if bytes.len() > MAX_BYTES {
        return Err(Error::Code("ConflictTextLimit"));
    }
    Ok(bytes)
}
pub fn has_markers(text: &str) -> bool {
    text.split('\n').any(|line| {
        ["<<<<<<<", "=======", ">>>>>>>"]
            .iter()
            .any(|marker| line.starts_with(marker))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_transport_bom_content_bom_unicode_and_mixed_line_endings() {
        let text = "\u{feff}שלום 😀\r\nsecond\nthird\rfinal";
        for encoding in [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Utf16LittleEndianBom,
            Encoding::Utf16BigEndianBom,
        ] {
            let bytes = encode(text, encoding).unwrap();
            let decoded = decode(&bytes).unwrap();
            if encoding == Encoding::Utf8 {
                // An initial UTF-8 U+FEFF is necessarily observed as a transport
                // BOM. Saving its decoded encoding still reproduces exact bytes.
                assert_eq!(decoded.encoding, Encoding::Utf8Bom);
            } else {
                assert_eq!(decoded.text, text);
                assert_eq!(decoded.encoding, encoding);
            }
            assert_eq!(encode(&decoded.text, decoded.encoding).unwrap(), bytes);
        }
    }
    #[test]
    fn bomless_utf16_is_detected_only_when_unambiguous_and_round_trips() {
        let text = "naïve שלום 😀\r\nsecond\nfinal";
        for encoding in [Encoding::Utf16LittleEndian, Encoding::Utf16BigEndian] {
            let bytes = encode(text, encoding).unwrap();
            let decoded = decode(&bytes).unwrap();
            assert_eq!((decoded.text.as_str(), decoded.encoding), (text, encoding));
            assert_eq!(encode(&decoded.text, decoded.encoding).unwrap(), bytes);
        }
        // Mostly non-ASCII text, controls, odd length or unpaired surrogates
        // are not guessed; a declared byte order still decodes the first one.
        let cyrillic = encode("Привет, мир", Encoding::Utf16LittleEndian).unwrap();
        assert!(decode(&cyrillic).is_none());
        let declared = decode_as(&cyrillic, Some(Declared::Utf16LittleEndian)).unwrap();
        assert_eq!(declared.text, "Привет, мир");
        for bytes in [
            &b"a\0\x01\0b\0c\0"[..],
            b"a\0b\0c",
            b"a\0b\0\0\xd8c\0",
            b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR",
        ] {
            assert!(decode(bytes).is_none(), "{bytes:?}");
        }
        assert_eq!(
            encode("\u{feff}x", Encoding::Utf16BigEndian)
                .unwrap_err()
                .code(),
            "ConflictEncodingUnrepresentable"
        );
        // A declared BOM-less form refuses a file that starts with a BOM.
        let marked = encode("x", Encoding::Utf16LittleEndianBom).unwrap();
        assert!(decode_as(&marked, Some(Declared::Utf16LittleEndian)).is_none());
        assert!(decode_as(b"x\0", Some(Declared::Utf16Bom)).is_none());
    }
    #[test]
    fn legacy_code_pages_round_trip_and_refuse_unrepresentable_text() {
        let bytes = b"\xcf\xf0\xe8\xe2\xe5\xf2, \xec\xe8\xf0\r\n\xb8\xa8\n";
        // Not UTF-8, so the ANSI code page decides; without one it is refused.
        assert!(decode_with(bytes, None, None).is_none());
        let decoded = decode_with(bytes, None, Some(1251)).unwrap();
        assert_eq!(decoded.text, "Привет, мир\r\nёЁ\n");
        assert_eq!(decoded.encoding, Encoding::CodePage(1251));
        assert_eq!(encode(&decoded.text, decoded.encoding).unwrap(), bytes);
        let western = decode_with(b"caf\xe9 \x80", None, Some(1252)).unwrap();
        assert_eq!(western.text, "café €");
        // Valid UTF-8 never falls back, and a declared code page wins.
        assert_eq!(
            decode_with("ё".as_bytes(), None, Some(1251))
                .unwrap()
                .encoding,
            Encoding::Utf8
        );
        let declared = declared("CP1251").unwrap();
        assert_eq!(decode_as(bytes, Some(declared)).unwrap().text, decoded.text);
        for (text, code_page) in [("日本", 1251), ("Ж", 1252), ("\u{feff}x", 1251)] {
            assert_eq!(
                encode(text, Encoding::CodePage(code_page))
                    .unwrap_err()
                    .code(),
                "ConflictEncodingUnrepresentable"
            );
        }
        // Best-fit would turn U+0100 into "A" in 1252; it is refused instead.
        assert!(encode("Ā", Encoding::CodePage(1252)).is_err());
        // Controls and undefined bytes are not guessed as text.
        assert!(decode_with(b"\xe9\x1b[0m", None, Some(1252)).is_none());
        assert!(decode_with(b"\x98\xe9", None, Some(1251)).is_none());
    }
    #[test]
    fn working_tree_encoding_names_map_to_exact_forms() {
        for (name, expected) in [
            ("utf-8", Some(Declared::Utf8)),
            ("UTF-16", Some(Declared::Utf16Bom)),
            ("UTF-16LE-BOM", Some(Declared::Utf16LittleEndianBom)),
            ("utf-16le", Some(Declared::Utf16LittleEndian)),
            ("UTF16BE", Some(Declared::Utf16BigEndian)),
            ("windows-1251", Some(Declared::CodePage(1251))),
            ("cp1252", Some(Declared::CodePage(1252))),
            ("ISO-8859-5", Some(Declared::CodePage(28595))),
            ("KOI8-R", Some(Declared::CodePage(20866))),
            ("CP65001", None),
            ("UTF-32", None),
            ("ISO-8859-12", None),
            ("cp", None),
            ("SHIFT-JIS", None),
            ("set", None),
        ] {
            assert_eq!(declared(name), expected, "{name}");
        }
        let koi = decode_as(b"\xf0\xd2\xc9\xd7\xc5\xd4", declared("KOI8-R")).unwrap();
        assert_eq!(koi.text, "Привет");
    }
    #[test]
    fn rejects_malformed_unicode_utf32_binary_lfs_and_utf16_column_overflow() {
        for bytes in [
            &[0xff][..],
            &[0xff, 0xfe, 0x00],
            &[0xff, 0xfe, 0x00, 0xd8],
            &[0xfe, 0xff, 0xdc, 0],
            &[0xff, 0xfe, 0, 0, b'a', 0, 0, 0],
            &[0, 0, 0xfe, 0xff],
            b"a\0b",
            b"version https://git-lfs.github.com/spec/v1\n",
        ] {
            assert!(decode_with(bytes, None, None).is_none(), "{bytes:?}");
        }
        assert!(encode(&"😀".repeat(8193), Encoding::Utf8).is_err());
        assert!(encode(&"x\n".repeat(20001), Encoding::Utf8).is_err());
        assert!(has_markers("valid\r\n<<<<<<< branch\ninvalid"));
        assert!(!has_markers("literal <<<<<<< inside a line\n"));
    }
    #[test]
    fn byte_limit_includes_bom_and_saved_encoding() {
        let line = format!("{}\n", "x".repeat(4095));
        let exact = line.repeat(128);
        assert_eq!(encode(&exact, Encoding::Utf8).unwrap().len(), MAX_BYTES);
        assert_eq!(
            encode(&exact, Encoding::CodePage(1252)).unwrap().len(),
            MAX_BYTES
        );
        assert!(encode(&exact, Encoding::Utf8Bom).is_err());
        assert!(encode(&exact, Encoding::Utf16LittleEndianBom).is_err());
        assert!(encode(&exact, Encoding::Utf16LittleEndian).is_err());
        let utf16_exact = &exact[..MAX_BYTES / 2 - 1];
        assert_eq!(
            encode(utf16_exact, Encoding::Utf16LittleEndianBom)
                .unwrap()
                .len(),
            MAX_BYTES
        );
        let bomless = &exact[..MAX_BYTES / 2];
        assert_eq!(
            encode(bomless, Encoding::Utf16BigEndian).unwrap().len(),
            MAX_BYTES
        );
        let mut over = encode(&exact, Encoding::CodePage(1252)).unwrap();
        over.push(0xe9);
        assert!(decode_with(&over, None, Some(1252)).is_none());
    }
}
