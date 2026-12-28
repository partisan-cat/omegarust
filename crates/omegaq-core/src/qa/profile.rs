// SPDX-License-Identifier: GPL-3.0-or-later
//! What QA looks for, and how serious each finding is. The JSON is that of the Java version's `qa-profile.json`, so
//! that a profile can go from one to the other.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Error, Language, Result, message::text, segmentation::Pattern};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "UPPERCASE")]
pub enum Severity {
    Error,
    #[default]
    Warning,
}

/// What a check is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Segments,
    Consistency,
    Numbers,
    Punctuation,
    Tags,
    Terms,
    Length,
    Custom,
}

impl Group {
    pub const ALL: [Self; 8] = [
        Self::Segments,
        Self::Consistency,
        Self::Numbers,
        Self::Punctuation,
        Self::Tags,
        Self::Terms,
        Self::Length,
        Self::Custom,
    ];

    /// What people call it.
    #[must_use]
    pub fn label(self) -> String {
        text(
            match self {
                Self::Segments => "qa.group.segments",
                Self::Consistency => "qa.group.consistency",
                Self::Numbers => "qa.group.numbers",
                Self::Punctuation => "qa.group.punctuation",
                Self::Tags => "qa.group.tags",
                Self::Terms => "qa.group.terms",
                Self::Length => "qa.group.length",
                Self::Custom => "qa.group.custom",
            },
            &[],
        )
    }
}

macro_rules! checks {
    ($($name:ident $java:literal $group:ident $severity:ident $key:literal,)*) => {
        /// A kind of mistake.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Check { $($name,)* }

        impl Check {
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            /// Its name in files.
            #[must_use]
            pub fn name(self) -> &'static str {
                match self { $(Self::$name => $java,)* }
            }

            #[must_use]
            pub fn group(self) -> Group {
                match self { $(Self::$name => Group::$group,)* }
            }

            /// How serious it is if nobody says otherwise.
            #[must_use]
            pub fn usual(self) -> Severity {
                match self { $(Self::$name => Severity::$severity,)* }
            }

            /// What people call it.
            #[must_use]
            pub fn label(self) -> String {
                text(match self { $(Self::$name => $key,)* }, &[])
            }
        }
    };
}

checks! {
    Empty "EMPTY_TARGET" Segments Error "qa.check.empty",
    SameAsSource "TARGET_SAME_AS_SOURCE" Segments Warning "qa.check.same",
    OuterSpaces "LEADING_TRAILING_SPACES" Segments Warning "qa.check.outer_spaces",
    DoubleSpaces "DOUBLE_SPACES" Segments Warning "qa.check.double_spaces",
    ForbiddenCharacters "FORBIDDEN_CHARACTERS" Segments Error "qa.check.characters",
    RepeatedWords "REPEATED_WORDS" Segments Warning "qa.check.repeated",
    Corrupted "CORRUPTED_CHARACTERS" Segments Error "qa.check.corrupted",
    Untranslated "UNTRANSLATED_TEXT" Segments Warning "qa.check.untranslated",
    // only here: the Java version keeps the names of checks that it does not know
    SourceChanged "SOURCE_CHANGED" Segments Warning "qa.check.source_changed",
    Spelling "SPELLING" Segments Warning "qa.check.spelling",
    OpenQuery "OPEN_QUERY" Segments Warning "qa.check.open_query",
    // by an outside program, if there is one
    Grammar "LANGUAGETOOL" Segments Warning "qa.check.grammar",
    SameSource "SAME_SOURCE_DIFFERENT_TARGET" Consistency Warning "qa.check.same_source",
    SameTarget "SAME_TARGET_DIFFERENT_SOURCE" Consistency Warning "qa.check.same_target",
    Numbers "NUMBERS" Numbers Error "qa.check.numbers",
    Placeholders "PLACEHOLDERS" Numbers Error "qa.check.placeholders",
    Addresses "ADDRESSES" Numbers Warning "qa.check.addresses",
    End "END_PUNCTUATION" Punctuation Warning "qa.check.end",
    Brackets "UNPAIRED_BRACKETS" Punctuation Warning "qa.check.brackets",
    Quotes "UNPAIRED_QUOTES" Punctuation Warning "qa.check.quotes",
    Spacing "PUNCTUATION_SPACING" Punctuation Warning "qa.check.spacing",
    Capital "INITIAL_CAPITAL" Punctuation Warning "qa.check.capital",
    MissingTags "MISSING_TAGS" Tags Error "qa.check.missing_tags",
    ExtraTags "EXTRA_TAGS" Tags Error "qa.check.extra_tags",
    ChangedTags "CHANGED_TAGS" Tags Warning "qa.check.changed_tags",
    TagOrder "TAG_ORDER" Tags Warning "qa.check.tag_order",
    TermNotUsed "TERM_NOT_USED" Terms Warning "qa.check.term",
    ForbiddenWords "FORBIDDEN_WORDS" Terms Error "qa.check.words",
    ForbiddenTerm "FORBIDDEN_TERM" Terms Error "qa.check.forbidden_term",
    // only here
    OtherPlatform "TERM_OF_OTHER_PLATFORM" Terms Warning "qa.check.platform",
    TooLong "OVER_LENGTH_LIMIT" Length Error "qa.check.too_long",
    TooWide "OVER_PIXEL_LIMIT" Length Error "qa.check.too_wide",
    TooManyLines "OVER_LINE_COUNT" Length Error "qa.check.too_many_lines",
    // only here, as spelling
    LettersMissing "FONT_LACKS_LETTERS" Length Error "qa.check.letters",
    FontMissing "FONT_MISSING" Length Warning "qa.check.font",
    StyleMissing "STYLE_MISSING" Length Warning "qa.check.style",
    Ratio "LENGTH_RATIO" Length Warning "qa.check.ratio",
    Custom "CUSTOM_RULE" Custom Warning "qa.check.custom",
}

