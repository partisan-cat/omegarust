// SPDX-License-Identifier: GPL-3.0-or-later
//! Bold, italics, underlined and struck through: what can be shown as it looks instead of as a tag.

use crate::{Tag, TagKind};

/// How characters look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Face(u8);

impl Face {
    pub const PLAIN: Self = Self(0);
    pub const BOLD: Self = Self(1);
    pub const ITALIC: Self = Self(2);
    pub const UNDERLINED: Self = Self(4);
    pub const STRUCK: Self = Self(8);
    /// Each of them, with its name in a tag of an Office file.
    pub const ALL: [(Self, &str); 4] = [
        (Self::BOLD, "b"),
        (Self::ITALIC, "i"),
        (Self::UNDERLINED, "u"),
        (Self::STRUCK, "s"),
    ];

    #[must_use]
    pub fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[must_use]
    pub fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    #[must_use]
    pub fn is_plain(self) -> bool {
        self.0 == 0
    }

    /// `b i`, to keep it.
    #[must_use]
    pub fn names(self) -> String {
        let names = Self::ALL.iter().filter(|(f, _)| self.has(*f));
        names.map(|(_, n)| *n).collect::<Vec<_>>().join(" ")
    }

    /// What [`Self::names`] wrote.
    #[must_use]
    pub fn of_names(names: &str) -> Self {
        names.split(' ').fold(Self::PLAIN, |face, n| {
            let one = Self::ALL.iter().find(|(_, name)| *name == n);
            face.and(one.map_or(Self::PLAIN, |(f, _)| *f))
        })
    }
}

/// What a pair of tags does to the look of the text in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Turn {
    pub on: Face,
    pub off: Face,
    /// It does nothing else, so that nobody needs to see the tags.
    pub whole: bool,
}

impl Turn {
    /// What makes the second look of the first one.
    #[must_use]
    pub fn between(from: Face, to: Face) -> Self {
        Self {
            on: to.without(from),
            off: from.without(to),
            whole: true,
        }
    }

    #[must_use]
    pub fn turned(self, face: Face) -> Face {
        face.and(self.on).without(self.off)
    }

    /// The tag of an Office file for it: `<b no-i>`.
    #[must_use]
    pub fn code(self, close: bool) -> String {
        let name = |prefix: &str, face: Face| {
            let names = Face::ALL.iter().filter(|(f, _)| face.has(*f));
            let names = names.map(|(_, n)| format!("{prefix}{n}"));
            names.collect::<Vec<_>>()
        };
        let words = [name("", self.on), name("no-", self.off)].concat();
        format!("<{}{}>", if close { "/" } else { "" }, words.join(" "))
    }

    /// From the code of a tag: that of an Office file (`<b i>`), of HTML (`<strong class="x">`) or of XLIFF
    /// (`<bpt ctype="bold">`, `<pc subType="xlf:b">`).
    pub(crate) fn of_code(code: &str) -> Option<Self> {
        let inner = code.strip_prefix('<')?;
        let inner = &inner[..inner.find('>')?];
        let mut words = inner.trim_end_matches('/').split_ascii_whitespace();
        let element = words.next()?.trim_start_matches('/');
        let mut turn = Self {
            whole: true,
            ..Self::default()
        };
        if ["bpt", "bx", "g", "pc", "sc", "it"].contains(&element) {
            turn.on = xliff(inner)?;
            return Some(turn);
        }
        for (i, word) in std::iter::once(element).chain(words).enumerate() {
            if word.contains('=') {
                // an attribute of HTML; what follows may be the rest of its value
                break;
            }
            let word = word.to_ascii_lowercase();
            let (word, off) = match word.strip_prefix("no-") {
                Some(w) => (w, true),
                None => (word.as_str(), false),
            };
            let face = match word {
                "b" => Face::BOLD,
                "i" => Face::ITALIC,
                "u" => Face::UNDERLINED,
                "s" => Face::STRUCK,
                "strong" if i == 0 => Face::BOLD,
                "em" if i == 0 => Face::ITALIC,
                "ins" if i == 0 => Face::UNDERLINED,
                "del" | "strike" if i == 0 => Face::STRUCK,
                _ => {
                    turn.whole = false;
                    continue;
                }
            };
            if off {
                turn.off = turn.off.and(face);
            } else {
                turn.on = turn.on.and(face);
            }
        }
        (!turn.on.and(turn.off).is_plain()).then_some(turn)
    }
}

/// What XLIFF says of a pair in `ctype` or `subType`.
fn xliff(tag: &str) -> Option<Face> {
    let value = ["ctype=", "subType="].iter().find_map(|name| {
        let rest = &tag[tag.find(name)? + name.len()..];
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        rest[1..].split(quote).next()
    })?;
    let mut face = Face::PLAIN;
    for word in value.split([';', ',', ' ', '-', ':', '_']) {
        face = face.and(match word {
            "x" | "xlf" | "" => continue,
            "bold" | "b" => Face::BOLD,
            "italic" | "i" => Face::ITALIC,
            "underlined" | "underline" | "ulined" | "u" => Face::UNDERLINED,
            "strikethrough" | "strike" => Face::STRUCK,
            // something else besides
            _ => return None,
        });
    }
    (!face.is_plain()).then_some(face)
}

impl Tag {
    /// What this half of a pair does to the look of the text, if it does anything.
    #[must_use]
    pub fn turn(&self) -> Option<Turn> {
        matches!(self.kind, TagKind::Open | TagKind::Close)
            .then(|| Turn::of_code(&self.code))
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_tag_does() {
        let of = |code: &str| {
            let t = Turn::of_code(code)?;
            Some((t.on.names(), t.off.names(), t.whole))
        };
        let some = |on: &str, off: &str, whole| Some((on.to_owned(), off.to_owned(), whole));
        assert_eq!(of("<b i>"), some("b i", "", true));
        assert_eq!(of("</i no-b>"), some("i", "b", true));
        assert_eq!(of("<b size>"), some("b", "", false));
        assert_eq!(of("<STRONG class=\"a i\">"), some("b", "", true));
        assert_eq!(of("<em>"), some("i", "", true));
        assert_eq!(
            of("<bpt id=\"1\" ctype=\"x-bold;italic\">{}</bpt>"),
            some("b i", "", true)
        );
        assert_eq!(of("<g id='1' ctype='link'>"), None);
        assert_eq!(
            of("<pc id=\"1\" type=\"fmt\" subType=\"xlf:u\">"),
            some("u", "", true)
        );
        for other in [
            "<size>",
            "<link>",
            "<x1/>",
            "{0}",
            "b",
            "<",
            "<>",
            "<span style=\"b\">",
        ] {
            assert!(of(other).is_none_or(|t| !t.2), "{other}");
        }
    }

    #[test]
    fn from_one_look_to_another() {
        let both = Face::BOLD.and(Face::ITALIC);
        let turn = Turn::between(Face::BOLD, Face::ITALIC.and(Face::STRUCK));
        assert_eq!(turn.code(false), "<i s no-b>");
        assert_eq!(turn.code(true), "</i s no-b>");
        assert_eq!(turn.turned(both), Face::ITALIC.and(Face::STRUCK));
        assert_eq!(Turn::of_code(&turn.code(true)), Some(turn));
        assert_eq!(Face::of_names(&both.names()), both);
        assert_eq!(Face::of_names(""), Face::PLAIN);
    }
}
