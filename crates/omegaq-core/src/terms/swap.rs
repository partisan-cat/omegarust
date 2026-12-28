// SPDX-License-Identifier: GPL-3.0-or-later
//! Known terms put into the translation of a match that is not quite the same: when all that the text has instead of
//! "health potion" is "mana potion", and the term bases know both, the translation gets the other one.
//!
//! Only terms as they are in the term base, apart from capitals: another ending would need another ending in the
//! translation too, and nobody here knows which.

use std::ops::Range;

use super::{Glossary, Hit, same};
use crate::{Text, tm::delta::aligned};

/// A match's translation with other terms.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Swapped {
    pub target: Text,
    /// Where the new ones are in it.
    pub places: Vec<Range<usize>>,
    /// Each translation that was there, and the one there is now.
    pub terms: Vec<(String, String)>,
}

/// The places of the terms of a text that are written as in the term base. Of terms inside others, only the longest.
fn whole<'a>(text: &Text, hits: &'a [Hit]) -> Vec<(Range<usize>, &'a Hit)> {
    let mut all: Vec<(Range<usize>, &Hit)> = hits
        .iter()
        .flat_map(|h| h.places.iter().map(move |r| (r.clone(), h)))
        .filter(|(r, h)| same(&text.chars()[r.clone()], &h.term))
        .collect();
    all.sort_by_key(|(r, _)| (std::cmp::Reverse(r.len()), r.start));
    let mut out: Vec<(Range<usize>, &Hit)> = Vec::new();
    for (r, h) in all {
        if !out.iter().any(|(o, _)| r.start < o.end && o.start < r.end) {
            out.push((r, h));
        }
    }
    out.sort_by_key(|(r, _)| r.start);
    out
}

/// With the capitals of what was there.
fn like(new: &str, old: &str) -> String {
    let upper = |s: &str| s.chars().any(char::is_uppercase) && !s.chars().any(char::is_lowercase);
    let mut rest = new.chars();
    let (Some(a), Some(b)) = (rest.next(), old.chars().next()) else {
        return new.to_owned();
    };
    if upper(old) && old.chars().filter(|c| c.is_uppercase()).count() > 1 {
        new.to_uppercase()
    } else if b.is_uppercase() && a.is_lowercase() {
        a.to_uppercase().chain(rest).collect()
    } else {
        new.to_owned()
    }
}

