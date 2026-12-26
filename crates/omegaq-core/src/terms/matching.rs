// SPDX-License-Identifier: GPL-3.0-or-later
//! How a term is found in a text: its capitals, its endings, a pattern. It is kept in a short cell of the term base that
//! people can read, `case=exact; match=custom; pattern=glorif|y`, as the Java version writes it.

use crate::{Error, Result, segmentation::Pattern};

/// What the capitals of a term mean.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Case {
    /// The term's capitals must be there; its small letters may be capitals in the text.
    #[default]
    Permissive,
    /// As written: "IT" is never "it".
    Exact,
    Ignore,
}

/// How the words of a term are compared with those of a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    /// Other endings too: half the word may follow, or the language's rules say it is the same word.
    #[default]
    Forms,
    /// Only as written.
    Exact,
    /// The word starts with the term, and what follows is at most half the word.
    Prefix,
    /// Alike enough, or inside a longer word.
    Fuzzy,
    /// By a pattern: `glorif|y`, `tid*`, `{a|b}`, `?`, or `/a regular expression/`.
    Custom,
}

/// Whether a term should be used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Preferred,
    Allowed,
    Forbidden,
}

impl Case {
    pub const ALL: [Self; 3] = [Self::Permissive, Self::Exact, Self::Ignore];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Permissive => "permissive",
            Self::Exact => "exact",
            Self::Ignore => "ignore",
        }
    }
}

impl Way {
    pub const ALL: [Self; 5] = [
        Self::Forms,
        Self::Prefix,
        Self::Exact,
        Self::Fuzzy,
        Self::Custom,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Forms => "forms",
            Self::Exact => "exact",
            Self::Prefix => "prefix",
            Self::Fuzzy => "fuzzy",
            Self::Custom => "custom",
        }
    }
}

impl Status {
    pub const ALL: [Self; 3] = [Self::Preferred, Self::Allowed, Self::Forbidden];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Preferred => "preferred",
            Self::Allowed => "allowed",
            Self::Forbidden => "forbidden",
        }
    }
}

/// How one term is found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matching {
    pub case: Case,
    pub way: Way,
    /// For [`Way::Fuzzy`]: how much alike, in %.
    pub fuzzy: u8,
    /// Other forms, written out; they are always found as written.
    pub forms: Vec<String>,
    pub pattern: String,
    /// How many other words may stand between the words of the term.
    pub gap: u8,
    pub status: Status,
}

impl Default for Matching {
    fn default() -> Self {
        Self {
            case: Case::default(),
            way: Way::default(),
            fuzzy: 80,
            forms: Vec::new(),
            pattern: String::new(),
            gap: 0,
            status: Status::default(),
        }
    }
}

fn one_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if !matches!(c, '\t' | '\r' | '\n') {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.trim().to_owned()
}

impl Matching {
    #[must_use]
    pub fn is_forbidden(&self) -> bool {
        self.status == Status::Forbidden
    }

    /// The cell: only what is not as usual. The pattern is last, since it may hold any sign.
    #[must_use]
    pub fn cell(&self) -> String {
        let mut parts = Vec::new();
        if self.case != Case::default() {
            parts.push(format!("case={}", self.case.name()));
        }
        if self.way != Way::default() {
            parts.push(format!("match={}", self.way.name()));
        }
        if self.way == Way::Fuzzy && self.fuzzy != 80 {
            parts.push(format!("fuzzy={}", self.fuzzy));
        }
        if self.gap > 0 {
            parts.push(format!("gap={}", self.gap));
        }
        if self.status != Status::default() {
            parts.push(format!("status={}", self.status.name()));
        }
        let forms: Vec<String> = self
            .forms
            .iter()
            .map(|f| one_line(f).replace([',', ';'], " ").trim().to_owned())
            .filter(|f| !f.is_empty())
            .collect();
        if !forms.is_empty() {
            parts.push(format!("forms={}", forms.join(", ")));
        }
        if self.way == Way::Custom && !self.pattern.trim().is_empty() {
            parts.push(format!("pattern={}", one_line(&self.pattern)));
        }
        parts.join("; ")
    }

    /// From a cell; what it says that is not known stays as usual.
    #[must_use]
    pub fn read(cell: &str) -> Self {
        let mut out = Self::default();
        let mut rest = cell.trim();
        if let Some(at) = rest
            .match_indices("pattern=")
            .map(|(at, _)| at)
            .find(|&at| at == 0 || rest[..at].ends_with([' ', ';']))
        {
            rest[at + "pattern=".len()..]
                .trim()
                .clone_into(&mut out.pattern);
            rest = &rest[..at];
        }
        for (key, value) in rest.split(';').filter_map(|p| p.split_once('=')) {
            let value = value.trim();
            let name = value.to_lowercase();
            match key.trim().to_lowercase().as_str() {
                "case" => {
                    if let Some(c) = Case::ALL.into_iter().find(|c| c.name() == name) {
                        out.case = c;
                    }
                }
                "match" => {
                    if let Some(w) = Way::ALL.into_iter().find(|w| w.name() == name) {
                        out.way = w;
                    }
                }
                "status" => {
                    if let Some(s) = Status::ALL.into_iter().find(|s| s.name() == name) {
                        out.status = s;
                    }
                }
                "fuzzy" => {
                    if let Ok(n) = value.parse::<u32>() {
                        out.fuzzy = u8::try_from(n.clamp(50, 100)).unwrap_or(100);
                    }
                }
                "gap" => {
                    if let Ok(n) = value.parse::<u32>() {
                        out.gap = u8::try_from(n.min(5)).unwrap_or(5);
                    }
                }
                "forms" => out.forms.extend(
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|f| !f.is_empty())
                        .map(str::to_owned),
                ),
                _ => {}
            }
        }
        if !out.pattern.is_empty() {
            out.way = Way::Custom;
        }
        out
    }

    /// Whether a term can be found this way.
    ///
    /// # Errors
    /// When there is no pattern or it is not a valid one.
    pub fn check(&self) -> Result<()> {
        if self.way != Way::Custom {
            return Ok(());
        }
        if self.pattern.trim().is_empty() {
            return Err(Error::new("term.no_pattern", &[]));
        }
        Pattern::new(&expression(&self.pattern)).map(|_| ())
    }
}

