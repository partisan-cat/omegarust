// SPDX-License-Identifier: GPL-3.0-or-later
//! How wide a text is in its font, and how it is broken into the lines of a box. Works with the font's file, whatever
//! fonts the computer has.
//!
//! Follows the Java version of OmegaQ (`TextMeasurer`), with these differences: a word that is wider than the box is
//! too wide, where Java cuts it; a space at the end of a line that was broken takes no room; and it says which letters
//! the font does not have.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use harfrust::{Feature, FontRef, ShapeOptions, ShaperData, Tag as Name, UnicodeBuffer};
use icu_segmenter::{LineSegmenter, LineSegmenterBorrowed, options::LineBreakOptions};
use unicode_script::{Script, UnicodeScript as _};

use super::{Limits, Room, Style};
use crate::{
    Language, Text,
    text::{PLACE, Piece, is_direction},
};

/// What was measured before is kept, so many texts of it.
const KEPT: usize = 20_000;

/// So little too much is only the arithmetic, in pixels.
const SLACK: f64 = 0.01;

/// The largest font file that is read.
const LARGEST: u64 = 100 << 20;

/// What a translation takes in its box.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Measure {
    /// Of the widest line, in pixels.
    pub width: u32,
    pub lines: u32,
    pub max_width: Option<u32>,
    pub max_lines: Option<u32>,
    /// Where in the characters of the text the box is full, if it is too long.
    pub cut: Option<usize>,
    /// Letters that the font does not have.
    pub lacks: Vec<char>,
}

impl Measure {
    /// So many pixels too wide.
    #[must_use]
    pub fn over_by(&self) -> u32 {
        self.max_width
            .map_or(0, |max| self.width.saturating_sub(max))
    }

    /// So many lines too many.
    #[must_use]
    pub fn over_lines(&self) -> u32 {
        self.max_lines
            .map_or(0, |max| self.lines.saturating_sub(max))
    }

    #[must_use]
    pub fn is_over(&self) -> bool {
        self.over_by() > 0 || self.over_lines() > 0
    }
}

/// What came out of measuring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Measured {
    Known(Measure),
    /// The project has no style of this name.
    NoStyle(String),
    /// The font of this style is not there or cannot be read: the style's name and the font.
    NoFont(String, String),
}

struct Font {
    bytes: Vec<u8>,
    shaper: ShaperData,
    /// So many units are the size.
    units: f64,
}

impl Font {
    fn open(path: &Path) -> Option<Self> {
        if std::fs::metadata(path).ok()?.len() > LARGEST {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let font = FontRef::from_index(&bytes, 0).ok()?;
        let shaper = ShaperData::new(&font);
        let units = shaper.shaper(&font).build().units_per_em();
        (units > 0).then(|| Self {
            shaper,
            units: f64::from(units),
            bytes,
        })
    }
}

/// The file of a font: as it is written, or by its name in one of the folders or in `fonts` there.
pub(super) fn find(font: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    let path = Path::new(font.trim());
    if path.is_absolute() && path.is_file() {
        return Some(path.to_owned());
    }
    // the path may be of another system
    let name = font.trim().rsplit(['/', '\\']).next()?;
    if name.is_empty() || name.contains(':') || name == ".." {
        return None;
    }
    let all = folders
        .iter()
        .flat_map(|f| [f.join(name), f.join("fonts").join(name)]);
    all.into_iter().find(|p| p.is_file())
}

/// The style's place, the width, and the text.
type Key = (usize, Option<u32>, String);

/// Measures translations into one language.
pub struct Measurer {
    styles: Vec<(Style, Option<Font>)>,
    breaks: LineSegmenterBorrowed<'static>,
    known: Mutex<HashMap<Key, Measure>>,
}

impl std::fmt::Debug for Measurer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Measurer({} styles)", self.styles.len())
    }
}

/// A text without its tags, and where each of its characters is in the text with them. A tag for a line break breaks
/// the line.
fn plain(text: &Text) -> (String, Vec<usize>) {
    let (mut out, mut places) = (String::new(), Vec::new());
    let mut at = 0;
    for piece in text.pieces() {
        match piece {
            Piece::Chars(s) => {
                for (i, c) in s.char_indices() {
                    if !is_direction(c) && c != '\r' {
                        out.push(c);
                        places.extend(std::iter::repeat_n(at + i, c.len_utf8()));
                    }
                }
                at += s.len();
            }
            Piece::Tag(t) => {
                let code = t.code.trim_start_matches(['<', '/']);
                let line = matches!(code.get(..2), Some(b) if b.eq_ignore_ascii_case("br"))
                    && !code[2..].starts_with(char::is_alphanumeric);
                if t.is_break() || t.code == r"\n" || t.code == r"\r\n" || line {
                    out.push('\n');
                    places.push(at);
                }
                at += PLACE.len_utf8();
            }
        }
    }
    (out, places)
}