impl Check {
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|c| c.name() == name)
    }
}

/// Whether a check is made, and how serious what it finds is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setting {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
}

fn yes() -> bool {
    true
}

/// A check of one's own: when the source has something, the translation must have something, or must not.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rule {
    pub name: String,
    /// A regular expression; empty: for every segment.
    pub source: String,
    pub target: String,
    /// It must be in the translation; otherwise it must not.
    pub must_match: bool,
    pub severity: Severity,
}

/// What an export does when there are errors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Gate {
    /// Does not export until somebody corrects or ignores them.
    Block,
    /// Exports, and says how many there are.
    #[default]
    Warn,
}

/// The checks of a project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub format: u32,
    pub name: String,
    pub description: String,
    /// By their names; what is not here is as usual. Names of other versions stay.
    pub checks: BTreeMap<String, Setting>,
    pub forbidden_characters: String,
    pub forbidden_words: Vec<String>,
    /// In % of the source's length.
    pub length_ratio_min: u32,
    pub length_ratio_max: u32,
    /// Only for sources of so many characters.
    pub length_ratio_from: u32,
    pub custom_rules: Vec<Rule>,
    pub gate: Gate,
    pub check_on_confirm: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            format: FORMAT,
            name: text("qa.standard", &[]),
            description: String::new(),
            checks: BTreeMap::new(),
            forbidden_characters: String::new(),
            forbidden_words: Vec::new(),
            length_ratio_min: 50,
            length_ratio_max: 200,
            length_ratio_from: 20,
            custom_rules: Vec::new(),
            gate: Gate::default(),
            check_on_confirm: true,
        }
    }
}

const FORMAT: u32 = 1;

impl Profile {
    #[must_use]
    pub fn is_on(&self, check: Check) -> bool {
        self.checks.get(check.name()).is_none_or(|s| s.enabled)
    }

    #[must_use]
    pub fn severity(&self, check: Check) -> Severity {
        let own = self.checks.get(check.name()).and_then(|s| s.severity);
        own.unwrap_or(check.usual())
    }

    pub fn set(&mut self, check: Check, enabled: bool, severity: Severity) {
        self.checks.insert(
            check.name().to_owned(),
            Setting {
                enabled,
                severity: Some(severity),
            },
        );
    }

    /// From a file.
    ///
    /// # Errors
    /// When it is not a profile, or one of a newer version.
    pub fn read(json: &str) -> Result<Self> {
        let out: Self =
            serde_json::from_str(json).map_err(|e| Error::new("qa.not_a_profile", &[&e]))?;
        if out.format > FORMAT {
            return Err(Error::new("qa.newer", &[&out.format]));
        }
        Ok(out)
    }

    #[must_use]
    pub fn written(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Whether its own checks can be made.
    ///
    /// # Errors
    /// When one of the regular expressions is not valid, or a check has nothing to look for.
    pub fn check(&self) -> Result<()> {
        for rule in &self.custom_rules {
            if rule.target.is_empty() {
                return Err(Error::new("qa.rule.empty", &[&rule.name]));
            }
            Pattern::new(&rule.source)?;
            Pattern::new(&rule.target)?;
        }
        Ok(())
    }
}

/// The profile of a project, and those of the languages that have one of their own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profiles {
    pub all: Profile,
    pub languages: BTreeMap<String, Profile>,
}

impl Profiles {
    #[must_use]
    pub fn of(&self, language: &Language) -> &Profile {
        self.languages
            .get(&language.to_string())
            .or_else(|| self.languages.get(language.base()))
            .unwrap_or(&self.all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_of_the_java_version() {
        let java = r#"{"format":1,"name":"Standard","description":"","checks":{
            "EMPTY_TARGET":{"enabled":false,"severity":"WARNING"},"SOME_LATER_CHECK":{"enabled":true}},
            "forbiddenWords":["x"],"lengthRatioMin":40,"gate":"WARN","unknown":7,
            "customRules":[{"name":"n","target":"\\d","mustMatch":true,"severity":"ERROR"}]}"#;
        let p = Profile::read(java).unwrap();
        assert!(!p.is_on(Check::Empty) && p.is_on(Check::Numbers));
        assert_eq!(p.severity(Check::Empty), Severity::Warning);
        assert_eq!((p.length_ratio_min, p.length_ratio_max), (40, 200));
        assert_eq!(p.gate, Gate::Warn);
        assert!(p.custom_rules[0].must_match && p.check().is_ok());
        let written = p.written();
        assert!(written.contains("SOME_LATER_CHECK") && written.contains("forbiddenWords"));
        assert_eq!(Profile::read(&written).unwrap(), p);
        assert_eq!(Profile::read("{\"format\":2}").unwrap_err().key, "qa.newer");
        assert_eq!(Profile::read("[").unwrap_err().key, "qa.not_a_profile");
    }

    #[test]
    fn a_language_with_its_own() {
        let mut all = Profiles::default();
        let own = Profile {
            name: "Spanish".into(),
            ..Profile::default()
        };
        all.languages.insert("es".into(), own);
        assert_eq!(all.of(&"es-AR".parse().unwrap()).name, "Spanish");
        assert_ne!(all.of(&"fr".parse().unwrap()).name, "Spanish");
    }
}
