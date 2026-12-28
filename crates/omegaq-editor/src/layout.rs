// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the panes about the open segment are. No windows here, so that it can be tested.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pane {
    Changes,
    Matches,
    Terms,
    Quality,
    Segment,
    Comments,
    History,
    /// The segment in the other languages. It is there only for whoever turns it on.
    Languages,
    /// The queries of the project's query sheet about it.
    Queries,
    Screenshots,
    /// The LQA errors about it.
    Lqa,
    /// One that a newer version has.
    #[serde(other)]
    Unknown,
}

impl Pane {
    pub const ALL: [Self; 11] = [
        Self::Changes,
        Self::Matches,
        Self::Terms,
        Self::Quality,
        // where the errors are, and where there is room for its form
        Self::Lqa,
        Self::Segment,
        Self::Comments,
        Self::History,
        Self::Languages,
        Self::Queries,
        Self::Screenshots,
    ];
    /// Those that are there at first.
    const USUAL: [Self; 7] = [
        Self::Changes,
        Self::Matches,
        Self::Terms,
        Self::Quality,
        Self::Segment,
        Self::Comments,
        Self::History,
    ];

    /// Its title among the texts.
    pub fn title(self) -> &'static str {
        match self {
            Self::Changes => "side.changes",
            Self::Matches => "side.matches",
            Self::Terms => "side.terms",
            Self::Quality => "qa.title",
            Self::Segment | Self::Unknown => "side.segment",
            Self::Comments => "side.comments",
            Self::History => "side.history",
            Self::Languages => "side.languages",
            Self::Queries => "side.queries",
            Self::Screenshots => "side.screenshots",
            Self::Lqa => "side.lqa",
        }
    }
}

/// Beside the segments, or under them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dock {
    Side,
    Bottom,
}

/// Panes that share a place: one under the other, or as tabs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub panes: Vec<Pane>,
    pub tabs: bool,
    /// The tab in front.
    pub at: usize,
    /// How much of the dock it has, beside the others.
    pub share: f32,
}

impl Default for Group {
    fn default() -> Self {
        Self {
            panes: Vec::new(),
            tabs: false,
            at: 0,
            share: 1.,
        }
    }
}

impl Group {
    fn of(panes: &[Pane]) -> Self {
        Self {
            panes: panes.to_vec(),
            ..Self::default()
        }
    }

