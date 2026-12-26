// SPDX-License-Identifier: GPL-3.0-or-later
//! Grammar and style by LanguageTool, a program of its own: what it is asked, and what its answers mean. The talking is
//! in the crate `omegaq-net`, since nothing here uses a network.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::{
    Error, Language, Result, Text,
    message::text,
    qa::{Check, Finding, Item, Profile},
    text::{PLACE, Piece},
};

/// What QA looks for itself, or what is no mistake in a segment, which often is no sentence.
const NOT_THESE: &str = "WHITESPACE_RULE,UPPERCASE_SENTENCE_START,COMMA_PARENTHESIS_WHITESPACE";
/// Spelling: the dictionaries here do that, if there is one.
const TYPOS: [&str; 2] = ["TYPOS", "SPELL"];
/// So many corrections are told.
const CORRECTIONS: usize = 3;

/// Something that LanguageTool found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Where, in the characters of the translation.
    pub range: Range<usize>,
    pub message: String,
    pub corrections: Vec<String>,
    /// The name of its rule.
    pub rule: String,
}

#[derive(Serialize)]
struct Part<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    markup: Option<&'a str>,
    #[serde(rename = "interpretAs", skip_serializing_if = "Option::is_none")]
    as_text: Option<&'a str>,
}

#[derive(Serialize)]
struct Data<'a> {
    annotation: Vec<Part<'a>>,
}

/// What a language is called there: its own name, or the one that has most rules.
#[must_use]
pub fn code_for(language: &Language, known: &[String]) -> Option<String> {
    let usual = match language.base() {
        "en" => "en-US",
        "pt" => "pt-BR",
        "de" => "de-DE",
        "ca" => "ca-ES",
        base => base,
    };
    let is = |code: &str| {
        let mut all = known.iter();
        all.find(|k| k.eq_ignore_ascii_case(code)).cloned()
    };
    is(language.code())
        .or_else(|| is(usual))
        .or_else(|| is(language.base()))
        .or_else(|| {
            let of_base = |k: &&String| k.split('-').next() == Some(language.base());
            known.iter().find(of_base).cloned()
        })
}

/// The fields of a question about a translation. `code` is [`code_for`] its language, `mother` that of the source;
/// `spelling` says whether it looks for words that it does not know, too.
#[must_use]
pub fn question(
    target: &Text,
    code: &str,
    mother: Option<&str>,
    spelling: bool,
) -> Vec<(&'static str, String)> {
    let parts = target.pieces().map(|piece| match piece {
        Piece::Chars(s) => Part {
            text: Some(s),
            markup: None,
            as_text: None,
        },
        // a placeholder is read as a word, a line break as one, and bold as nothing
        Piece::Tag(t) => Part {
            text: None,
            markup: Some(&t.code),
            as_text: match t.kind.is_text() {
                true if t.is_break() || t.code == r"\n" => Some("\n"),
                true if t.code.starts_with('<') || t.code.starts_with('[') => None,
                true => Some("X"),
                false => None,
            },
        },
    });
    let data = Data {
        annotation: parts.collect(),
    };
    let mut out = vec![
        ("data", serde_json::to_string(&data).unwrap_or_default()),
        ("language", code.to_owned()),
        ("disabledRules", NOT_THESE.to_owned()),
    ];
    out.extend(mother.map(|m| ("motherTongue", m.to_owned())));
    if !spelling {
        out.push(("disabledCategories", TYPOS.join(",")));
    }
    out
}

#[derive(Deserialize)]
struct Answer {
    matches: Vec<Match>,
}

#[derive(Deserialize)]
struct Match {
    #[serde(default)]
    message: String,
    #[serde(default)]
    replacements: Vec<Replacement>,
    offset: usize,
    length: usize,
    rule: Rule,
}

#[derive(Deserialize)]
struct Replacement {
    #[serde(default)]
    value: String,
}

#[derive(Deserialize)]
struct Rule {
    id: String,
    category: Option<Category>,
}

#[derive(Deserialize)]
struct Category {
    #[serde(default)]
    id: String,
}

/// Where each place of the question is in the translation. The program counts as Java does, and a tag as all of its
/// code.
fn place(target: &Text, offset: usize) -> usize {
    let (mut left, mut at) = (offset, 0);
    for piece in target.pieces() {
        match piece {
            Piece::Chars(s) => {
                for c in s.chars() {
                    if left == 0 {
                        return at;
                    }
                    left = left.saturating_sub(c.len_utf16());
                    at += c.len_utf8();
                }
            }
            Piece::Tag(t) => {
                if left == 0 {
                    return at;
                }
                let long = t.code.encode_utf16().count();
                if left < long {
                    // inside of a tag: at its start
                    return at;
                }
                left -= long;
                at += PLACE.len_utf8();
            }
        }
    }
    at
}