/// The text in pieces of one script: letters are only joined with others of theirs.
fn scripts(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut now) = (0, Script::Common);
    for (i, c) in text.char_indices() {
        let script = c.script();
        if matches!(script, Script::Common | Script::Inherited | Script::Unknown) || script == now {
            continue;
        }
        if now != Script::Common {
            out.push(&text[start..i]);
            start = i;
        }
        now = script;
    }
    out.push(&text[start..]);
    out
}

impl Measurer {
    /// Reads the fonts of the styles for a language. `folders` are where they may be.
    #[must_use]
    pub fn open(limits: &Limits, language: &Language, folders: &[PathBuf]) -> Self {
        let styles = limits.styles.iter().map(|s| {
            let font = find(s.font_for(language), folders).and_then(|p| Font::open(&p));
            let font_name = s.font_for(language).to_owned();
            let style = Style {
                font: font_name,
                ..s.clone()
            };
            (style, font)
        });
        Self {
            styles: styles.collect(),
            breaks: LineSegmenter::new_auto(LineBreakOptions::default()),
            known: Mutex::default(),
        }
    }

    /// The styles without a font that can be used: their names and the fonts.
    pub fn without_font(&self) -> impl Iterator<Item = (&str, &str)> {
        let missing = self.styles.iter().filter(|(_, f)| f.is_none());
        missing.map(|(s, _)| (s.name.as_str(), s.font.as_str()))
    }

    /// Measures a text; `None` when nothing says where it is shown, or there are no styles.
    #[must_use]
    pub fn measure(&self, text: &Text, room: &Room) -> Option<Measured> {
        if room.is_empty() || self.styles.is_empty() {
            return None;
        }
        let at = match &room.style {
            None => 0,
            Some(name) => {
                let same = |(s, _): &(Style, _)| super::same(&s.name, name);
                match self.styles.iter().position(same) {
                    Some(at) => at,
                    None => return Some(Measured::NoStyle(name.clone())),
                }
            }
        };
        let (style, font) = &self.styles[at];
        let Some(font) = font else {
            return Some(Measured::NoFont(style.name.clone(), style.font.clone()));
        };
        let (chars, places) = plain(text);
        let key = (at, room.width, chars);
        let lock = || self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let known = lock().get(&key).cloned();
        let mut out = known.unwrap_or_else(|| {
            let new = self.lay_out(&key.2, style, font, room.width.or(style.width));
            let mut known = lock();
            if known.len() >= KEPT {
                known.clear();
            }
            known.insert(key, new.clone());
            new
        });
        // in the text with its tags
        out.cut = out.cut.and_then(|cut| places.get(cut).copied());
        Some(Measured::Known(out))
    }

