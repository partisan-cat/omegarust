// SPDX-License-Identifier: GPL-3.0-or-later
//! Rules of one's own for some documents: split after this, never after that. They come before the sentence rules, or
//! stand instead of them. Derived from the Java version of OmegaQ (`core.segmentation.DocumentSegmentation`), with the
//! same ready-made rules.

use serde::{Deserialize, Serialize};

use super::{
    Pattern, Rules, RulesFile,
    srx::{DEFAULT, RawRule},
};
use crate::{Error, Language, Result};

/// A line break of any kind: of Windows, Unix or the old Mac.
const LINE: &str = r"(?:\r\n|\r(?!\n)|\n)";

/// A rule: split after something, or never.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitRule {
    /// Split there; or else never, whatever the other rules say.
    pub split: bool,
    #[serde(flatten)]
    pub after: After,
}

/// What a rule looks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum After {
    /// One of [`READY`], by its name.
    Ready(String),
    /// These characters. `\n` (or `\r\n`) is a line break and `\t` a tab.
    Typed(String),
    /// These characters as they are, also the backslashes: `\n` is a backslash and an "n", as some files have it.
    Written(String),
    /// Regular expressions for what is before the place and after it.
    Pattern { before: String, after: String },
}

/// A ready-made rule: its name, whether it splits, and its expressions before and after the place.
pub struct Ready {
    pub name: &'static str,
    pub split: bool,
    before: &'static str,
    after: &'static str,
}

const fn ready(
    name: &'static str,
    split: bool,
    before: &'static str,
    after: &'static str,
) -> Ready {
    Ready {
        name,
        split,
        before,
        after,
    }
}

pub const READY: [Ready; 10] = [
    ready("line", true, r"(?:\r\n|\r(?!\n)|\n)", ""),
    ready(
        "empty_line",
        true,
        r"(?:\r\n|\r(?!\n)|\n)[ \t]*(?:\r\n|\r(?!\n)|\n)",
        "",
    ),
    ready("written_crlf", true, r"\\r\\n", ""),
    ready("written_n", true, r"\\n", ""),
    ready("tab", true, r"\t", ""),
    ready("semicolon", true, ";", r"\s"),
    ready("colon", true, ":", r"\s"),
    ready("bullet", true, r"•\s*", ""),
    ready(
        "abbreviations",
        false,
        r"\b(?:e\.g|i\.e|etc|vs|approx|incl)\.",
        r"\s",
    ),
    ready("numbers", false, r"^\s*\d+\.", r"\s"),
];

impl SplitRule {
    /// A ready-made one; `None` when there is none of that name.
    #[must_use]
    pub fn ready(name: &str) -> Option<Self> {
        let of = READY.iter().find(|r| r.name == name)?;
        Some(Self {
            split: of.split,
            after: After::Ready(name.to_owned()),
        })
    }

    fn patterns(&self) -> (String, String) {
        match &self.after {
            After::Ready(name) => READY
                .iter()
                .find(|r| r.name == name)
                .map(|r| (r.before.to_owned(), r.after.to_owned()))
                .unwrap_or_default(),
            After::Typed(text) => (typed(text), String::new()),
            After::Written(text) => (regex::escape(text), String::new()),
            After::Pattern { before, after } => (before.clone(), after.clone()),
        }
    }

    /// # Errors
    /// When it looks for nothing, or one of its expressions is not valid.
    pub fn check(&self) -> Result<()> {
        let (before, after) = self.patterns();
        if before.is_empty() && after.is_empty() {
            return Err(Error::new("cut.rule_empty", &[]));
        }
        Pattern::new(&before)?;
        Pattern::new(&after)?;
        Ok(())
    }
}

/// The expression for what somebody typed.
fn typed(text: &str) -> String {
    let text = text
        .replace("\\r\\n", "\n")
        .replace("\\r", "\n")
        .replace("\\n", "\n")
        .replace("\\t", "\t")
        .replace("\r\n", "\n");
    let parts: Vec<String> = text.split('\n').map(regex::escape).collect();
    parts.join(LINE)
}

/// Rules for some documents.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnRules {
    pub rules: Vec<SplitRule>,
    /// Without the sentence rules: only these split.
    pub alone: bool,
}

