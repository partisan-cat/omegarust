// SPDX-License-Identifier: GPL-3.0-or-later
//! The platforms of a project: `PlayStation`, `Xbox`, `Switch`. The segment's ID says for which one a segment is, and a
//! term can be for one of them only, by its name.

use serde::{Deserialize, Serialize};

use super::place::{Place, with_rule};

/// A platform, and what the IDs of its segments have.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Platform {
    pub name: String,
    /// Words of the IDs, with commas, as in the rule of a term: `PS, PS5, /^sie_/`.
    pub ids: String,
}

impl Platform {
    /// Those that most games have.
    #[must_use]
    pub fn usual() -> Vec<Self> {
        [
            ("PlayStation", "PS, PS4, PS5, SIE, DualSense"),
            ("Xbox", "XB1, XBO, XSX, GDK"),
            ("Nintendo Switch", "NX, NSW, Nintendo, JoyCon"),
            ("PC", "Steam, KBM"),
            ("Mobile", "iOS, Android"),
        ]
        .map(|(name, ids)| Self {
            name: name.to_owned(),
            ids: ids.to_owned(),
        })
        .into()
    }

    /// Its name is one of its words too.
    fn rule(&self) -> String {
        let all = [&self.name, &self.ids].map(|s| s.trim().trim_end_matches(','));
        let all: Vec<&str> = all.into_iter().filter(|s| !s.is_empty()).collect();
        all.join(", ")
    }
}

/// The platforms of a project, ready to be recognised.
#[derive(Debug, Default)]
pub struct Platforms(Vec<(Platform, Place)>);

impl Platforms {
    #[must_use]
    pub fn new(all: &[Platform]) -> Self {
        let named = all.iter().filter(|p| !p.name.trim().is_empty());
        let place = |p: &Platform| Place::of(&with_rule("", &p.rule())).unwrap_or_default();
        Self(named.map(|p| (p.clone(), place(p))).collect())
    }

    /// The names of the platforms that a segment with this ID, or this context, is for. Most often none or one.
    #[must_use]
    pub fn of(&self, ids: &[&str]) -> Vec<&str> {
        let own = self.0.iter().filter(|(_, place)| place.accepts(ids));
        own.map(|(p, _)| p.name.trim()).collect()
    }

    /// For which segments a term is, where the names of platforms stand for all of their words.
    pub(super) fn place(&self, only_for: &str) -> Place {
        let items = only_for.split(',').map(|item| {
            let item = item.trim();
            self.named(item).map_or(item.to_owned(), Platform::rule)
        });
        let rule = items.collect::<Vec<_>>().join(", ");
        Place::of(&with_rule("", &rule)).unwrap_or_default()
    }

    /// The platforms that a term is for: its rule has the name, or one of the words.
    pub(super) fn of_term(&self, only_for: &str) -> Vec<&str> {
        let items: Vec<String> = only_for
            .split(',')
            .map(|i| i.trim().to_lowercase())
            .collect();
        let all = self.0.iter().map(|(p, _)| p);
        all.filter(|p| {
            let rule = p.rule().to_lowercase();
            let mut words = rule.split(',').map(str::trim);
            words.any(|w| !w.is_empty() && items.iter().any(|i| i == w))
        })
        .map(|p| p.name.trim())
        .collect()
    }

    fn named(&self, name: &str) -> Option<&Platform> {
        let name = name.to_lowercase();
        let mut all = self.0.iter().map(|(p, _)| p);
        all.find(|p| p.name.trim().to_lowercase() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_and_terms_have_their_platforms() {
        let all = Platforms::new(&Platform::usual());
        assert_eq!(all.of(&["ui.PS5.jump", ""]), ["PlayStation"]);
        assert_eq!(all.of(&["", "XboxSeries_jump"]), ["Xbox"]);
        assert_eq!(all.of(&["ui_ios_steam"]), ["PC", "Mobile"]);
        assert!(all.of(&["Steps", ""]).is_empty());
        let place = all.place("playstation, demo");
        assert!(place.accepts(&["a.PS4.b"]) && place.accepts(&["demo_1"]));
        assert!(!place.accepts(&["a.XB1.b"]));
        assert_eq!(all.of_term("demo, playstation"), ["PlayStation"]);
        assert_eq!(all.of_term("ps5"), ["PlayStation"]);
        // a word that is in many IDs is not the console
        assert!(all.of(&["Switch_Weapon"]).is_empty());
        // without a list, a name is a word like others
        assert!(
            Platforms::default()
                .place("PlayStation")
                .accepts(&["x_PlayStation"])
        );
    }
}
