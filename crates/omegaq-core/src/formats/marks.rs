// SPDX-License-Identifier: GPL-3.0-or-later
//! What stays as it is in a text, whatever the file's format says: `{0}`, `<b>`, `[color=red]`. A rule is a regular
//! expression; what it finds becomes a tag.
//!
//! The ready-made rules come from OmegaQ's Java version (`CommonRegexRules`).

use serde::{Deserialize, Serialize};

use crate::{Error, Result, Text, segmentation::Pattern};

/// A rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    /// One of [`READY`], or empty.
    #[serde(default)]
    pub name: String,
    /// In Java's syntax, as every pattern here.
    pub pattern: String,
}

/// A ready-made rule.
#[derive(Clone, Copy, Debug)]
pub struct Ready {
    pub name: &'static str,
    pub example: &'static str,
    pattern: &'static str,
    /// What it finds is hardly ever text to translate.
    pub sure: bool,
}

/// The ready-made rules, in the order they go: `{{name}}` before `{name}`.
pub const READY: [Ready; 11] = [
    Ready {
        name: "icu",
        example: "{count, number}  {when, date, short}",
        pattern: r"\{\s*[A-Za-z0-9_]+\s*,\s*(?:number|date|time|ordinal|duration|spellout)\s*(?:,\s*[^{}]+)?\}",
        sure: true,
    },
    Ready {
        name: "double-braces",
        example: "{{player}}  {{ item.name }}",
        pattern: r"\{\{[^{}]*\}\}",
        sure: true,
    },
    Ready {
        name: "named-percent",
        example: "%(name)s  %{name}",
        pattern: r"%\([A-Za-z_][A-Za-z0-9_]*\)[-+0#]*\d*(\.\d+)?[sdifuxXoeEgGcr]|%\{[A-Za-z_][A-Za-z0-9_]*\}",
        sure: true,
    },
    Ready {
        name: "percent-names",
        example: "%PLAYER_NAME%",
        pattern: r"%[A-Za-z_][A-Za-z0-9_]*%",
        sure: true,
    },
    Ready {
        name: "printf",
        example: "%s  %1$d  %.2f  %@",
        // Java's rule also takes a space after the "%", and so the "% d" of "50% discount"
        pattern: r"%(\d+\$)?[-+0#]*\d*(\.\d+)?(hh|h|ll|l|L|z|j|t)?[sdifuxXoeEgGcpaA@%]",
        sure: true,
    },
    Ready {
        name: "dollar",
        example: "${user}  $count",
        pattern: r"\$\{[^{}]+\}|\$[A-Za-z_][A-Za-z0-9_]*",
        sure: true,
    },
    Ready {
        name: "braces",
        example: "{0}  {name}  {count:N2}",
        pattern: r"\{[A-Za-z0-9_.:#\-]*\}",
        sure: true,
    },
    Ready {
        name: "html",
        // "</>" closes whatever is open in Unreal's texts
        example: "<b>  </b>  <br/>  <color=red>  </>",
        pattern: r"</>|</?[A-Za-z][A-Za-z0-9_:.-]*(\s*=\s*[^<>]*|\s+[^<>]*)?/?>",
        sure: true,
    },
    Ready {
        name: "brackets",
        example: "[b]  [/b]  [color=red]  [0]",
        pattern: r"\[/?[A-Za-z][A-Za-z0-9_.]*(=[^\[\]]*)?\]|\[\d+\]",
        sure: false,
    },
    Ready {
        name: "entities",
        example: "&amp;  &nbsp;  &#169;",
        pattern: r"&(?:[A-Za-z][A-Za-z0-9]*|#\d+|#[xX][0-9A-Fa-f]+);",
        sure: false,
    },
    Ready {
        name: "escapes",
        example: r"\n  \t  \u00A9",
        pattern: r"\\u[0-9A-Fa-f]{4}|\\x[0-9A-Fa-f]{2}|\\[nrt]",
        sure: false,
    },
];

impl Mark {
    /// The ready-made rule of that name.
    ///
    /// # Errors
    /// When there is none.
    pub fn ready(name: &str) -> Result<Self> {
        READY
            .iter()
            .find(|r| r.name == name)
            .map(|r| Self {
                name: name.to_owned(),
                pattern: r.pattern.to_owned(),
            })
            .ok_or_else(|| {
                let all = READY.map(|r| r.name).join(", ");
                Error::new("marks.unknown", &[&name, &all])
            })
    }

    /// A rule of the person's own.
    ///
    /// # Errors
    /// When the pattern is not a valid one.
    pub fn own(pattern: &str) -> Result<Self> {
        Pattern::new(pattern)?;
        Ok(Self {
            name: String::new(),
            pattern: pattern.to_owned(),
        })
    }
}

pub(crate) fn compile(marks: &[Mark]) -> Result<Vec<Pattern>> {
    marks.iter().map(|m| Pattern::new(&m.pattern)).collect()
}

/// How often each ready-made rule finds something, when all of them are used in order.
#[must_use]
pub fn found<'a>(texts: impl IntoIterator<Item = &'a Text>) -> [usize; READY.len()] {
    let rules = READY.map(|r| Pattern::new(r.pattern).ok());
    let mut out = [0; READY.len()];
    for text in texts {
        let mut text = text.unmarked();
        for (rule, count) in rules.iter().zip(&mut out) {
            let Some(rule) = rule else { continue };
            let more = text.with_literals(|s| {
                let all = rule.find_all(s).into_iter();
                all.map(|(from, to)| from..to).collect()
            });
            *count += more.tags().len() - text.tags().len();
            text = more;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ready_made_rules_find_their_examples() {
        for (i, r) in READY.iter().enumerate() {
            assert!(Pattern::new(r.pattern).is_ok(), "{}", r.name);
            let examples = r.example.split("  ").count();
            let counts = found([&Text::from(r.example)]);
            assert_eq!(counts[i], examples, "{}: {counts:?}", r.name);
            assert_eq!(counts.iter().sum::<usize>(), examples, "{}", r.name);
        }
        let text = Text::from("A 50% discount for you, 100%. a < b, b > a [see below], 5 $ and $5");
        assert_eq!(found([&text]).iter().sum::<usize>(), 0);
        assert!(Mark::ready("html").is_ok() && Mark::ready("nothing").is_err());
        assert!(Mark::own("(").is_err());
    }
}