impl OwnRules {
    /// Whether they change nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty() && !self.alone
    }

    /// As a rules file, with the usual ones after them.
    ///
    /// # Errors
    /// When one of them is not valid.
    pub fn srx(&self) -> Result<String> {
        self.rules.iter().try_for_each(SplitRule::check)?;
        let mut all = if self.alone {
            RulesFile::empty()
        } else {
            RulesFile::read(DEFAULT)?
        };
        // what never splits decides before what does
        let ordered = [false, true]
            .into_iter()
            .flat_map(|split| self.rules.iter().filter(move |r| r.split == split));
        let raw = ordered.map(|r| {
            let (before, after) = r.patterns();
            RawRule {
                breaks: r.split,
                before,
                after,
            }
        });
        all.put_first("Own", raw.collect());
        Ok(all.write())
    }

    /// Ready to cut texts in a language.
    ///
    /// # Errors
    /// When one of them is not valid.
    pub fn for_language(&self, language: &Language) -> Result<Rules> {
        RulesFile::read(&self.srx()?)?.for_language(language)
    }

    /// A name for them in a project: the same rules have the same one.
    #[must_use]
    pub fn name(&self) -> String {
        let text = serde_json::to_string(self).unwrap_or_default();
        // FNV-1a: small, and the same in every version of the program
        let number = text.bytes().fold(0xCBF2_9CE4_8422_2325_u64, |n, b| {
            (n ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3)
        });
        format!("own-{number:016x}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Text, segmentation::cut};

    fn cuts(rules: &OwnRules, text: &str) -> Vec<String> {
        let compiled = rules.for_language(&"en".parse().unwrap()).unwrap();
        let text = Text::from(text);
        let ranges = cut(&text, Some(&compiled), &[], &[]);
        ranges
            .into_iter()
            .map(|r| text.slice(r).spelled())
            .collect()
    }

    fn own(rules: &[SplitRule], alone: bool) -> OwnRules {
        OwnRules {
            rules: rules.to_vec(),
            alone,
        }
    }

    fn rule(split: bool, after: After) -> SplitRule {
        SplitRule { split, after }
    }

    #[test]
    fn ready_made_rules() {
        let with = |names: &[&str], alone, text| {
            let rules: Vec<_> = names.iter().map(|n| SplitRule::ready(n).unwrap()).collect();
            cuts(&own(&rules, alone), text)
        };
        assert_eq!(
            with(&["line"], true, "One. Two\r\nThree\nFour"),
            ["One. Two", "Three", "Four"]
        );
        assert_eq!(with(&["empty_line"], true, "a\nb\n \nc"), ["a\nb", "c"]);
        assert_eq!(with(&["written_n"], true, r"a\nb"), [r"a\n", "b"]);
        assert_eq!(
            with(&["semicolon", "colon"], true, "a; b: c;d"),
            ["a;", "b:", "c;d"]
        );
        assert_eq!(with(&["bullet"], true, "x • y"), ["x •", "y"]);
        assert_eq!(with(&["tab"], true, "a\tb"), ["a", "b"]);
        // and the sentence rules after them
        assert_eq!(
            with(&["semicolon"], false, "One. Two; three"),
            ["One.", "Two;", "three"]
        );
        let approx = "It is approx. Ten metres. Yes.";
        assert_eq!(
            with(&["abbreviations"], false, approx),
            ["It is approx. Ten metres.", "Yes."]
        );
        assert_eq!(
            with(&["numbers"], false, "1. Open it. Done."),
            ["1. Open it.", "Done."]
        );
        for r in &READY {
            SplitRule::ready(r.name).unwrap().check().unwrap();
        }
        assert!(SplitRule::ready("other").is_none());
    }

    #[test]
    fn what_somebody_types() {
        let never = rule(false, After::Typed("P.A.N.I.C.".into()));
        let text = "This is P.A.N.I.C. Now go. Run.";
        assert_eq!(cuts(&OwnRules::default(), text).len(), 3);
        let one = own(std::slice::from_ref(&never), false);
        assert_eq!(cuts(&one, text), ["This is P.A.N.I.C. Now go.", "Run."]);
        // what never splits wins, wherever it stands in the list
        let both = own(&[rule(true, After::Typed(".".into())), never], true);
        assert_eq!(cuts(&both, "a.b P.A.N.I.C. c")[0], "a.");
        let typed = |t: &str| own(&[rule(true, After::Typed(t.into()))], true);
        assert_eq!(cuts(&typed("|"), "a|b"), ["a|", "b"]);
        assert_eq!(cuts(&typed(r"\r\n\r\n"), "a\nb\n\nc"), ["a\nb", "c"]);
        let written = own(&[rule(true, After::Written(r"\r\n".into()))], true);
        assert_eq!(cuts(&written, r"a\r\nb"), [r"a\r\n", "b"]);
        let pattern = |before: &str, after: &str| {
            let after = After::Pattern {
                before: before.into(),
                after: after.into(),
            };
            own(&[rule(true, after)], true)
        };
        assert_eq!(cuts(&pattern("", "<br>"), "a<br>b"), ["a", "<br>b"]);
        assert!(pattern("(", "").srx().is_err());
        assert_eq!(pattern("", "").srx().unwrap_err().key, "cut.rule_empty");
    }

    #[test]
    fn kept_and_named() {
        let rules = own(
            &[
                SplitRule::ready("line").unwrap(),
                rule(false, After::Typed("Mr.".into())),
            ],
            true,
        );
        let json = serde_json::to_string(&rules).unwrap();
        assert_eq!(serde_json::from_str::<OwnRules>(&json).unwrap(), rules);
        assert_eq!(rules.name(), rules.clone().name());
        assert_ne!(rules.name(), OwnRules::default().name());
        assert!(OwnRules::default().is_empty() && !rules.is_empty());
    }
}
