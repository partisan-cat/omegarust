// SPDX-License-Identifier: GPL-3.0-or-later
//! Which segments of a document are shown, and in which order. The states and the orders are those of OmegaQ's Java
//! version (`SegmentFilter`, `SortOrder`).

use std::{
    cmp::{Ordering, Reverse},
    collections::{HashMap, HashSet},
};

use serde::{Deserialize, Serialize};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::{
    Result, Text,
    limits::{Measured, Measurer},
    project::{Segment, SegmentId},
    search::{Search, Wanted},
    text::{PLACE, Piece},
    workflow::Role,
};

macro_rules! named {
    ($(#[$doc:meta])* $type:ident { $($(#[$one:meta])* $name:ident = $key:literal,)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $type { $($(#[$one])* #[serde(rename = $key)] $name,)* }

        impl $type {
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            /// Its name among the texts.
            #[must_use]
            pub fn name(self) -> &'static str {
                match self { $(Self::$name => $key,)* }
            }
        }
    };
}

named! {
    /// Something that is so of a segment.
    State {
        #[default]
        Empty = "empty",
        Draft = "draft",
        NotConfirmed = "not_confirmed",
        /// The role that works has not confirmed it.
        ForMe = "for_me",
        Translator = "translator",
        Reviewer1 = "reviewer1",
        Reviewer2 = "reviewer2",
        Locked = "locked",
        Found = "found",
        Commented = "commented",
        /// Somebody asked about it in the query sheet.
        Query = "query",
        /// And nobody has answered yet.
        OpenQuery = "open_query",
        /// There is an answer or a query that the person has not seen.
        QueryNews = "query_news",
        Pictured = "pictured",
        NotPictured = "not_pictured",
        /// With tracked changes.
        Tracked = "tracked",
        Highlighted = "highlighted",
        Lqa = "lqa",
        /// With an LQA error that nobody has answered.
        LqaOpen = "lqa_open",
        Repeated = "repeated",
        NotRepeated = "not_repeated",
        /// A new version of the document changed it, and nobody has confirmed it since.
        SourceChanged = "source_changed",
        /// Work came back for it when it was another one already.
        TwoVersions = "two_versions",
        Tags = "tags",
        TooLong = "too_long",
        Limited = "limited",
    }
}

named! {
    /// Where the words of the filter are looked for.
    Scope {
        #[default]
        Text = "text",
        Tags = "tags",
        Notes = "notes",
        Context = "context",
    }
}

named! {
    Order {
        #[default]
        Document = "document",
        SourceAz = "source_az",
        SourceZa = "source_za",
        TargetAz = "target_az",
        TargetZa = "target_za",
        ContextAz = "context_az",
        ContextZa = "context_za",
        LowestMatch = "lowest_match",
        HighestMatch = "highest_match",
        ShortSource = "short_source",
        LongSource = "long_source",
        ShortTarget = "short_target",
        LongTarget = "long_target",
        MostRepeated = "most_repeated",
        Newest = "newest",
        Oldest = "oldest",
    }
}

/// What a filter lets through.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub source: String,
    pub target: String,
    pub match_case: bool,
    pub regex: bool,
    pub scope: Scope,
    /// One of them is enough; none: all segments.
    pub states: Vec<State>,
    pub order: Order,
}

/// What is not in the segments themselves.
#[derive(Clone, Copy, Debug)]
pub struct Known<'a> {
    pub role: Role,
    pub rates: &'a HashMap<SegmentId, u8>,
    pub commented: &'a HashSet<SegmentId>,
    pub lqa: &'a HashSet<SegmentId>,
    pub lqa_open: &'a HashMap<SegmentId, usize>,
    pub highlighted: &'a HashSet<SegmentId>,
    /// Those with a query, whether one is open, and whether there is news.
    pub queries: &'a HashMap<SegmentId, (bool, bool)>,
    /// Those with a screenshot.
    pub pictured: &'a HashSet<SegmentId>,
    /// Those with two versions.
    pub two: &'a HashSet<SegmentId>,
    /// Those in which QA found something that nobody ignored.
    pub found: &'a HashSet<SegmentId>,
    /// For what may only be so wide.
    pub measurer: Option<&'a Measurer>,
}

fn plain(text: Option<&Text>) -> String {
    text.map(|t| t.chars().replace(PLACE, ""))
        .unwrap_or_default()
}

