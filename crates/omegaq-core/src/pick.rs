// SPDX-License-Identifier: GPL-3.0-or-later
//! What a source has that usually goes into the translation as it is, to be put in without typing it: tags, numbers,
//! addresses, and the translations of its terms.
//!
//! From OmegaQ's Java version (`AutoPick`).

use std::{ops::Range, sync::LazyLock};

use regex::Regex;

use crate::{Tag, TagKind, Text, terms::Hit, text::PLACE};

static NUMBER: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\p{Nd}+(?:[.,\x{A0}\x{202F}' ]\p{Nd}+)*").ok());
static ADDRESS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r#"(?:https?://|www\.)[^\s<>"\x{FFFC}]+|[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}"#,
    )
    .ok()
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Pair,
    Tag,
    Number,
    Address,
    Term,
}

impl Kind {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Pair => "pair",
            Self::Tag => "tag",
            Self::Number => "number",
            Self::Address => "address",
            Self::Term => "term",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Chars(String),
    Tag(Tag),
    /// They go around what is selected.
    Pair(Tag, Tag),
}

/// Something to put in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    pub what: What,
    /// Where it is in the source.
    pub place: usize,
    /// The translation has it as often as the source.
    pub used: bool,
}

/// The things of a segment, in the source's order. Pairs are for something that is selected.
#[must_use]
pub fn items(source: &Text, target: &Text, terms: &[Hit], selected: bool) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    let places = source.chars().match_indices(PLACE).map(|(i, _)| i);
    // two "%s" are the same tag
    let same = |a: &Tag, b: &Tag| {
        a.kind == b.kind && a.code == b.code && (a.kind.is_text() || a.number == b.number)
    };
    let times = |text: &Text, tag: &Tag| text.tags().iter().filter(|t| same(t, tag)).count();
    for (i, (tag, place)) in source.tags().iter().zip(places).enumerate() {
        if source.tags()[..i].iter().any(|t| same(t, tag)) {
            continue;
        }
        if selected && let Some(close) = closing(source, i) {
            out.push(Item {
                kind: Kind::Pair,
                what: What::Pair(tag.clone(), close.clone()),
                place,
                used: false,
            });
        }
        out.push(Item {
            kind: Kind::Tag,
            what: What::Tag(tag.clone()),
            place,
            used: times(target, tag) >= times(source, tag),
        });
    }
    let (from, to) = (source.chars(), target.chars());
    let mut add = |kind, chars: &str, place| {
        let what = What::Chars(chars.to_owned());
        if !out.iter().any(|i| i.what == what) {
            let used = to.matches(chars).count() >= from.matches(chars).count();
            out.push(Item {
                kind,
                what,
                place,
                used,
            });
        }
    };
    let mut taken: Vec<Range<usize>> = Vec::new();
    for m in ADDRESS.iter().flat_map(|r| r.find_iter(from)) {
        // not what ends the sentence
        let ends = ['.', ',', ':', ';', '!', '?', ')', '\'', '”', '’'];
        let address = m.as_str().trim_end_matches(ends);
        add(Kind::Address, address, m.start());
        taken.push(m.start()..m.start() + address.len());
    }
    for m in NUMBER.iter().flat_map(|r| r.find_iter(from)) {
        if !taken.iter().any(|t| t.contains(&m.start())) {
            add(Kind::Number, m.as_str(), m.start());
        }
    }
    let there = to.to_lowercase();
    for hit in terms {
        let place = hit.places.first().map_or(from.len(), |p| p.start);
        for target in hit.good() {
            let what = What::Chars(target.text.clone());
            if !out.iter().any(|i| i.what == what) {
                out.push(Item {
                    kind: Kind::Term,
                    what,
                    place,
                    used: there.contains(&target.text.to_lowercase()),
                });
            }
        }
    }
    out.sort_by_key(|i| (i.place, i.kind));
    out
}

/// The other half of an opening tag.
fn closing(source: &Text, i: usize) -> Option<&Tag> {
    let tag = &source.tags()[i];
    let kind = match tag.kind {
        TagKind::Open => TagKind::Close,
        TagKind::Marked => TagKind::Marked,
        _ => return None,
    };
    let later = &source.tags()[i + 1..];
    later
        .iter()
        .find(|t| t.kind == kind && t.number == tag.number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{formats::Mark, terms::Target};

    fn shown(items: &[Item]) -> Vec<String> {
        items
            .iter()
            .map(|i| {
                let text = match &i.what {
                    What::Chars(c) => c.clone(),
                    What::Tag(t) => t.code.clone(),
                    What::Pair(a, b) => format!("{}…{}", a.code, b.code),
                };
                format!("{}{text}", if i.used { "+" } else { "" })
            })
            .collect()
    }

    #[test]
    fn things_in_the_order_of_the_source() {
        let rules: Vec<_> = [r"</?b>", r"%s"]
            .iter()
            .map(|p| Mark::own(p).unwrap().compiled().unwrap())
            .collect();
        let mark = |t: &str| Text::from(t).marked(&rules, &[]).0;
        let source =
            mark("<b>Save</b> 1,500 files of %s and %s at https://a.org/x1 (www.b.org). 20 files");
        let term = Hit {
            term: "file".into(),
            places: vec![source.chars().find("files").map(|i| i..i + 5).unwrap()],
            targets: vec![
                Target {
                    text: "archivo".into(),
                    ..Target::default()
                },
                Target {
                    text: "fichero".into(),
                    forbidden: true,
                    ..Target::default()
                },
            ],
        };
        let terms = [term];
        let target = mark("Guardá 1,500 archivos de %s").marks_like(&source);
        assert_eq!(
            shown(&items(&source, &target, &terms, false)),
            [
                "<b>",
                "</b>",
                "+1,500",
                "+archivo",
                "%s",
                "https://a.org/x1",
                "www.b.org",
                "20"
            ]
        );
        let with = items(&source, &target, &terms, true);
        assert_eq!(shown(&with)[..3], ["<b>…</b>", "<b>", "</b>"]);
        assert_eq!(with[0].kind, Kind::Pair);
        assert!(items(&Text::from("Nothing"), &target, &[], true).is_empty());
    }
}
