// SPDX-License-Identifier: GPL-3.0-or-later
//! Plain text. An empty line ends a paragraph, or every line does.
//!
//! The rules come from OmegaT (`TextFilter`):
//! Copyright (C) 2000-2006 Keith Godfrey and Maxym Mykhalchuk
//!               2008 Alex Buloichik, 2012 Didier Briel

use std::ops::Range;

use super::{Changes, Options, Unit, edited, encoding::Decoded, fields::replaced, normal};
use crate::{Result, Text};

pub(super) fn decode(bytes: &[u8], options: &Options) -> Result<Decoded> {
    Decoded::new(bytes, options.encoding.as_deref())
}

fn paragraphs(text: &str, each_line: bool) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut open: Option<Range<usize>> = None;
    let mut at = 0;
    while at < text.len() {
        let end = text[at..].find(['\n', '\r']).map_or(text.len(), |e| at + e);
        let next = if text[end..].starts_with("\r\n") {
            end + 2
        } else {
            (end + 1).min(text.len())
        };
        let line = at..end;
        at = next;
        if text[line.clone()].trim().is_empty() {
            // only white space: an end of paragraph too, unless it is in the middle of one
            if line.is_empty() || open.is_none() {
                out.extend(open.take());
            }
        } else if let Some(open) = open.as_mut().filter(|_| !each_line) {
            open.end = line.end;
        } else {
            out.extend(open.replace(line));
        }
    }
    out.extend(open);
    out
}

/// The paragraphs, and where each one is.
type Units = Vec<(Unit, Range<usize>)>;

fn scan(bytes: &[u8], options: &Options) -> Result<(Decoded, Units)> {
    let file = decode(bytes, options)?;
    let units = paragraphs(&file.text, options.each_line)
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let source = Text::from(normal(&file.text[r.clone()]).as_str());
            let unit = Unit {
                key: (i + 1).to_string(),
                source,
                ..Unit::default()
            };
            (unit, r)
        })
        .collect();
    Ok((file, units))
}

pub(super) fn read(bytes: &[u8], options: &Options) -> Result<Vec<Unit>> {
    Ok(scan(bytes, options)?
        .1
        .into_iter()
        .map(|(u, _)| u)
        .collect())
}

pub(super) fn write(bytes: &[u8], options: &Options, changes: &Changes) -> Result<Vec<u8>> {
    let (file, units) = scan(bytes, options)?;
    let crlf = |s: &str| s.contains("\r\n");
    let all_crlf = crlf(&file.text);
    let edits = units
        .into_iter()
        .filter_map(|(unit, place)| {
            let new = replaced(&unit, changes)?.written();
            let old = &file.text[place.clone()];
            // its line ends, else those of the file
            let new = if crlf(old) || !old.contains('\n') && all_crlf {
                new.replace('\n', "\r\n")
            } else {
                new
            };
            Some((place, new))
        })
        .collect();
    file.encode(&edited(&file.text, edits))
}

#[cfg(test)]
mod tests {
    use super::super::{Format, tests::fill};
    use super::*;

    #[test]
    fn paragraphs_and_lines() {
        let s = b"\r\n  One.\r\nTwo.\r\n \r\nThree.\r\n\r\n\r\nFour";
        let texts = |each_line| {
            let options = Options {
                each_line,
                ..Options::default()
            };
            let units = read(s, &options).unwrap();
            units.iter().map(|u| u.source.spelled()).collect::<Vec<_>>()
        };
        assert_eq!(texts(false), ["  One.\nTwo.\n \nThree.", "Four"]);
        assert_eq!(texts(true), ["  One.", "Two.", "Three.", "Four"]);
        assert_eq!(
            fill(Format::Text, s, &["a\nb", "c\nd"]),
            b"\r\na\r\nb\r\n\r\n\r\nc\r\nd"
        );
    }
}