/// The text with the tags that are read as text, `%s` and `{name}`, as they are written.
fn written(text: Option<&Text>) -> String {
    let mut out = String::new();
    for piece in text.into_iter().flat_map(Text::pieces) {
        match piece {
            Piece::Chars(s) => out.push_str(s),
            Piece::Tag(t) if t.kind.is_text() => out.push_str(&t.code),
            Piece::Tag(_) => {}
        }
    }
    out
}

/// Letters as a dictionary puts them: "Árbol" between "arado" and "arco".
fn alphabetical(s: &str) -> (String, String) {
    let bare = s.trim().nfd().filter(|c| !is_combining_mark(*c));
    (bare.collect::<String>().to_lowercase(), s.trim().to_owned())
}

/// "msg.9" before "msg.10".
fn natural(a: &str, b: &str) -> Ordering {
    let parts = |s: &str| -> Vec<(String, u64)> {
        let mut out: Vec<(String, u64)> = Vec::new();
        let mut digits = false;
        for c in s.to_lowercase().chars() {
            match (c.to_digit(10), out.last_mut()) {
                (Some(d), Some((_, n))) if digits => {
                    *n = n.saturating_mul(10).saturating_add(u64::from(d));
                }
                (Some(d), Some((_, n))) => *n = u64::from(d),
                (Some(d), None) => out.push((String::new(), u64::from(d))),
                (None, Some((s, _))) if !digits => s.push(c),
                (None, _) => out.push((c.to_string(), 0)),
            }
            digits = c.is_ascii_digit();
        }
        out
    };
    parts(a).cmp(&parts(b)).then_with(|| a.cmp(b))
}

