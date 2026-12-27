// SPDX-License-Identifier: GPL-3.0-or-later
//! The sentence rules, read from SRX 2.0 files.
//!
//! How rules are applied is translated from OmegaT (`org.omegat.core.segmentation.Segmenter`, `SRX`, `Rule`):
//! Copyright (C) 2000-2006 Keith Godfrey, Maxym Mykhalchuk and Henry Pijffers; 2008-2015 Alex Buloichik, Aaron
//! Madlon-Kay and others; GPL-3.0-or-later, <https://www.omegat.org/>.

use std::{collections::BTreeSet, fmt::Write as _};

use quick_xml::{Reader, events::Event};

use super::pattern::Pattern;
use crate::{
    Error, Language, Result,
    formats::xml::{attribute, reference},
};

/// OmegaT's rules, the ones a new project starts with.
pub const DEFAULT: &str = include_str!("../../data/default.srx");

struct Rule {
    breaks: bool,
    before: Pattern,
    after: Pattern,
}

/// The rules for one language.
pub struct Rules {
    /// Already in the order they are looked at: the last one that applies decides, so the first rule of the file wins.
    rules: Vec<Rule>,
}

/// A whole rules file, not yet for one language.
pub struct RulesFile {
    cascade: bool,
    /// A pattern for the language's code, and the name of a set of rules.
    maps: Vec<(String, String)>,
    sets: Vec<(String, Vec<RawRule>)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct RawRule {
    pub breaks: bool,
    pub before: String,
    pub after: String,
}

impl RulesFile {
    /// One without rules, in which every set that is for a language counts.
    pub(super) fn empty() -> Self {
        Self {
            cascade: true,
            maps: Vec::new(),
            sets: Vec::new(),
        }
    }

    /// Puts a set for all languages before the others.
    pub(super) fn put_first(&mut self, name: &str, rules: Vec<RawRule>) {
        self.cascade = true;
        self.maps.insert(0, (".*".to_owned(), name.to_owned()));
        self.sets.insert(0, (name.to_owned(), rules));
    }

    /// As an SRX file.
    pub(super) fn write(&self) -> String {
        let quoted = |s: &str| quick_xml::escape::escape(s).into_owned();
        // spaces and line ends as they are
        let mut out = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<srx xmlns=\"http://www.lisa.org/srx20\" version=\"2.0\">\n\
             <header segmentsubflows=\"yes\" cascade=\"{}\"/>\n<body>\n<languagerules>\n",
            if self.cascade { "yes" } else { "no" }
        );
        for (name, rules) in &self.sets {
            let _ = writeln!(out, "<languagerule languagerulename=\"{}\">", quoted(name));
            for r in rules {
                let _ = writeln!(
                    out,
                    "<rule break=\"{}\"><beforebreak>{}</beforebreak><afterbreak>{}</afterbreak></rule>",
                    if r.breaks { "yes" } else { "no" },
                    quoted(&r.before),
                    quoted(&r.after)
                );
            }
            out.push_str("</languagerule>\n");
        }
        out.push_str("</languagerules>\n<maprules>\n");
        for (pattern, name) in &self.maps {
            let _ = writeln!(
                out,
                "<languagemap languagepattern=\"{}\" languagerulename=\"{}\"/>",
                quoted(pattern),
                quoted(name)
            );
        }
        out.push_str("</maprules>\n</body>\n</srx>\n");
        out
    }

    /// # Errors
    /// When the file is not XML, or not SRX.
    pub fn read(srx: &str) -> Result<Self> {
        let wrong = |e: &dyn std::fmt::Display| Error::new("srx.wrong", &[e]);
        let mut reader = Reader::from_str(srx);
        let mut out = Self {
            cascade: false,
            maps: Vec::new(),
            sets: Vec::new(),
        };
        let mut rule: Option<RawRule> = None;
        let mut text = String::new();
        let mut seen = false;
        loop {
            match reader.read_event().map_err(|e| wrong(&e))? {
                Event::Start(e) | Event::Empty(e) => {
                    let get = |name: &str| attribute(&e, name);
                    text.clear();
                    match e.local_name().as_ref() {
                        "srx" => seen = true,
                        "header" => out.cascade = get("cascade").as_deref() == Some("yes"),
                        "languagemap" => out.maps.push((
                            get("languagepattern").unwrap_or_default(),
                            get("languagerulename").unwrap_or_default(),
                        )),
                        "languagerule" => out
                            .sets
                            .push((get("languagerulename").unwrap_or_default(), Vec::new())),
                        "rule" => {
                            rule = Some(RawRule {
                                breaks: get("break").as_deref() != Some("no"),
                                ..RawRule::default()
                            });
                        }
                        _ => {}
                    }
                }
                Event::Text(t) => text.push_str(&t.xml10_content()),
                Event::CData(t) => text.push_str(&t.xml10_content()),
                Event::GeneralRef(r) => {
                    text.push_str(&reference(&r).unwrap_or_default());
                }
                Event::End(e) => match (e.local_name().as_ref(), rule.as_mut()) {
                    ("beforebreak", Some(r)) => r.before = std::mem::take(&mut text),
                    ("afterbreak", Some(r)) => r.after = std::mem::take(&mut text),
                    ("rule", Some(_)) => {
                        if let (Some((_, set)), Some(r)) = (out.sets.last_mut(), rule.take()) {
                            set.push(r);
                        }
                    }
                    _ => {}
                },
                Event::Eof => break,
                _ => {}
            }
        }
        if seen { Ok(out) } else { Err(wrong(&"<srx>")) }
    }

