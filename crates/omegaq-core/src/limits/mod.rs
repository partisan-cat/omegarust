// SPDX-License-Identifier: GPL-3.0-or-later
//! How long translations may be: in characters, or in pixels, as text in the box of a game or an app. A project has
//! text styles (a font, its size, the box), and rules that say which segment has which limit. What a document itself
//! says goes before the rules.
//!
//! The rules and the fields of the styles follow the Java version of OmegaQ (`core/limits`).

mod measure;

use std::{collections::BTreeMap, path::Path};

use serde::{Deserialize, Serialize};

pub use measure::{Measure, Measured, Measurer};

use crate::{
    Error, Result,
    formats::{Note, NoteKind},
    segmentation::Pattern,
};

/// What comments and names usually say: "max length: 40", "maxlen=40", "char limit: 40", "limit 40", `btn_maxlen_20`;
/// but not "calendar 2".
pub const USUAL: &str = r"(?i)(?<![a-z])(?:max(?:imum)?[ _.-]?(?:len(?:gth)?|chars?|characters|size|width)?|char(?:acter)?s?[ _.-]?limit|length[ _.-]?limit|limit|len(?:gth)?)\s*[:=_-]?\s*(\d+)";

/// A font at a size, and the box that its texts are shown in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Style {
    pub name: String,
    /// The font's file: its whole path, or only its name if it is beside the project or in a folder `fonts` there.
    pub font: String,
    /// In pixels.
    #[serde(default = "usual_size")]
    pub size: u32,
    /// The box's width in pixels, unless a segment has its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// How many lines the box has; `None`: any number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<u32>,
    /// Other fonts, by the code of the language that has them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fonts: BTreeMap<String, String>,
}

fn usual_size() -> u32 {
    14
}

/// The same name, however it is written.
fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl Style {
    /// The font for a language: its own, that of the language without the region, or the one of the style.
    #[must_use]
    pub fn font_for(&self, language: &crate::Language) -> &str {
        let of = |code: &str| {
            let mut all = self.fonts.iter();
            all.find(|(c, f)| same(&c.replace('_', "-"), code) && !f.trim().is_empty())
        };
        of(language.code())
            .or_else(|| of(language.base()))
            .map_or(&self.font, |(_, f)| f)
    }

    /// # Errors
    /// When something is missing in it.
    pub fn check(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            return Err(Error::new("limits.style.name", &[]));
        }
        if self.font.trim().is_empty() {
            return Err(Error::new("limits.style.font", &[&self.name]));
        }
        if self.size == 0 || self.width == Some(0) || self.lines == Some(0) {
            return Err(Error::new("limits.style.zero", &[&self.name]));
        }
        Ok(())
    }
}

/// What a rule gives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Gives {
    /// A text style.
    #[default]
    Style,
    /// A width in pixels, for the segment's style or else the first one.
    Width,
    /// So many characters.
    #[serde(rename = "LIMIT")]
    Characters,
}

/// Which segments a rule is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum From {
    /// Those whose name or context fits the pattern.
    #[default]
    Context,
    /// Those with a comment that fits it.
    Comment,
    /// All.
    #[serde(rename = "FIXED")]
    All,
}

impl Gives {
    pub const ALL: [Self; 3] = [Self::Style, Self::Width, Self::Characters];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Style => "style",
            Self::Width => "width",
            Self::Characters => "characters",
        }
    }
}

impl From {
    pub const ALL: [Self; 3] = [Self::Context, Self::Comment, Self::All];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Context => "context",
            Self::Comment => "comment",
            Self::All => "all",
        }
    }
}

/// A rule. The first one that gives something counts, for each of the three.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LimitRule {
    #[serde(rename = "kind")]
    pub gives: Gives,
    pub from: From,
    /// In Java's syntax. Empty: [`USUAL`], which finds a number; not for a style.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pattern: String,
    /// The number of pixels or characters. `None`: the one that the pattern finds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub style: String,
    /// Only in the document of this name. Empty: in all.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub document: String,
}

impl LimitRule {
    /// # Errors
    /// When something is missing in it, or the pattern is not valid.
    pub fn check(&self) -> Result<()> {
        if self.gives == Gives::Style {
            if self.style.trim().is_empty() {
                return Err(Error::new("limits.rule.style", &[]));
            }
            if self.from != From::All && self.pattern.trim().is_empty() {
                return Err(Error::new("limits.rule.pattern", &[]));
            }
        } else if self.limit == Some(0) || (self.from == From::All && self.limit.is_none()) {
            return Err(Error::new("limits.rule.number", &[]));
        }
        self.compiled().map(|_| ())
    }

    fn compiled(&self) -> Result<Option<Pattern>> {
        let pattern = self.pattern.trim();
        match (self.from, pattern) {
            (From::All, _) => Ok(None),
            (_, "") => Pattern::new(USUAL).map(Some),
            _ => Pattern::new(pattern).map(Some),
        }
    }
}

