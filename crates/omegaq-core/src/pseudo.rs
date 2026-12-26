// SPDX-License-Identifier: GPL-3.0-or-later
//! Pseudo-translation: made-up translations that show, before anybody translates, whether the translated files are
//! built well, whether they show accented letters, and where a longer text has no room.
//!
//! Letters become ones that look alike, the text gets longer, and brackets show where each segment starts and ends:
//! one that was cut has no closing bracket. Tags, numbers, placeholders and addresses stay, so that the files still
//! work. The same as in OmegaQ's Java version (`PseudoTranslation`).

use crate::{Result, Text, segmentation::Pattern, text::Piece};

/// How to make them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pseudo {
    /// Letters with accents, to try the encoding and the fonts.
    pub accents: bool,
    /// How much longer, in hundredths.
    pub longer: u32,
    /// Each segment between brackets.
    pub brackets: bool,
}

impl Default for Pseudo {
    fn default() -> Self {
        Self {
            accents: true,
            longer: 30,
            brackets: true,
        }
    }
}

/// The most that a text can get longer.
pub const LONGEST: u32 = 200;
const FILLER: &str = "~";

const PLAIN: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
const ACCENTED: &str = "åƀçðéƒĝĥîĵķļɱñöþǫŕšţûṽŵẋýžÅƁÇÐÉƑĜĤÎĴĶĻṀÑÖÞǪŔŠŢÛṼŴẊÝŽ";

/// What stays besides the tags: placeholders, escapes, entities, addresses, numbers.
const KEEP: &str = concat!(
    r"%(?:\d+\$)?[-+#0]*\d*(?:\.\d+)?[a-zA-Z@%]",
    r"|\{[^{}\s]*\}|\$\{[^}]*\}|\\[a-zA-Z]|&#?[a-zA-Z0-9]+;",
    r"|(?:https?|ftp)://\S+|www\.\S+|[\w.+-]+@[\w-]+(?:\.[\w-]+)+|\d+"
);

/// Makes them.
pub struct Maker {
    how: Pseudo,
    keep: Pattern,
}

impl Maker {
    /// # Errors
    /// Never: the pattern is a valid one.
    pub fn new(how: Pseudo) -> Result<Self> {
        Ok(Self {
            how,
            keep: Pattern::new(KEEP)?,
        })
    }

    /// The pseudo-translation of a source.
    #[must_use]
    pub fn of(&self, source: &Text) -> Text {
        let chars = source.chars();
        if chars.trim().is_empty() {
            return source.clone();
        }
        let start = chars.len() - chars.trim_start().len();
        let end = chars.trim_end().len();
        let mut out = source.slice(0..start);
        if self.how.brackets {
            out.push_str("[");
        }
        let mut counted = 0_usize;
        for piece in source.slice(start..end).pieces() {
            let s = match piece {
                Piece::Tag(t) => {
                    out.push_numbered(t.kind, &t.code, t.number);
                    continue;
                }
                Piece::Chars(s) => s,
            };
            let mut at = 0;
            let kept = self
                .keep
                .find_all(s)
                .into_iter()
                .chain([(s.len(), s.len())]);
            for (from, to) in kept {
                let mut new = String::new();
                for c in s.get(at..from).unwrap_or_default().chars() {
                    let place = PLAIN.find(c).filter(|_| self.how.accents);
                    new.push(place.and_then(|i| ACCENTED.chars().nth(i)).unwrap_or(c));
                    counted += usize::from(!c.is_whitespace());
                }
                out.push_str(&new);
                out.push_str(s.get(from..to).unwrap_or_default());
                at = to;
            }
        }
        let percent = usize::try_from(self.how.longer.min(LONGEST)).unwrap_or_default();
        out.push_str(&FILLER.repeat((counted * percent).div_ceil(100)));
        if self.how.brackets {
            out.push_str("]");
        }
        out.push_text(&source.slice(end..chars.len()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TagKind;

    fn of(source: &Text, how: Pseudo) -> String {
        Maker::new(how).unwrap().of(source).spelled()
    }

    #[test]
    fn as_in_java() {
        assert_eq!(PLAIN.chars().count(), ACCENTED.chars().count());
        let all = Pseudo::default();
        let mut t = Text::from("Press ");
        t.push_tag(TagKind::Open, "<b>");
        t.push_str("OK");
        assert_eq!(of(&t, all), "[Þŕéšš <g1>ÖĶ~~~]");
        assert_eq!(of(&"  a 12 {0} %s\n".into(), all), "  [å 12 {0} %s~]\n");
        assert_eq!(
            of(&"See https://a.b/c or me@x.org".into(), all),
            "[Šéé https://a.b/c öŕ me@x.org~~]"
        );
        assert_eq!(of(&" ".into(), all), " ");
        let none = Pseudo {
            accents: false,
            longer: 0,
            brackets: false,
        };
        assert_eq!(of(&"As it is".into(), none), "As it is");
    }
}