impl Filter {
    /// Whether it lets everything through, in the document's order.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.source.is_empty()
            && self.target.is_empty()
            && self.states.is_empty()
            && self.order == Order::Document
    }

    /// Whether the rates of all segments must be known for it.
    #[must_use]
    pub fn needs_rates(&self) -> bool {
        matches!(self.order, Order::LowestMatch | Order::HighestMatch)
    }

    fn search(&self, find: &str) -> Result<Option<Search>> {
        if find.is_empty() {
            return Ok(None);
        }
        let wanted = Wanted {
            find: find.to_owned(),
            match_case: self.match_case,
            regex: self.regex,
            ..Wanted::default()
        };
        Search::new(&wanted).map(Some)
    }

    /// The places of the segments that are shown, in their order. With `among`, only those places are looked at, and
    /// theirs is the order when no other is asked for.
    ///
    /// # Errors
    /// When one of the regular expressions is not valid.
    pub fn apply(
        &self,
        segments: &[Segment],
        among: Option<&[usize]>,
        known: &Known<'_>,
    ) -> Result<Vec<usize>> {
        let (source, target) = (self.search(&self.source)?, self.search(&self.target)?);
        let mut times: HashMap<&Text, usize> = HashMap::new();
        let all: Vec<usize> = match among {
            Some(places) => places.to_vec(),
            None => (0..segments.len()).collect(),
        };
        let looked_at = all.iter().filter_map(|&i| segments.get(i));
        for s in looked_at.filter(|s| !s.header) {
            *times.entry(&s.source).or_default() += 1;
        }
        let repeated = |s: &Segment| times.get(&s.source).copied().unwrap_or(1);
        let measured = |s: &Segment, t: &Text| known.measurer?.measure(t, &s.room);
        let is = |s: &Segment, state: State| {
            let done = |step: usize| s.confirmed[step].is_some();
            match state {
                State::Empty => s.target().is_none_or(Text::is_blank),
                State::Draft => s.draft.is_some(),
                State::NotConfirmed => s.confirmed.iter().all(Option::is_none),
                State::ForMe => match known.role {
                    Role::Works(step) => !s.locked && !done(step as usize),
                    Role::Lqa => false,
                },
                State::Translator => done(0),
                State::Reviewer1 => done(1),
                State::Reviewer2 => done(2),
                State::Locked => s.locked,
                State::Found => known.found.contains(&s.id),
                State::Commented => known.commented.contains(&s.id),
                State::Query => known.queries.contains_key(&s.id),
                State::OpenQuery => known.queries.get(&s.id).is_some_and(|q| q.0),
                State::QueryNews => known.queries.get(&s.id).is_some_and(|q| q.1),
                State::Pictured => known.pictured.contains(&s.id),
                State::NotPictured => !known.pictured.contains(&s.id),
                State::Tracked => s.tracked.is_some(),
                State::Highlighted => known.highlighted.contains(&s.id),
                State::Lqa => known.lqa.contains(&s.id),
                State::LqaOpen => known.lqa_open.contains_key(&s.id),
                State::Repeated => repeated(s) > 1,
                State::NotRepeated => repeated(s) < 2,
                State::SourceChanged => s.source_changed(),
                State::TwoVersions => known.two.contains(&s.id),
                State::Tags => !s.source.tags().is_empty(),
                State::TooLong => {
                    let limit = s.max_length.map(|n| n as usize);
                    s.target().is_some_and(|t| {
                        let wide =
                            || matches!(measured(s, t), Some(Measured::Known(m)) if m.is_over());
                        limit.is_some_and(|n| t.length() > n) || wide()
                    })
                }
                State::Limited => s.max_length.is_some() || measured(s, &Text::default()).is_some(),
            }
        };
        let tags = |t: Option<&Text>| {
            let all = t.map(|t| t.tags().iter().map(|t| t.code.as_str()).collect::<Vec<_>>());
            all.unwrap_or_default().join("\n")
        };
        let has = |search: Option<&Search>, s: &Segment, text: Option<&Text>| {
            search.is_none_or(|search| match self.scope {
                Scope::Text => search.is_in(&written(text)),
                Scope::Tags => search.is_in(&tags(text)),
                Scope::Notes => s.notes.iter().any(|n| search.is_in(&n.text)),
                Scope::Context => search.is_in(&s.name) || search.is_in(&s.context),
            })
        };
        let mut rows: Vec<usize> = (all.into_iter())
            .filter(|&i| {
                let Some(s) = segments.get(i) else {
                    return false;
                };
                (self.states.is_empty() || self.states.iter().any(|&state| is(s, state)))
                    && has(source.as_ref(), s, Some(&s.source))
                    && has(target.as_ref(), s, s.target())
            })
            .collect();
        let of = |i: usize| &segments[i];
        let source = |i: usize| plain(Some(&of(i).source));
        let target = |i: usize| plain(of(i).target());
        let context = |i: usize| {
            let s = of(i);
            if s.header {
                ""
            } else if s.name.is_empty() {
                s.context.trim()
            } else {
                s.name.trim()
            }
        };
        let long = |s: String| s.trim().chars().count();
        let rate = |i: usize| known.rates.get(&of(i).id).copied().unwrap_or(0);
        // what has nothing to be put in order by comes last, both ways
        match self.order {
            Order::Document => {}
            Order::SourceAz => rows.sort_by_cached_key(|&i| alphabetical(&source(i))),
            Order::SourceZa => rows.sort_by_cached_key(|&i| Reverse(alphabetical(&source(i)))),
            Order::TargetAz => rows.sort_by_cached_key(|&i| {
                let t = target(i);
                (t.trim().is_empty(), alphabetical(&t))
            }),
            Order::TargetZa => rows.sort_by_cached_key(|&i| {
                let t = target(i);
                (t.trim().is_empty(), Reverse(alphabetical(&t)))
            }),
            Order::ContextAz | Order::ContextZa => rows.sort_by(|&a, &b| {
                let (a, b) = (context(a), context(b));
                a.is_empty().cmp(&b.is_empty()).then_with(|| {
                    let order = natural(a, b);
                    if self.order == Order::ContextZa {
                        order.reverse()
                    } else {
                        order
                    }
                })
            }),
            Order::LowestMatch => rows.sort_by_key(|&i| rate(i)),
            Order::HighestMatch => rows.sort_by_key(|&i| Reverse(rate(i))),
            Order::ShortSource => rows.sort_by_cached_key(|&i| long(source(i))),
            Order::LongSource => rows.sort_by_cached_key(|&i| Reverse(long(source(i)))),
            Order::ShortTarget => rows.sort_by_cached_key(|&i| long(target(i))),
            Order::LongTarget => rows.sort_by_cached_key(|&i| Reverse(long(target(i)))),
            // the same texts together, the ones that come most often first
            Order::MostRepeated => rows.sort_by_cached_key(|&i| {
                let s = of(i);
                (Reverse(repeated(s)), s.source.spelled())
            }),
            Order::Newest => rows.sort_by_key(|&i| Reverse(of(i).changed_at)),
            Order::Oldest => rows.sort_by_key(|&i| {
                let at = of(i).changed_at;
                (at == 0, at)
            }),
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        formats::Options,
        project::{Cutting, Project},
        workflow::Step,
    };

    #[test]
    fn numbers_in_their_order() {
        let mut all = ["msg.10", "msg.9", "Msg.9b", "10", "9", "a"];
        all.sort_by(|a, b| natural(a, b));
        assert_eq!(all, ["9", "10", "a", "msg.9", "Msg.9b", "msg.10"]);
    }

    #[test]
    fn some_segments_in_some_order() {
        let folder = std::env::temp_dir().join(format!("omegaq-filter-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (en, es) = ("en".parse().unwrap(), "es".parse().unwrap());
        let path = folder.join("p.omegaq");
        let mut p = Project::create(&path, "p", &en, std::slice::from_ref(&es), "Ana").unwrap();
        let po = "msgid \"\"\nmsgstr \"Language: es\\n\"\n\nmsgctxt \"m.10\"\nmsgid \"Tree %s\"\nmsgstr \"Árbol\"\n\n\
            msgctxt \"m.9\"\nmsgid \"Bow\"\nmsgstr \"arco\"\n\nmsgctxt \"m.1\"\nmsgid \"Bow\"\nmsgstr \"\"\n\n\
            #. A note\nmsgctxt \"m.2\"\nmsgid \"Plough\"\nmsgstr \"Arado\"\n";
        p.add_document(
            "a.po",
            po.as_bytes(),
            &Options::default(),
            &Cutting::Sentences,
        )
        .unwrap();
        let id = p.segments(1, &es).unwrap()[4].id;
        p.comment(id, &es, "hm").unwrap();
        let segments = p.segments(1, &es).unwrap();
        let [commented, lqa] = p.remarked(&es).unwrap();
        let rates = HashMap::from([(segments[2].id, 80), (segments[3].id, 101)]);
        let found = HashSet::from([segments[1].id]);
        let known = Known {
            role: Role::Works(Step::Translator),
            rates: &rates,
            commented: &commented,
            lqa: &lqa,
            lqa_open: &HashMap::new(),
            highlighted: &HashSet::new(),
            found: &found,
            queries: &HashMap::new(),
            pictured: &HashSet::new(),
            two: &HashSet::new(),
            measurer: None,
        };
        let rows = |f: Filter| f.apply(&segments, None, &known).unwrap();
        let states = |s: &[State]| {
            rows(Filter {
                states: s.to_vec(),
                ..Filter::default()
            })
        };
        assert_eq!(rows(Filter::default()), [0, 1, 2, 3, 4]);
        assert_eq!(states(&[State::Empty]), [0, 3]);
        assert_eq!(states(&[State::Commented, State::Found]), [1, 4]);
        assert_eq!(states(&[State::Repeated]), [2, 3]);
        assert_eq!(states(&[State::Tags]), [1]);
        assert_eq!(states(&[State::Translator]), [0; 0]);
        let text = |source: &str, target: &str, scope, regex| {
            let filter = Filter {
                source: source.into(),
                target: target.into(),
                scope,
                regex,
                ..Filter::default()
            };
            filter.apply(&segments, None, &known)
        };
        assert_eq!(text("bow", "", Scope::Text, false).unwrap(), [2, 3]);
        assert_eq!(text("bow", "^a", Scope::Text, true).unwrap(), [2]);
        assert_eq!(text("%s", "", Scope::Tags, false).unwrap(), [1]);
        assert_eq!(text("tree %s", "", Scope::Text, false).unwrap(), [1]);
        assert_eq!(text("note", "", Scope::Notes, false).unwrap(), [4]);
        assert_eq!(text("m.1", "", Scope::Context, false).unwrap(), [1, 3]);
        assert!(text("(", "", Scope::Text, true).is_err());
        let order = |order| {
            rows(Filter {
                order,
                source: "o|e".into(),
                regex: true,
                scope: Scope::Text,
                ..Filter::default()
            })
        };
        assert_eq!(order(Order::TargetAz)[..3], [4, 1, 2]);
        assert_eq!(order(Order::ContextAz)[..4], [3, 4, 2, 1]);
        assert_eq!(order(Order::HighestMatch)[..2], [3, 2]);
        drop(p);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