/// The limits of a project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    pub styles: Vec<Style>,
    pub rules: Vec<LimitRule>,
}

/// Where a translation is shown, as far as the document or the rules say.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Room {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// In pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
}

impl Room {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl Limits {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.styles.is_empty() && self.rules.is_empty()
    }

    /// The style of this name; without a name, the first one.
    #[must_use]
    pub fn style(&self, name: Option<&str>) -> Option<&Style> {
        match name {
            Some(name) => self.styles.iter().find(|s| same(&s.name, name)),
            None => self.styles.first(),
        }
    }

    /// # Errors
    /// The first thing that is wrong.
    pub fn check(&self) -> Result<()> {
        for (i, style) in self.styles.iter().enumerate() {
            style.check()?;
            if self.styles[..i].iter().any(|s| same(&s.name, &style.name)) {
                return Err(Error::new("limits.style.twice", &[&style.name]));
            }
        }
        for rule in &self.rules {
            rule.check()?;
            if rule.gives == Gives::Style && self.style(Some(&rule.style)).is_none() {
                return Err(Error::new("limits.style.unknown", &[&rule.style]));
            }
        }
        Ok(())
    }

    /// Reads a file of styles: that of the Java version (`text-styles.json`, with its fonts in the folder `fonts` beside
    /// it), or one written here.
    ///
    /// # Errors
    /// When the file cannot be read, or is something else.
    pub fn read(path: &Path) -> Result<Self> {
        let json = std::fs::read(path)?;
        let wrong = || Error::new("limits.file", &[&path.display()]);
        let mut all: Self = serde_json::from_slice(&json).map_err(|_| wrong())?;
        if all.is_empty() {
            return Err(wrong());
        }
        // the fonts are beside this file, not beside the project
        let beside = path.parent().map(Path::to_path_buf).unwrap_or_default();
        for style in &mut all.styles {
            for font in std::iter::once(&mut style.font).chain(style.fonts.values_mut()) {
                if let Some(found) = measure::find(font, std::slice::from_ref(&beside)) {
                    *font = found.to_string_lossy().into_owned();
                }
            }
        }
        Ok(all)
    }

    /// As it is written to a file, for other projects.
    #[must_use]
    pub fn written(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Makes them ready to look at segments. A rule that is not valid gives nothing.
    #[must_use]
    pub fn finder(&self) -> Finder {
        let rules = self.rules.iter().filter_map(|r| {
            r.check().ok()?;
            Some((r.clone(), r.compiled().ok()?))
        });
        Finder {
            rules: rules.collect(),
        }
    }
}

/// Finds the limits of segments.
#[derive(Debug, Default)]
pub struct Finder {
    rules: Vec<(LimitRule, Option<Pattern>)>,
}

/// What a segment is known by.
#[derive(Clone, Copy, Debug)]
pub struct About<'a> {
    pub document: &'a str,
    pub name: &'a str,
    pub context: &'a str,
    pub notes: &'a [Note],
}

/// The number that a pattern finds: the first group that is one, or else the first digits of what it finds.
fn number(pattern: &Pattern, text: &str) -> Option<u32> {
    let read = |s: &str| s.trim().parse::<u32>().ok().filter(|n| *n > 0);
    pattern.find_groups(text).iter().find_map(|groups| {
        let of = |g: &Option<(usize, usize)>| g.map(|(a, b)| &text[a..b]);
        let inner = groups.iter().skip(1).filter_map(of).find_map(read);
        inner.or_else(|| {
            let whole = groups.first().and_then(of)?;
            let mut all = whole.split(|c: char| !c.is_ascii_digit());
            all.find_map(read)
        })
    })
}

impl Finder {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// The first thing that a rule of this kind gives.
    fn first<T>(
        &self,
        gives: Gives,
        about: About<'_>,
        of: impl Fn(&LimitRule, Option<(&Pattern, &str)>) -> Option<T>,
    ) -> Option<T> {
        self.rules
            .iter()
            .filter(|(r, _)| r.gives == gives)
            .filter(|(r, _)| r.document.is_empty() || r.document == about.document)
            .find_map(|(rule, pattern)| {
                let Some(pattern) = pattern else {
                    return of(rule, None);
                };
                let mut texts: Vec<&str> = Vec::new();
                if rule.from == From::Context {
                    texts.extend([about.name, about.context]);
                } else {
                    let own =
                        |n: &&Note| matches!(n.kind, NoteKind::Developer | NoteKind::Translator);
                    texts.extend(about.notes.iter().filter(own).map(|n| n.text.as_str()));
                }
                let mut texts = texts.into_iter().filter(|t| !t.is_empty());
                texts.find_map(|t| of(rule, Some((pattern, t))))
            })
    }

