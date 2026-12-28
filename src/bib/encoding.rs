//! Decoding of `.bib` files that are not UTF-8.

use anyhow::{bail, Result};

/// The text of a `.bib` file, and whether it had to be converted to UTF-8.
///
/// A file that is not valid UTF-8 is read as Windows-1252, which includes
/// Latin-1, and its JabRef `% Encoding:` line is changed to match the UTF-8
/// that a save writes. Encodings that can't be read this way are an error.
pub fn decode(bytes: Vec<u8>) -> Result<(String, bool)> {
    let bytes = match String::from_utf8(bytes) {
        Ok(text) => return Ok((text, false)),
        Err(error) => error.into_bytes(),
    };
    if bytes.contains(&0) {
        bail!("the file is not UTF-8 text (UTF-16?); convert it to UTF-8 first");
    }
    let declared = declared_encoding(&bytes);
    let name: String = declared
        .iter()
        .flat_map(|range| bytes[range.clone()].iter())
        .filter(|b| b.is_ascii_alphanumeric())
        .map(|b| b.to_ascii_lowercase() as char)
        .collect();
    let mut text = String::with_capacity(bytes.len());
    let rest = match &declared {
        Some(range) => {
            text.push_str(&windows_1252(&bytes[..range.start]));
            text.push_str("UTF-8");
            &bytes[range.end..]
        }
        None => &bytes[..],
    };
    match name.as_str() {
        "cp1252" | "windows1252" | "iso88591" | "latin1" | "ansi" => {
            text.push_str(&windows_1252(rest));
        }
        // No usable declaration: keep what is valid UTF-8, so that one stray
        // byte does not garble the accents in the rest of the file.
        "" | "utf8" | "ascii" | "usascii" => {
            for chunk in rest.utf8_chunks() {
                text.push_str(chunk.valid());
                text.push_str(&windows_1252(chunk.invalid()));
            }
        }
        _ => bail!("the file is encoded as {name}, not UTF-8; convert it to UTF-8 first"),
    }
    Ok((text, true))
}

/// Where the first lines name the encoding, as in `% Encoding: Cp1252`.
fn declared_encoding(bytes: &[u8]) -> Option<std::ops::Range<usize>> {
    const LABEL: &[u8] = b"encoding:";
    let mut start = 0;
    for line in bytes.split(|&b| b == b'\n').take(5) {
        if line.trim_ascii_start().starts_with(b"%") {
            if let Some(at) = line
                .windows(LABEL.len())
                .position(|w| w.eq_ignore_ascii_case(LABEL))
            {
                let value = &line[at + LABEL.len()..];
                let from = start + at + LABEL.len() + value.len() - value.trim_ascii_start().len();
                return Some(from..from + value.trim_ascii().len());
            }
        }
        start += line.len() + 1;
    }
    None
}

fn windows_1252(bytes: &[u8]) -> String {
    // 0x80..=0x9F; bytes without a meaning become the control character.
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9f => HIGH[usize::from(b - 0x80)],
            _ => char::from(b),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn decoded(bytes: &[u8]) -> (String, bool) {
        decode(bytes.to_vec()).unwrap()
    }

    #[test]
    fn utf8_is_unchanged() {
        let text = "% Encoding: Cp1252\n@Misc{é}";
        assert_eq!(decoded(text.as_bytes()), (text.to_string(), false));
    }

    #[test]
    fn windows_1252_and_latin_1_are_converted() {
        assert_eq!(
            decoded(b"% Encoding: ISO8859_1\r\n@Misc{M\xfcller \x96 \xc3\xa9}"),
            ("% Encoding: UTF-8\r\n@Misc{Müller – Ã©}".to_string(), true)
        );
        assert_eq!(decoded(b"M\xfcller"), ("Müller".to_string(), true));
    }

    #[test]
    fn a_stray_byte_leaves_valid_utf8_alone() {
        assert_eq!(decoded(b"\xc3\xa9 \xe9"), ("é é".to_string(), true));
    }

    #[test]
    fn other_encodings_are_refused() {
        for bytes in [&b"% Encoding: ISO8859_2\n\xe6"[..], b"\xff\xfe@\0M\0"] {
            assert!(decode(bytes.to_vec()).is_err(), "{bytes:?}");
        }
    }
}