    /// The panes that are to be seen.
    pub fn seen(&self) -> &[Pane] {
        if self.tabs {
            self.panes.get(self.at..=self.at).unwrap_or_default()
        } else {
            &self.panes
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    /// From top to bottom.
    pub side: Vec<Group>,
    /// From left to right.
    pub bottom: Vec<Group>,
    pub width: f32,
    pub height: f32,
}

/// The least and the most of a dock's width or height.
pub const SIZES: std::ops::RangeInclusive<f32> = 120.0..=1600.0;
/// No group is smaller than this part of an even share.
const LEAST: f32 = 0.15;

impl Default for Layout {
    fn default() -> Self {
        Self {
            side: vec![Group::of(&Pane::USUAL)],
            bottom: Vec::new(),
            width: 330.,
            height: 200.,
        }
    }
}

impl Layout {
    /// The ready-made ones: their name among the texts.
    pub fn ready() -> [(&'static str, Self); 3] {
        use Pane::{Changes, Comments, History, Matches, Quality, Segment, Terms};
        let tabs = |panes: &[Pane]| Group {
            tabs: true,
            ..Group::of(panes)
        };
        [
            ("layout.standard", Self::default()),
            (
                "layout.wide",
                Self {
                    side: Vec::new(),
                    bottom: vec![
                        Group {
                            share: 2.,
                            ..Group::of(&[Changes, Matches])
                        },
                        Group::of(&[Terms, Quality]),
                        tabs(&[Segment, Comments, History]),
                    ],
                    height: 220.,
                    ..Self::default()
                },
            ),
            (
                "layout.parts",
                Self {
                    side: vec![
                        Group {
                            share: 1.5,
                            ..Group::of(&[Changes, Matches])
                        },
                        Group::of(&[Terms, Quality]),
                        tabs(&[Segment, Comments, History]),
                    ],
                    ..Self::default()
                },
            ),
        ]
    }

    /// Whatever a file says, every pane is there once at most, and nothing has an impossible size.
    pub fn checked(mut self) -> Self {
        let mut seen = vec![Pane::Unknown];
        for g in self.side.iter_mut().chain(&mut self.bottom) {
            g.panes.retain(|p| {
                let new = !seen.contains(p);
                seen.push(*p);
                new
            });
            if !(0.05..=20.).contains(&g.share) {
                g.share = 1.;
            }
        }
        self.tidy();
        let usual = Self::default();
        if !SIZES.contains(&self.width) {
            self.width = usual.width;
        }
        if !SIZES.contains(&self.height) {
            self.height = usual.height;
        }
        self
    }

    fn tidy(&mut self) {
        for groups in [&mut self.side, &mut self.bottom] {
            groups.retain(|g| !g.panes.is_empty());
            for g in groups {
                g.at = g.at.min(g.panes.len() - 1);
            }
        }
    }

    pub fn groups(&self, dock: Dock) -> &[Group] {
        match dock {
            Dock::Side => &self.side,
            Dock::Bottom => &self.bottom,
        }
    }

    pub fn groups_mut(&mut self, dock: Dock) -> &mut Vec<Group> {
        match dock {
            Dock::Side => &mut self.side,
            Dock::Bottom => &mut self.bottom,
        }
    }

    /// Where a pane is: its dock, its group and its place there.
    pub fn place(&self, pane: Pane) -> Option<(Dock, usize, usize)> {
        [Dock::Side, Dock::Bottom].into_iter().find_map(|dock| {
            let groups = self.groups(dock).iter().enumerate();
            let mut at = groups.filter_map(|(g, group)| {
                let i = group.panes.iter().position(|p| *p == pane)?;
                Some((dock, g, i))
            });
            at.next()
        })
    }

    pub fn close(&mut self, pane: Pane) {
        if let Some((dock, g, i)) = self.place(pane) {
            let group = &mut self.groups_mut(dock)[g];
            group.panes.remove(i);
            if group.at > i {
                group.at -= 1;
            }
        }
        self.tidy();
    }

    /// Opens a pane where it usually is: after the ones that come before it.
    pub fn open(&mut self, pane: Pane) {
        if self.place(pane).is_some() {
            return;
        }
        let order = |p: &Pane| Pane::ALL.iter().position(|q| q == p);
        let dock = if self.side.is_empty() && !self.bottom.is_empty() {
            Dock::Bottom
        } else {
            Dock::Side
        };
        let groups = self.groups_mut(dock);
        // pictures need room of their own
        if pane == Pane::Screenshots && !groups.is_empty() {
            let all: f32 = groups.iter().map(|g| g.share).sum();
            groups.push(Group {
                share: all * 0.6,
                ..Group::of(&[pane])
            });
            return;
        }
        // the last group that has one that comes before it, or else the first
        let before = |g: &Group| g.panes.iter().any(|p| order(p) < order(&pane));
        let g = groups.iter().rposition(before).unwrap_or(0);
        match groups.get_mut(g) {
            Some(group) => {
                let at = group.panes.iter().rposition(|p| order(p) < order(&pane));
                let at = at.map_or(0, |i| i + 1);
                group.panes.insert(at, pane);
                group.at = at;
            }
            None => groups.push(Group::of(&[pane])),
        }
    }

    /// Moves a pane to the other dock, or opens it there.
    pub fn send(&mut self, pane: Pane, dock: Dock) {
        if self.place(pane).is_some_and(|(d, ..)| d == dock) {
            return;
        }
        self.close(pane);
        self.groups_mut(dock).push(Group::of(&[pane]));
    }

    /// One place up (or left), or down; from the end of a group into the next one.
    pub fn shift(&mut self, pane: Pane, down: bool) {
        let Some((dock, g, i)) = self.place(pane) else {
            return;
        };
        let groups = self.groups_mut(dock);
        let n = groups[g].panes.len();
        let to = if down { i + 1 } else { i.wrapping_sub(1) };
        if to < n {
            groups[g].panes.swap(i, to);
            if groups[g].at == i {
                groups[g].at = to;
            }
            return;
        }
        let other = if down { g + 1 } else { g.wrapping_sub(1) };
        if other < groups.len() {
            groups[g].panes.remove(i);
            let at = if down { 0 } else { groups[other].panes.len() };
            groups[other].panes.insert(at, pane);
            groups[other].at = at;
            self.tidy();
        }
    }

    /// Whether [`Self::shift`] would do something.
    pub fn can_shift(&self, pane: Pane, down: bool) -> bool {
        self.place(pane).is_some_and(|(dock, g, i)| {
            let groups = self.groups(dock);
            if down {
                i + 1 < groups[g].panes.len() || g + 1 < groups.len()
            } else {
                i > 0 || g > 0
            }
        })
    }

    /// A pane that shares its place gets one of its own, after it; one that is alone goes to the one before.
    pub fn part(&mut self, pane: Pane) {
        let Some((dock, g, i)) = self.place(pane) else {
            return;
        };
        let groups = self.groups_mut(dock);
        if groups[g].panes.len() > 1 {
            groups[g].panes.remove(i);
            groups[g].at = groups[g].at.min(groups[g].panes.len() - 1);
            // the first of a group stays before the others
            let at = if i == 0 { g } else { g + 1 };
            groups.insert(at, Group::of(&[pane]));
        } else if groups.len() > 1 {
            let to = if g == 0 { 1 } else { g - 1 };
            let at = if g == 0 { 0 } else { groups[to].panes.len() };
            groups[to].panes.insert(at, pane);
            groups[to].at = at;
            groups.remove(g);
        }
    }

    /// Moves the line between a group and the next one by a part of the dock's length.
    pub fn divide(&mut self, dock: Dock, group: usize, by: f32) {
        let groups = self.groups_mut(dock);
        let all: f32 = groups.iter().map(|g| g.share).sum();
        #[allow(clippy::cast_precision_loss)]
        let least = LEAST * all / groups.len().max(1) as f32;
        let [Some(a), Some(b)] =
            [groups.get(group), groups.get(group + 1)].map(|g| g.map(|g| g.share))
        else {
            return;
        };
        let by = (by * all).clamp((least - a).min(0.), (b - least).max(0.));
        groups[group].share = a + by;
        groups[group + 1].share = b - by;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Pane::{Changes, Comments, History, Languages, Matches, Quality, Segment, Terms},
        *,
    };

    fn panes(l: &Layout, dock: Dock) -> Vec<Vec<Pane>> {
        l.groups(dock).iter().map(|g| g.panes.clone()).collect()
    }

    #[test]
    fn panes_are_moved_closed_and_opened() {
        let mut l = Layout::default();
        l.close(Terms);
        l.close(Terms);
        assert!(l.place(Terms).is_none());
        l.open(Terms);
        assert_eq!(l, {
            let mut same = Layout::default();
            same.side[0].at = 2;
            same
        });
        l.send(Matches, Dock::Bottom);
        l.send(Terms, Dock::Bottom);
        assert_eq!(panes(&l, Dock::Bottom), [[Matches], [Terms]]);
        assert_eq!(
            panes(&l, Dock::Side),
            [[Changes, Quality, Segment, Comments, History]]
        );
        // alone, it goes to the ones before; and out again
        l.part(Terms);
        assert_eq!(panes(&l, Dock::Bottom), [[Matches, Terms]]);
        l.part(Terms);
        l.part(Segment);
        assert_eq!(
            panes(&l, Dock::Side),
            [vec![Changes, Quality, Comments, History], vec![Segment]]
        );
        l.shift(Segment, false);
        assert_eq!(
            panes(&l, Dock::Side),
            [[Changes, Quality, Comments, History, Segment]]
        );
        l.shift(Segment, false);
        assert!(!l.can_shift(Changes, false) && l.can_shift(Changes, true));
        assert_eq!(l.side[0].panes[3..], [Segment, History]);
        for pane in Pane::ALL {
            l.close(pane);
        }
        assert!(l.side.is_empty() && l.bottom.is_empty());
        l.open(History);
        l.open(Changes);
        assert_eq!(panes(&l, Dock::Side), [[Changes, History]]);
    }

    #[test]
    fn a_line_between_two_groups() {
        let mut l = Layout::ready()[2].1.clone();
        let all = |l: &Layout| l.side.iter().map(|g| g.share).sum::<f32>();
        let before = all(&l);
        l.divide(Dock::Side, 0, 0.1);
        assert!(l.side[0].share > 1.8 && l.side[1].share < 0.7);
        l.divide(Dock::Side, 0, 5.);
        assert!(l.side[1].share > 0.1);
        l.divide(Dock::Side, 2, 0.1);
        assert!((all(&l) - before).abs() < 0.001);
    }

    #[test]
    fn a_spoiled_file_does_no_harm() {
        let text = r#"{"side":[{"panes":["matches","matches","preview"],"at":7,"share":0}, {"panes":[]}],
                       "bottom":[{"panes":["matches","terms"],"tabs":true}],"width":9999999}"#;
        let l = serde_json::from_str::<Layout>(text).unwrap().checked();
        assert_eq!(panes(&l, Dock::Side), [[Matches]]);
        assert_eq!(l.bottom[0].seen(), [Terms]);
        assert_eq!(
            (l.side[0].at, l.side[0].share as i32, l.width as i32),
            (0, 1, 330)
        );
        for (_, l) in Layout::ready() {
            assert_eq!(l.clone().checked(), l);
            assert!(Pane::USUAL.iter().all(|p| l.place(*p).is_some()));
            assert!(l.place(Languages).is_none());
        }
    }

    #[test]
    fn screenshots_have_a_place_of_their_own() {
        let mut l = Layout::default();
        l.open(Pane::Screenshots);
        assert_eq!(l.place(Pane::Screenshots), Some((Dock::Side, 1, 0)));
        assert!((l.side[1].share - 0.6).abs() < 1e-6);
        // a pane that comes before it does not go into its place
        l.open(Pane::Queries);
        assert_eq!(l.place(Pane::Queries).map(|(_, g, _)| g), Some(0));
    }
}