    fn number(&self, gives: Gives, about: About<'_>) -> Option<u32> {
        self.first(gives, about, |rule, found| match (rule.limit, found) {
            (Some(limit), Some((pattern, text))) => {
                (!pattern.find_all(text).is_empty()).then_some(limit)
            }
            (None, Some((pattern, text))) => number(pattern, text),
            (limit, None) => limit,
        })
    }

    /// The most characters a translation may have.
    #[must_use]
    pub fn characters(&self, about: About<'_>) -> Option<u32> {
        self.number(Gives::Characters, about)
    }

    /// Fills in what the document does not say itself.
    pub fn room(&self, about: About<'_>, room: &mut Room) {
        if room.style.is_none() {
            room.style = self.first(Gives::Style, about, |rule, found| {
                let fits = found.is_none_or(|(p, text)| !p.find_all(text).is_empty());
                fits.then(|| rule.style.trim().to_owned())
            });
        }
        if room.width.is_none() {
            room.width = self.number(Gives::Width, about);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(gives: Gives, from: From, pattern: &str) -> LimitRule {
        LimitRule {
            gives,
            from,
            pattern: pattern.into(),
            ..LimitRule::default()
        }
    }

    #[test]
    fn rules_find_limits_in_names_and_comments() {
        let limits = Limits {
            styles: Vec::new(),
            rules: vec![
                rule(Gives::Characters, From::Comment, ""),
                LimitRule {
                    limit: Some(12),
                    ..rule(Gives::Characters, From::Context, "^btn_")
                },
                LimitRule {
                    style: "Button".into(),
                    ..rule(Gives::Style, From::Context, "^btn_")
                },
                LimitRule {
                    style: "Text".into(),
                    document: "a.po".into(),
                    ..rule(Gives::Style, From::All, "")
                },
                rule(Gives::Width, From::Comment, r"(\d+) ?px"),
                // not valid, so it finds nothing
                rule(Gives::Width, From::Comment, "("),
            ],
        };
        let finder = limits.finder();
        let of = |document, name, comment: &str| {
            let notes = [Note {
                kind: NoteKind::Developer,
                text: comment.into(),
            }];
            let about = About {
                document,
                name,
                context: "",
                notes: &notes,
            };
            let mut room = Room::default();
            finder.room(about, &mut room);
            (finder.characters(about), room.style, room.width)
        };
        let button = || Some("Button".to_owned());
        assert_eq!(
            of("a.po", "btn_ok", "Max length: 40; 120 px"),
            (Some(40), button(), Some(120))
        );
        assert_eq!(
            of("b.po", "btn_ok", "calendar 2"),
            (Some(12), button(), None)
        );
        assert_eq!(of("b.po", "x", ""), (None, None, None));
        assert_eq!(of("a.po", "x", ""), (None, Some("Text".into()), None));
        // a width that the file has goes first
        let mut room = Room {
            width: Some(7),
            style: None,
        };
        let about = About {
            document: "a.po",
            name: "btn",
            context: "",
            notes: &[],
        };
        finder.room(about, &mut room);
        assert_eq!((room.width, room.style.as_deref()), (Some(7), Some("Text")));
    }

    #[test]
    fn what_is_wrong_is_said() {
        let style = |name: &str| Style {
            name: name.into(),
            font: "a.ttf".into(),
            size: 14,
            ..Style::default()
        };
        let key = |l: &Limits| l.check().unwrap_err().key;
        let mut l = Limits {
            styles: vec![style("A"), style(" a")],
            rules: Vec::new(),
        };
        assert_eq!(key(&l), "limits.style.twice");
        l.styles.pop();
        l.check().unwrap();
        l.rules.push(LimitRule {
            style: "B".into(),
            ..rule(Gives::Style, From::All, "")
        });
        assert_eq!(key(&l), "limits.style.unknown");
        l.rules[0].style = "a".into();
        l.check().unwrap();
        l.rules.push(rule(Gives::Width, From::All, ""));
        assert_eq!(key(&l), "limits.rule.number");

        // Java's file
        let json = r#"{"styles":[{"name":"Button","font":"R.ttf","size":18,"width":180,"lines":1,"fonts":{"ja":"J.ttf"}}]}"#;
        let l: Limits = serde_json::from_str(json).unwrap();
        let b = l.style(Some("button")).unwrap();
        assert_eq!((b.size, b.width, b.lines), (18, Some(180), Some(1)));
        assert_eq!(b.font_for(&"ja-JP".parse().unwrap()), "J.ttf");
        assert_eq!(b.font_for(&"es".parse().unwrap()), "R.ttf");
        let again: Limits = serde_json::from_str(&l.written()).unwrap();
        assert_eq!(again, l);
    }
}