/// Whether a term is written with wildcards: `|` before the ending that changes, `*` at the end of a word. In "Yes|No"
/// and "A | B" they are the term's own signs.
#[must_use]
pub fn has_wildcards(term: &str) -> bool {
    if term.starts_with('/') || !term.contains(['|', '*']) {
        return false;
    }
    let chars: Vec<char> = term.chars().collect();
    let mut bar = false;
    for (i, &c) in chars.iter().enumerate() {
        let before = if i > 0 { chars[i - 1] } else { ' ' };
        let after = chars.get(i + 1).copied().unwrap_or(' ');
        match c {
            '|' if bar
                || !before.is_alphabetic()
                || !after.is_alphabetic()
                || after.is_uppercase() =>
            {
                return false;
            }
            '|' => bar = true,
            '*' if !before.is_alphabetic() || after.is_alphanumeric() => return false,
            '*' => {}
            c if !c.is_alphanumeric() => bar = false,
            _ => {}
        }
    }
    true
}

#[must_use]
pub fn without_wildcards(term: &str) -> String {
    term.replace(['|', '*'], "").trim().to_owned()
}

/// A pattern as a regular expression that finds whole words only.
#[must_use]
pub fn expression(pattern: &str) -> String {
    const LETTER: &str = r"[\p{L}\p{M}\p{N}]";
    let p = pattern.trim();
    if p.len() > 2
        && let Some(own) = p.strip_prefix('/').and_then(|p| p.strip_suffix('/'))
    {
        return format!("(?<!{LETTER})(?:{own})(?!{LETTER})");
    }
    let word = |word: &str| {
        let mut out = String::new();
        let mut rest = word;
        while let Some(c) = rest.chars().next() {
            rest = &rest[c.len_utf8()..];
            match c {
                '|' => {
                    // what follows only shows the usual ending
                    out.push_str(LETTER);
                    out.push('+');
                    break;
                }
                '*' => {
                    out.push_str(LETTER);
                    out.push('*');
                }
                '?' => out.push_str(LETTER),
                '{' if rest.contains('}') => {
                    let (one_of, after) = rest.split_once('}').unwrap_or((rest, ""));
                    let all: Vec<String> = one_of.split('|').map(regex::escape).collect();
                    out.push_str(&format!("(?:{})", all.join("|")));
                    rest = after;
                }
                c => out.push_str(&regex::escape(c.encode_utf8(&mut [0; 4]))),
            }
        }
        format!("(?<!{LETTER}){out}(?!{LETTER})")
    };
    p.split_whitespace()
        .map(word)
        .collect::<Vec<_>>()
        .join(r"[\s\u00A0]+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_and_back() {
        let cell = "case=exact; match=custom; gap=2; status=forbidden; forms=botón, botones; pattern=a;b|c";
        let m = Matching::read(cell);
        assert_eq!(m.pattern, "a;b|c");
        assert_eq!(m.forms, ["botón", "botones"]);
        assert!(m.is_forbidden());
        assert_eq!(m.cell(), cell);
        assert_eq!(Matching::default().cell(), "");
        assert_eq!(Matching::read("case=loud; fuzzy=900; nothing").fuzzy, 100);
        assert_eq!(Matching::read("pattern=tid*").way, Way::Custom);
    }

    #[test]
    fn wildcards_and_signs() {
        for yes in ["glorif|y", "tid*", "hot tid* bar|y"] {
            assert!(has_wildcards(yes), "{yes}");
        }
        for no in [
            "Yes|No", "A | B", "a|b|c", "2*3", "* note", "/a|b/", "plain",
        ] {
            assert!(!has_wildcards(no), "{no}");
        }
        assert_eq!(without_wildcards("glorif|y"), "glorify");
    }

    #[test]
    fn a_pattern_that_cannot_be() {
        let mut m = Matching {
            way: Way::Custom,
            ..Matching::default()
        };
        assert_eq!(m.check().unwrap_err().key, "term.no_pattern");
        m.pattern = "/(/".into();
        assert!(m.check().is_err());
        m.pattern = "{a|b}c?".into();
        assert!(m.check().is_ok());
    }
}