    /// How far each byte of a line moves the next letter, in pixels.
    fn advances(line: &str, style: &Style, font: &Font, lacks: &mut Vec<char>) -> Vec<f64> {
        let mut out = vec![0.; line.len()];
        let Ok(file) = FontRef::from_index(&font.bytes, 0) else {
            return out;
        };
        let shaper = font.shaper.shaper(&file).build();
        // as in Java: letters are neither moved closer nor joined into one, unless the script needs it
        let off = [b"kern", b"liga", b"clig"].map(|f| Feature::new(Name::new(f), 0, ..));
        let scale = f64::from(style.size) / font.units;
        let mut start = 0;
        for piece in scripts(line) {
            let mut buffer = UnicodeBuffer::new();
            buffer.push_str(piece);
            buffer.guess_segment_properties();
            let glyphs = shaper.shape(buffer, ShapeOptions::new().features(&off));
            for (glyph, place) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
                let at = start + glyph.cluster as usize;
                out[at] += f64::from(place.x_advance) * scale;
                if glyph.glyph_id == 0
                    && let Some(c) = line[at..].chars().next()
                    && !c.is_whitespace()
                    && !lacks.contains(&c)
                {
                    lacks.push(c);
                }
            }
            start += piece.len();
        }
        out
    }

    fn lay_out(&self, text: &str, style: &Style, font: &Font, max_width: Option<u32>) -> Measure {
        let mut out = Measure {
            max_width,
            max_lines: style.lines,
            ..Measure::default()
        };
        if text.is_empty() {
            return out;
        }
        let most = max_width.map_or(f64::INFINITY, f64::from);
        let broken = max_width.is_some() && style.lines != Some(1);
        let mut widest = 0.;
        let mut begins = 0;
        for paragraph in text.split('\n') {
            let advances = Self::advances(paragraph, style, font, &mut out.lacks);
            let mut line = |from: usize, to: usize| {
                let mut width = 0.;
                for (i, a) in advances[from..to].iter().enumerate() {
                    width += a;
                    if width > most + SLACK {
                        out.cut.get_or_insert(begins + from + i);
                    }
                }
                widest = f64::max(widest, width);
                if style.lines == Some(out.lines) {
                    // the first line that has no place
                    let here = begins + from;
                    out.cut = Some(out.cut.map_or(here, |c| c.min(here)));
                }
                out.lines += 1;
            };
            if broken {
                let seen = |from: usize, to: usize| {
                    let end = from + paragraph[from..to].trim_end().len();
                    (advances[from..end].iter().sum::<f64>(), end)
                };
                let (mut from, mut last) = (0, 0);
                for to in self.breaks.segment_str(paragraph).skip(1) {
                    if last > from && seen(from, to).0 > most + SLACK {
                        line(from, seen(from, last).1);
                        from = last;
                    }
                    last = to;
                }
                line(from, seen(from, paragraph.len()).1);
            } else {
                line(0, paragraph.len());
            }
            begins += paragraph.len() + 1;
        }
        // a box is not wider than 4 billion pixels
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            out.width = (widest - SLACK).ceil().max(0.) as u32;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TagKind;

    /// A font made for this: 1000 units, "a" and "b" are 500 wide, "m" 1000, "i", ".", "-" and a space 250.
    fn folder() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data")
    }

    fn measurer(width: Option<u32>, lines: Option<u32>) -> Measurer {
        let style = |name: &str, font: &str| Style {
            name: name.into(),
            font: font.into(),
            size: 20,
            width,
            lines,
            ..Style::default()
        };
        let limits = Limits {
            styles: vec![
                style("Test", r"C:\fonts\test.ttf"),
                style("Other", "none.ttf"),
            ],
            rules: Vec::new(),
        };
        Measurer::open(&limits, &"es".parse().unwrap(), &[folder()])
    }

    fn known(m: &Measurer, text: &Text) -> Measure {
        let room = Room {
            style: Some("test".into()),
            width: None,
        };
        match m.measure(text, &room) {
            Some(Measured::Known(m)) => m,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_line_is_as_wide_as_its_letters() {
        let m = measurer(Some(50), Some(1));
        // 10 + 10 + 5 + 20
        let one = known(&m, &"ab m".into());
        assert_eq!((one.width, one.lines, one.over_by()), (45, 1, 0));
        assert!(!one.is_over() && one.cut.is_none() && one.lacks.is_empty());
        let two = known(&m, &"ab mam".into());
        assert_eq!((two.width, two.over_by()), (75, 25));
        // "ab ma" is 55
        assert_eq!(two.cut, Some(4));
        assert_eq!(known(&m, &"abñ".into()).lacks, ['ñ']);
        assert_eq!(known(&m, &"a\nb".into()).over_lines(), 1);
        assert_eq!(known(&m, &"".into()).lines, 0);
    }

    #[test]
    fn a_text_is_broken_into_lines() {
        let m = measurer(Some(50), Some(2));
        // the space where a line ends takes no room
        let two = known(&m, &"mmi mm".into());
        assert_eq!((two.width, two.lines, two.cut), (45, 2, None));
        let three = known(&m, &"mm mm mm".into());
        assert_eq!(
            (three.lines, three.over_lines(), three.cut),
            (3, 1, Some(6))
        );
        // a word that does not fit is not cut
        let long = known(&m, &"a mmm".into());
        assert_eq!((long.width, long.lines, long.over_by()), (60, 2, 10));
        assert_eq!(long.cut, Some(4));
        assert_eq!(known(&m, &"mm\n\nmm".into()).lines, 3);
    }

    #[test]
    fn tags_take_no_room_but_line_breaks_do() {
        let m = measurer(Some(50), Some(1));
        let mut text = Text::from("ab");
        text.push_tag(TagKind::Marked, "<b>");
        text.push_str("mm");
        let one = known(&m, &text);
        assert_eq!((one.width, one.cut), (60, Some("ab\u{FFFC}m".len())));
        for (code, lines) in [
            (r"\n", 2),
            ("<br/>", 2),
            ("</BR>", 2),
            ("<broken>", 1),
            ("{n}", 1),
        ] {
            let mut text = Text::from("a");
            text.push_tag(TagKind::Marked, code);
            text.push_str("b");
            assert_eq!(known(&m, &text).lines, lines, "{code}");
        }
    }

    #[test]
    fn what_cannot_be_measured_is_said() {
        let m = measurer(None, None);
        let room = |style: &str| Room {
            style: Some(style.into()),
            width: None,
        };
        let of = |room| m.measure(&"a".into(), &room);
        assert_eq!(of(room("X")), Some(Measured::NoStyle("X".into())));
        let no_font = Measured::NoFont("Other".into(), "none.ttf".into());
        assert_eq!(of(room("other")), Some(no_font));
        assert_eq!(of(Room::default()), None);
        // a width alone is for the first style
        let width = Room {
            style: None,
            width: Some(5),
        };
        let Some(Measured::Known(one)) = of(width) else {
            panic!()
        };
        assert_eq!((one.over_by(), one.cut), (5, Some(0)));
        assert_eq!(
            m.without_font().collect::<Vec<_>>(),
            [("Other", "none.ttf")]
        );
    }

    #[test]
    fn a_line_can_break_where_a_language_has_no_spaces() {
        let m = measurer(Some(40), None);
        // the font has none of these letters, but the lines are broken: each is 12 wide
        assert_eq!(known(&m, &"請按按鈕開始".into()).lines, 2);
        assert!(known(&m, &"กดปุ่มเพื่อเริ่มเกมใหม่".into()).lines > 2);
    }
}