impl Glossary {
    /// Puts the terms of a text into the translation of its match, for those that the match's source has at the same
    /// place. `None`: there is nothing to put in, or it is not clear where. `ids` say which segment it is.
    #[must_use]
    pub fn swapped(
        &self,
        source: &Text,
        matched: &Text,
        target: &Text,
        ids: &[&str],
    ) -> Option<Swapped> {
        if self.is_empty() {
            return None;
        }
        let (source, matched) = (source.clone().composed(), matched.clone().composed());
        let now = self.terms_of(source.chars(), ids);
        let before = self.terms_of(matched.chars(), ids);
        let (now, before) = (whole(&source, &now), whole(&matched, &before));
        let spans = aligned(&source, &matched);
        // the term that the text has at the place of this one
        let instead = |old: &Range<usize>| {
            let start = spans
                .iter()
                .find(|(o, _)| o.start == old.start && !o.is_empty())?;
            let end = spans
                .iter()
                .find(|(o, _)| o.end == old.end && !o.is_empty())?;
            let new = start.1.start..end.1.end;
            now.iter().find(|(r, _)| *r == new).map(|(_, h)| *h)
        };
        let cut = self.cut(target);
        // the terms of the match, each once
        let mut seen: Vec<&str> = Vec::new();
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        for (_, hit) in &before {
            if seen.contains(&hit.term.as_str()) {
                continue;
            }
            seen.push(&hit.term);
            let own: Vec<_> = before.iter().filter(|(_, h)| h.term == hit.term).collect();
            let others: Vec<_> = own.iter().map(|(r, _)| instead(r)).collect();
            // the same new one everywhere
            let Some(new) = others.first().copied().flatten() else {
                continue;
            };
            let all = others.iter().all(|o| o.is_some_and(|o| o.term == new.term));
            if !all || same(&new.term, &hit.term) {
                continue;
            }
            let Some(better) = new.good().next().map(|t| &t.text) else {
                continue;
            };
            let there = hit.good().find_map(|t| {
                let places = self.places_in(t, &cut);
                let right = |r: &Range<usize>| same(&target.chars()[r.clone()], &t.text);
                (places.len() == own.len() && places.iter().all(right)).then_some((t, places))
            });
            let Some((old, places)) = there else {
                continue;
            };
            if same(&old.text, better) {
                continue;
            }
            for r in places {
                let text = like(better, &target.chars()[r.clone()]);
                edits.push((r, text));
            }
        }
        edits.sort_by_key(|(r, _)| r.start);
        if edits.is_empty() || edits.windows(2).any(|w| w[0].0.end > w[1].0.start) {
            return None;
        }
        let mut out = Swapped::default();
        let mut at = 0;
        for (r, text) in edits {
            out.target.push_text(&target.slice(at..r.start));
            let start = out.target.chars().len();
            out.target.push_str(&text);
            out.places.push(start..out.target.chars().len());
            out.terms.push((target.chars()[r.clone()].to_owned(), text));
            at = r.end;
        }
        out.target
            .push_text(&target.slice(at..target.chars().len()));
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_go_into_a_match() {
        let file = std::env::temp_dir().join(format!("omegaq-swap-{}.tsv", std::process::id()));
        std::fs::write(
            &file,
            "health potion\tpoción de vida\nmana potion\tpoción de maná\nelixir\telixir\nsword\tespada\naxe\thacha\nbow\tarco\nbow\treverencia\t[ID: emote]\nshield\tescudo\nshield\tbroquel\n",
        )
        .unwrap();
        let (en, es) = ("en".parse().unwrap(), "es".parse().unwrap());
        let (g, _) = Glossary::open(&en, &es, &[(file.clone(), false)]);
        let of = |source: &str, matched: &str, target: &str| {
            let [s, m, t] = [source, matched, target].map(Text::from);
            g.swapped(&s, &m, &t, &["item", ""])
                .map(|s| s.target.chars().to_owned())
        };
        // a part of the term is the same in both
        assert_eq!(
            of(
                "Drink a mana potion now",
                "Drink a health potion now",
                "Bebe una poción de vida ya"
            )
            .as_deref(),
            Some("Bebe una poción de maná ya")
        );
        // "a" and "an", and capitals
        assert_eq!(
            of("Take an axe!", "Take a sword!", "¡Espada en mano!").as_deref(),
            Some("¡Hacha en mano!")
        );
        // two at a time, and one that is twice
        assert_eq!(
            of(
                "Axe and bow, axe",
                "Sword and shield, sword",
                "Espada y escudo, espada"
            )
            .as_deref(),
            Some("Hacha y arco, hacha")
        );
        for (source, matched, target) in [
            // another ending: the translation may need another one too
            (
                "Drink mana potions",
                "Drink a health potion",
                "Bebe una poción de vida",
            ),
            ("Two swords", "Two axes", "Dos hachas"),
            // the term is not in the translation, or more often than in the source
            ("an axe", "a sword", "un sable"),
            ("an axe", "a sword", "espada, espada"),
            // more than the term differs at that place
            ("a big heavy axe thing", "a sword", "una espada"),
            ("the same axe", "the same axe", "el hacha"),
            // changed places are not looked for
            ("axe or sword", "sword or axe", "espada o hacha"),
        ] {
            assert_eq!(of(source, matched, target), None, "{source}");
        }
        let mut target = Text::from("Usa ");
        target.push_numbered(crate::text::TagKind::Open, "<b>", 1);
        target.push_str("espada");
        target.push_numbered(crate::text::TagKind::Close, "</b>", 1);
        let got = g
            .swapped(&"Use axe".into(), &"Use sword".into(), &target, &[])
            .unwrap();
        assert_eq!(got.target.tags(), target.tags());
        assert_eq!(got.terms, [("espada".to_owned(), "hacha".to_owned())]);
        assert_eq!(&got.target.chars()[got.places[0].clone()], "hacha");
        std::fs::remove_file(&file).unwrap();
    }
}