/// What an answer says about a translation.
///
/// # Errors
/// When it is not an answer of LanguageTool.
pub fn answer(json: &str, target: &Text, spelling: bool) -> Result<Vec<Problem>> {
    let answer: Answer =
        serde_json::from_str(json).map_err(|_| Error::new("grammar.answer", &[]))?;
    let own = |m: &Match| {
        let category = m.rule.category.as_ref().map_or("", |c| c.id.as_str());
        spelling || !TYPOS.contains(&category)
    };
    let all = answer.matches.into_iter().filter(own).filter_map(|m| {
        let start = place(target, m.offset);
        let end = place(target, m.offset + m.length).max(start);
        let found = target.chars().get(start..end).unwrap_or_default();
        // two placeholders in a row are no word written twice
        if !found.is_empty() && found.chars().all(|c| c == PLACE || c.is_whitespace()) {
            return None;
        }
        // a correction would have the word that a tag was read as
        let tag = found.contains(PLACE);
        let corrections = m.replacements.into_iter().map(|r| r.value);
        Some(Problem {
            range: start..end,
            message: m.message.split_whitespace().collect::<Vec<_>>().join(" "),
            corrections: corrections
                .filter(|c| !tag && !c.trim().is_empty())
                .take(CORRECTIONS)
                .collect(),
            rule: m.rule.id,
        })
    });
    Ok(all.collect())
}

/// The problems as findings of QA.
#[must_use]
pub fn findings(item: &Item, problems: &[Problem], profile: &Profile) -> Vec<Finding> {
    let Some(target) = item
        .target
        .as_ref()
        .filter(|_| profile.is_on(Check::Grammar))
    else {
        return Vec::new();
    };
    let one = |p: &Problem| {
        let word = target.chars().get(p.range.clone()).unwrap_or_default();
        let word = word.replace(PLACE, "…");
        let mut message = text("grammar.found", &[p.message.trim_end_matches('.'), &word]);
        if !p.corrections.is_empty() {
            message += &text("grammar.corrections", &[&p.corrections.join(", ")]);
        }
        Finding {
            segment: item.segment,
            document: item.document,
            row: item.row,
            check: Check::Grammar,
            severity: profile.severity(Check::Grammar),
            message,
            detail: p.rule.clone(),
        }
    };
    // OmegaQ has that check itself: not twice
    let twice =
        |p: &&Problem| p.rule.ends_with("WORD_REPEAT_RULE") && profile.is_on(Check::RepeatedWords);
    problems.iter().filter(|p| !twice(p)).map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TagKind;

    /// "Los 😀 {name} son y y"
    fn target() -> Text {
        let mut t = Text::from("Los 😀 ");
        t.push_tag(TagKind::Marked, "{name}");
        t.push_str(" son y y");
        t
    }

    #[test]
    fn tags_are_told_apart() {
        let q = question(&target(), "es-AR", Some("en-US"), false);
        assert_eq!(
            q[0].1,
            r#"{"annotation":[{"text":"Los 😀 "},{"markup":"{name}","interpretAs":"X"},{"text":" son y y"}]}"#
        );
        assert!(q.contains(&("disabledCategories", "TYPOS,SPELL".into())));
        assert!(
            !question(&target(), "es", None, true)
                .iter()
                .any(|q| q.0 == "disabledCategories")
        );
        let mut bold = Text::from("a");
        bold.push_tag(TagKind::Open, "<w:b/>");
        bold.push_tag(TagKind::Marked, "[b]");
        bold.push_tag(TagKind::Literal, "\n");
        let q = &question(&bold, "es", None, true)[0].1;
        assert!(
            q.contains(
                r#"{"markup":"<w:b/>"},{"markup":"[b]"},{"markup":"\n","interpretAs":"\n"}"#
            ),
            "{q}"
        );
    }

    #[test]
    fn places_are_those_of_the_translation() {
        // the emoji is two for Java, the tag six
        let json = r#"{"matches":[
            {"message":"Posible error:  repetición.","replacements":[{"value":"y"}],"offset":18,"length":3,
             "rule":{"id":"REPEAT","category":{"id":"MISC"}}},
            {"message":"?","offset":4,"length":2,"rule":{"id":"SPELLER","category":{"id":"TYPOS"}}}]}"#;
        let t = target();
        let all = answer(json, &t, false).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(&t.chars()[all[0].range.clone()], "y y");
        let all = answer(json, &t, true).unwrap();
        assert_eq!(&t.chars()[all[1].range.clone()], "😀");
        let item = Item {
            target: Some(t),
            ..Item::default()
        };
        let found = findings(&item, &all, &Profile::default());
        assert_eq!(
            found[0].message,
            "Posible error: repetición: \"y y\". Perhaps: y"
        );
        assert_eq!(found[0].kind(), "LANGUAGETOOL:REPEAT");
        let twice = json.replace("REPEAT", "SPANISH_WORD_REPEAT_RULE");
        let twice = answer(&twice, item.target.as_ref().unwrap(), false).unwrap();
        assert!(findings(&item, &twice, &Profile::default()).is_empty());
        assert!(answer("<html>", &Text::default(), true).is_err());
    }

    #[test]
    fn languages_are_found_by_their_names_there() {
        let known = ["es", "es-AR", "en-US", "en-GB", "de-DE", "ja-JP"].map(str::to_owned);
        let of = |code: &str| code_for(&code.parse().unwrap(), &known);
        assert_eq!(of("es-AR").as_deref(), Some("es-AR"));
        assert_eq!(of("es-MX").as_deref(), Some("es"));
        assert_eq!(of("en").as_deref(), Some("en-US"));
        assert_eq!(of("de-AT").as_deref(), Some("de-DE"));
        assert_eq!(of("ja").as_deref(), Some("ja-JP"));
        assert_eq!(of("eu"), None);
    }
}
