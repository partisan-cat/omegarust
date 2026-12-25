// SPDX-License-Identifier: GPL-3.0-or-later
//! The characters of a file, and back to the same bytes.

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};

use crate::{Error, Result};

/// A file's text, and how it was written.
#[derive(Debug, Clone)]
pub struct Decoded {
    pub text: String,
    encoding: &'static Encoding,
    bom: bool,
}

impl Decoded {
    /// Reads the bytes: by their byte order mark, else as `declared` says, else as UTF-8.
    ///
    /// # Errors
    /// When the encoding is unknown or the bytes are not valid in it.
    pub fn new(bytes: &[u8], declared: Option<&str>) -> Result<Self> {
        let (encoding, bom) = match Encoding::for_bom(bytes) {
            Some((e, len)) => (e, len),
            None => (
                match declared {
                    // no byte order mark: it cannot be what "UTF-16" says
                    Some(name) if !name.to_ascii_lowercase().starts_with("utf-16") => {
                        Encoding::for_label(name.trim().as_bytes())
                            .ok_or_else(|| Error::new("encoding.unknown", &[&name]))?
                    }
                    _ => UTF_8,
                },
                0,
            ),
        };
        let text = encoding
            .decode_without_bom_handling_and_without_replacement(&bytes[bom..])
            .ok_or_else(|| Error::new("encoding.wrong", &[&encoding.name()]))?
            .into_owned();
        let out = Self {
            text,
            encoding,
            bom: bom > 0,
        };
        // what cannot come back the same is not taken in
        if out.encode(&out.text).ok().as_deref() != Some(bytes) {
            return Err(Error::new("encoding.wrong", &[&encoding.name()]));
        }
        Ok(out)
    }

    /// The bytes for a text, in the file's own encoding.
    ///
    /// # Errors
    /// When the encoding has no such character; the message names it.
    pub fn encode(&self, text: &str) -> Result<Vec<u8>> {
        if self.encoding == UTF_16LE || self.encoding == UTF_16BE {
            let little = self.encoding == UTF_16LE;
            let units = self
                .bom
                .then_some(0xFEFF)
                .into_iter()
                .chain(text.encode_utf16());
            return Ok(units
                .flat_map(|u| {
                    if little {
                        u.to_le_bytes()
                    } else {
                        u.to_be_bytes()
                    }
                })
                .collect());
        }
        let mut out = if self.bom {
            "\u{FEFF}".as_bytes().to_vec()
        } else {
            Vec::new()
        };
        if self.encoding == UTF_8 {
            out.extend_from_slice(text.as_bytes());
            return Ok(out);
        }
        let (bytes, _, missing) = self.encoding.encode(text);
        if missing {
            let c = text.chars().find(|c| !self.has(*c)).unwrap_or('?');
            return Err(Error::new("encoding.missing", &[&self.encoding.name(), &c]));
        }
        out.extend_from_slice(&bytes);
        Ok(out)
    }

    /// Whether the file's encoding has a character.
    #[must_use]
    pub fn has(&self, c: char) -> bool {
        c.is_ascii()
            || self.encoding.output_encoding() != self.encoding
            || self.encoding == UTF_8
            || !self.encoding.encode(c.encode_utf8(&mut [0; 4])).2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_bytes_come_back() {
        let utf16: Vec<u8> = "\u{FEFF}añ😀"
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        for (bytes, declared, text) in [
            (&b"a\xC3\xB1"[..], None, "añ"),
            (b"\xEF\xBB\xBFa", Some("ISO-8859-1"), "a"),
            (b"a\xF1", Some("ISO8859-1"), "añ"),
            (&utf16, None, "añ😀"),
            (b"a", Some("UTF-16"), "a"),
            (b"\x82\xA0", Some("Shift_JIS"), "あ"),
        ] {
            let d = Decoded::new(bytes, declared).unwrap();
            assert_eq!(d.text, text);
            assert_eq!(d.encode(&d.text).unwrap(), bytes);
        }
    }

    #[test]
    fn what_does_not_fit_is_said() {
        assert_eq!(
            Decoded::new(b"\xFF", None).unwrap_err().key,
            "encoding.wrong"
        );
        assert_eq!(
            Decoded::new(b"a", Some("klingon")).unwrap_err().key,
            "encoding.unknown"
        );
        let d = Decoded::new(b"a", Some("ISO-8859-1")).unwrap();
        assert!(d.has('ñ') && !d.has('字'));
        assert_eq!(d.encode("ñ字").unwrap_err().with, ["windows-1252", "字"]);
    }
}