    /// The rules for a language, compiled.
    ///
    /// # Errors
    /// When a rule is not a valid pattern: the message names it.
    pub fn for_language(&self, language: &Language) -> Result<Rules> {
        let code = language.code();
        let mut raw: Vec<&RawRule> = Vec::new();
        for (pattern, name) in &self.maps {
            // the whole code, and capital letters or not are the same ("EN.*")
            if !regex::Regex::new(&format!("(?i)^(?:{pattern})$"))
                .map_err(|e| Error::new("pattern.wrong", &[pattern, &e]))?
                .is_match(code)
            {
                continue;
            }
            if let Some((_, set)) = self.sets.iter().find(|(n, _)| n == name) {
                raw.extend(set);
            }
            if !self.cascade {
                break;
            }
        }
        let rules = raw
            .into_iter()
            .rev()
            .map(|r| {
                Ok(Rule {
                    breaks: r.breaks,
                    before: Pattern::new(&r.before)?,
                    after: Pattern::new(&r.after)?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Rules { rules })
    }
}

impl Rules {
    /// Where the text is cut: places inside it, in order.
    #[must_use]
    pub fn breaks(&self, text: &str) -> BTreeSet<usize> {
        let mut breaks = BTreeSet::new();
        let mut not = BTreeSet::new();
        for rule in &self.rules {
            let (into, from) = if rule.breaks {
                (&mut breaks, &mut not)
            } else {
                (&mut not, &mut breaks)
            };
            rule.places(text, |at| {
                into.insert(at);
                from.remove(&at);
            });
        }
        breaks
    }
}

impl Rule {
    /// Where the rule applies: "before" ends exactly where "after" starts.
    fn places(&self, text: &str, mut found: impl FnMut(usize)) {
        let before = self.before.find_all(text);
        if before.is_empty() {
            return;
        }
        let after = self.after.find_all(text);
        let mut after = after.iter().peekable();
        for (_, end) in before {
            while after.next_if(|(start, _)| *start < end).is_some() {}
            match after.peek() {
                Some((start, _)) if *start == end => found(end),
                Some(_) => {}
                None => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = r#"<srx version="2.0"><header segmentsubflows="yes" cascade="yes"/><body><languagerules>
        <languagerule languagerulename="English"><rule break="no"><beforebreak>\bMr\.</beforebreak>
            <afterbreak>\s</afterbreak></rule></languagerule>
        <languagerule languagerulename="All"><rule break="yes"><beforebreak>[\.\?]+</beforebreak>
            <afterbreak>\s&#x2B;</afterbreak></rule></languagerule>
        </languagerules><maprules><languagemap languagepattern="EN.*" languagerulename="English"/>
        <languagemap languagepattern=".*" languagerulename="All"/></maprules></body></srx>"#;

    fn breaks(lang: &str, text: &str) -> Vec<usize> {
        let rules = RulesFile::read(SMALL)
            .and_then(|f| f.for_language(&lang.parse()?))
            .unwrap();
        rules.breaks(text).into_iter().collect()
    }

    #[test]
    fn the_first_rule_wins() {
        assert_eq!(breaks("en-GB", "Mr. A came. So?"), [11]);
        assert_eq!(breaks("es", "Mr. A came. So?"), [3, 11]);
    }

    #[test]
    fn written_and_read_again() {
        for text in [SMALL, DEFAULT] {
            let one = RulesFile::read(text).unwrap();
            let two = RulesFile::read(&one.write()).unwrap();
            assert_eq!(
                (one.cascade, &one.maps, &one.sets),
                (two.cascade, &two.maps, &two.sets)
            );
        }
    }

    #[test]
    fn a_wrong_file_or_rule_says_so() {
        assert!(RulesFile::read("<a/>").is_err());
        assert!(RulesFile::read("<srx><b>").is_err() || RulesFile::read("<srx></b>").is_err());
        let bad = SMALL.replace(r"\bMr\.", "(");
        let e = RulesFile::read(&bad)
            .unwrap()
            .for_language(&"en".parse().unwrap())
            .err()
            .unwrap();
        assert_eq!((e.key, e.with[0].as_str()), ("pattern.wrong", "("));
    }

    #[test]
    fn the_default_rules_are_valid_for_every_language_they_name() {
        let file = RulesFile::read(DEFAULT).unwrap();
        for (pattern, _) in &file.maps {
            let code = pattern.replace(".*", "");
            let code = if code.is_empty() { "es" } else { &code };
            if let Err(e) = code.parse().and_then(|l| file.for_language(&l)) {
                panic!("{pattern}: {e}");
            }
        }
    }
}
