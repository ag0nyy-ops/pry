// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! Text encodings for the editor. A file is saved in the encoding it was
//! opened in: UTF-8 (with or without BOM), UTF-16 with BOM, or Windows-1252
//! for older single-byte files. Line endings are left exactly as they are.

/// How a file's bytes map to characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Latin,
}

impl Encoding {
    /// Shown in the editor's status line when it isn't plain UTF-8.
    pub fn label(self) -> Option<&'static str> {
        match self {
            Encoding::Utf8 => None,
            Encoding::Utf8Bom => Some("utf-8 bom"),
            Encoding::Utf16Le => Some("utf-16 le"),
            Encoding::Utf16Be => Some("utf-16 be"),
            Encoding::Latin => Some("windows-1252"),
        }
    }
}

/// Windows-1252's 0x80..=0x9F. The five unassigned bytes map to the control
/// character with the same number, so every byte survives a round trip.
const C1: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
];

/// Single-byte text that isn't UTF-8: no NUL and almost no control bytes.
pub fn looks_like_legacy(bytes: &[u8]) -> bool {
    let mut bad = 0usize;
    for &b in bytes {
        if b == 0 {
            return false;
        }
        if b < 0x20 && !matches!(b, b'\n' | b'\r' | b'\t' | 0x0C | 0x1B) {
            bad += 1;
        }
    }
    !bytes.is_empty() && bad * 1000 <= bytes.len()
}

/// The text and its encoding, or `None` for bytes that aren't text. A `None`
/// file is never written back.
pub fn decode(bytes: &[u8]) -> Option<(String, Encoding)> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return std::str::from_utf8(rest).ok().map(|s| (s.to_string(), Encoding::Utf8Bom));
    }
    for (bom, enc) in [([0xFF, 0xFE], Encoding::Utf16Le), ([0xFE, 0xFF], Encoding::Utf16Be)] {
        if let Some(rest) = bytes.strip_prefix(&bom) {
            if rest.len() % 2 != 0 {
                return None;
            }
            let units = rest.chunks_exact(2).map(|c| {
                let pair = [c[0], c[1]];
                if enc == Encoding::Utf16Le { u16::from_le_bytes(pair) } else { u16::from_be_bytes(pair) }
            });
            // An unpaired surrogate can't be written back, so it isn't text.
            let s: String = char::decode_utf16(units).collect::<Result<_, _>>().ok()?;
            return (!s.contains('\0')).then_some((s, enc));
        }
    }
    match std::str::from_utf8(bytes) {
        // NUL bytes mean a binary file that happens to be valid UTF-8.
        Ok(s) => (!bytes.contains(&0)).then(|| (s.to_string(), Encoding::Utf8)),
        Err(_) => looks_like_legacy(bytes).then(|| {
            let s = bytes.iter().map(|&b| if (0x80..0xA0).contains(&b) { C1[b as usize - 0x80] } else { b as char }).collect();
            (s, Encoding::Latin)
        }),
    }
}

/// Bytes for `chunks` of text in `enc`. Fails when a character doesn't exist
/// in the file's encoding, rather than writing something else.
pub fn encode<'a>(chunks: impl Iterator<Item = &'a str>, enc: Encoding) -> Result<Vec<u8>, String> {
    let mut out = match enc {
        Encoding::Utf8 | Encoding::Latin => Vec::new(),
        Encoding::Utf8Bom => vec![0xEF, 0xBB, 0xBF],
        Encoding::Utf16Le => vec![0xFF, 0xFE],
        Encoding::Utf16Be => vec![0xFE, 0xFF],
    };
    for chunk in chunks {
        match enc {
            Encoding::Utf8 | Encoding::Utf8Bom => out.extend_from_slice(chunk.as_bytes()),
            Encoding::Utf16Le => chunk.encode_utf16().for_each(|u| out.extend_from_slice(&u.to_le_bytes())),
            Encoding::Utf16Be => chunk.encode_utf16().for_each(|u| out.extend_from_slice(&u.to_be_bytes())),
            Encoding::Latin => {
                for c in chunk.chars() {
                    let n = c as u32;
                    let b = if n < 0x80 || (0xA0..=0xFF).contains(&n) {
                        n as u8
                    } else if let Some(i) = C1.iter().position(|&x| x == c) {
                        0x80 + i as u8
                    } else {
                        return Err(format!("this file is windows-1252, which has no '{c}'. Remove it to save"));
                    };
                    out.push(b);
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(bytes: &[u8], want: Encoding) {
        let (s, enc) = decode(bytes).unwrap();
        assert_eq!(enc, want);
        assert_eq!(encode(std::iter::once(s.as_str()), enc).unwrap(), bytes);
    }

    #[test]
    fn every_encoding_round_trips() {
        round_trip(b"a=1\r\nb=2\n", Encoding::Utf8);
        round_trip(b"\xEF\xBB\xBFhi\r\n", Encoding::Utf8Bom);
        round_trip(b"\xFF\xFEh\0i\0\r\0\n\0", Encoding::Utf16Le);
        round_trip(b"\xFE\xFF\0h\0i", Encoding::Utf16Be);
        round_trip(b"caf\xE9 \x80 \x93quoted\x94 \x81\r\n", Encoding::Latin);
    }

    #[test]
    fn binary_is_not_text() {
        assert!(decode(b"\x7fELF\x02\x01\x01\0\0\0\xff").is_none());
        assert!(decode(b"looks ok\0but has a nul").is_none());
        assert!(decode(&[0xFF, 0xFE, 0x41]).is_none());
    }

    #[test]
    fn a_character_the_encoding_lacks_is_refused() {
        assert!(encode(std::iter::once("\u{4E2D}"), Encoding::Latin).is_err());
    }
}
