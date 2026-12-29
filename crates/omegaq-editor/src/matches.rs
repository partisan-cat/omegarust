// SPDX-License-Identifier: GPL-3.0-or-later
//! Matches in the editor: looked for beside the window's own work, so that typing never waits for a TM.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use gpui_kit::{component::tooltip::Tooltip, prelude::FluentBuilder as _, *};
use omegaq_core::{
    Error, Face, TagKind, Text, Turn,
    project::SegmentId,
    terms::Swapped,
    text::Piece,
    tm::{
        From as Origin, Offer, Shelf, Wanted,
        delta::{Part, difference},
        words::similarity,
    },
};

use crate::{
    away::together,
    editor::{Editor, Page},
    faces::{self, Show},
    look::Look,
    side::time,
    tags,
    texts::{t, tw},
    work::Changes,
};

/// Matches under this rate are not shown, as in the Java version.
const LOWEST: u8 = 60;
/// As many as have a key.
const MOST: usize = 9;
/// So many rows get their rate at a time; in between, the open segment can have its matches.
const ROWS: usize = 25;

pub type Shared = Arc<Mutex<Shelf>>;

pub fn lock(shelf: &Shared) -> MutexGuard<'_, Shelf> {
    shelf.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Says "stop" to the work in the background when it goes.
#[derive(Debug, Default)]
pub struct Stop(pub Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// What is known about matches for the open project, in the language in sight.
#[derive(Debug, Default)]
pub struct Matches {
    /// `None` while the TMs are being opened.
    pub shelf: Option<Shared>,
    /// Which opening it is: an older one that ends later is not wanted any more.
    number: u64,
    /// For the open segment, the best first: these and the server's.
    pub offers: Vec<Offer>,
    /// Those from here.
    own: Vec<Offer>,
    /// The translations of those that got known terms, by their place in `offers`.
    swapped: Vec<Option<Swapped>>,
    /// Which segment they are for.
    offers_for: Option<SegmentId>,
    /// The best rate of each segment; 0: no match.
    pub rates: HashMap<SegmentId, u8>,
    /// The segments for which the server was asked too, if the project is one of a server.
    asked: HashSet<SegmentId>,
    /// The words of the rows that have a rate.
    words: HashMap<SegmentId, Vec<u32>>,
    /// Up to this row all have their rate.
    rated: usize,
    rating: bool,
    shown_at: Option<Instant>,
    stop: Stop,
}

impl Matches {
    /// Whether all is known that goes into the rate of a segment.
    pub fn is_rated(&self, id: SegmentId, there: bool) -> bool {
        self.rates.contains_key(&id) && (!there || self.asked.contains(&id))
    }

    /// Another document is in sight.
    pub fn other_rows(&mut self) {
        self.rated = 0;
        self.offers.clear();
        self.own.clear();
        self.swapped.clear();
    }
}

/// Tells the shelf what changed.
pub fn apply(shelf: &mut Shelf, changes: Option<Changes>) -> Result<(), Error> {
    if let Some(c) = changes {
        shelf.changed(&c.whole, c.segments)?;
        shelf.confirmed(&c.confirmed)?;
    }
    Ok(())
}

impl Editor {
    /// Opens the language's TMs and takes in the project's own work, in the background.
    pub fn load_matches(&mut self, cx: &mut Context<Self>) {
        // whatever asks for other matches has other segments
        self.connect_queries(cx);
        self.connect_screenshots(cx);
        let Some(o) = &mut self.open else {
            return;
        };
        let number = o.matches.number + 1;
        o.matches = Matches {
            number,
            ..Matches::default()
        };
        let (from, to) = (o.work.source_language().clone(), o.work.language().clone());
        let own = o.work.own_work();
        let files = o.work.memory_files();
        let (Some(own), Some(files)) = (self.tell(own, cx), self.tell(files, cx)) else {
            return;
        };
        let opened = cx
            .background_executor()
            .spawn(async move { Shelf::open(&from, &to, &files, own) });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            this.update(cx, |this, cx| {
                let current = |this: &Self| {
                    let o = this.open.as_ref();
                    o.is_some_and(|o| o.matches.number == number)
                };
                if !current(this) {
                    return;
                }
                let Some((shelf, errors)) = this.tell(opened, cx) else {
                    return;
                };
                if let Some(o) = &mut this.open {
                    o.matches.shelf = Some(Arc::new(Mutex::new(shelf)));
                }
                // a TM that is not there any more: the others are used
                if let Some(e) = errors.first() {
                    this.say_bad(e.to_string(), cx);
                }
                this.look_up(cx);
                this.rate_rows(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Lets go of the TMs of the open project, so that their files can be moved. [`Self::load_matches`] opens them again.
    pub fn free_matches(&mut self, cx: &mut Context<Self>) {
        self.finish_matches(cx);
        if let Some(o) = &mut self.open {
            // the work in the background stops, and what it finds is not wanted any more
            o.matches = Matches {
                number: o.matches.number + 1,
                ..Matches::default()
            };
        }
    }

    /// Finds the matches of the open segment. What changed since the last time goes to the shelf first.
    pub fn look_up(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(shelf) = o.matches.shelf.clone() else {
            return;
        };
        let changes = o.work.take_changes();
        let wanted = o.work.wanted(o.active);
        let id = wanted.as_ref().map(|w| w.segment);
        if o.matches.offers_for != id {
            o.matches.offers.clear();
        }
        self.ask_offers(cx);
        self.forget_rates(changes.as_ref());
        let rows_wait = changes.is_some();
        let number = self.open.as_ref().map_or(0, |o| o.matches.number);
        let found = cx.background_executor().spawn(async move {
            let mut shelf = lock(&shelf);
            apply(&mut shelf, changes)?;
            match &wanted {
                Some(w) => shelf.find(w, LOWEST, MOST),
                None => Ok(Vec::new()),
            }
        });
        cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                let there = this.open.as_ref().is_some_and(|o| {
                    let open = o.work.wanted(o.active).map(|w| w.segment);
                    o.matches.number == number && open == id
                });
                let Some(offers) = this.tell(found, cx).filter(|_| there) else {
                    return;
                };
                if let Some(o) = &mut this.open {
                    o.matches.own = offers;
                    o.matches.offers_for = id;
                }
                this.show_offers(cx);
                if rows_wait {
                    this.rate_rows(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The matches from here with those that the server gave.
    pub fn show_offers(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let Some(s) = o.work.get(o.active) else {
            return;
        };
        if o.matches.offers_for != Some(s.id) {
            return;
        }
        let there = self.offers_there(s.id);
        let offers = if there.is_empty() {
            o.matches.own.clone()
        } else {
            let mut all = together(&o.matches.own, there, &s.source, MOST);
            all.retain(|o| o.found.rate >= LOWEST);
            all
        };
        if let Some(o) = &mut self.open {
            o.matches.offers = offers;
        }
        self.swap_terms();
        cx.notify();
    }

    /// Puts the terms of the open segment into the translations of its matches that are not quite the same.
    pub fn swap_terms(&mut self) {
        let Some(o) = &mut self.open else {
            return;
        };
        o.matches.swapped.clear();
        let (Some(glossary), Some(s)) = (&o.terms.glossary, o.work.get(o.active)) else {
            return;
        };
        if !self.settings.terms_in_matches || o.matches.offers_for != Some(s.id) {
            return;
        }
        let ids = [s.name.as_str(), &s.context];
        let offers = o.matches.offers.iter().map(|offer| {
            let matched = &offer.found.entry.source;
            (offer.found.rate < 100)
                .then(|| glossary.swapped(&s.source, matched, &offer.fitted(&s.source), &ids))
                .flatten()
        });
        o.matches.swapped = offers.collect();
    }

    /// The rates that a change can have touched: those of the rows with a source like it.
    fn forget_rates(&mut self, changes: Option<&Changes>) {
        let (Some(o), Some(c)) = (&mut self.open, changes) else {
            return;
        };
        if !c.whole.is_empty() {
            o.matches.rates.clear();
            o.matches.asked.clear();
            o.matches.rated = 0;
            return;
        }
        let known = &o.matches.words;
        let changed: Vec<&Vec<u32>> = c
            .segments
            .iter()
            .filter_map(|(id, _)| known.get(id))
            .collect();
        let mut near = Vec::new();
        for (row, s) in o.work.rows().enumerate() {
            let itself = c.segments.iter().any(|(id, _)| *id == s.id);
            let words = known.get(&s.id);
            // 50% is the least that is shown
            if itself || words.is_some_and(|w| changed.iter().any(|c| like(c, w))) {
                near.push((row, s.id));
            }
        }
        for (row, id) in near {
            o.matches.rates.remove(&id);
            o.matches.asked.remove(&id);
            o.matches.rated = o.matches.rated.min(row);
        }
    }

    /// Somebody has gone to other rows, for which the server was not asked yet.
    pub fn rate_in_sight(&mut self, cx: &mut Context<Self>) {
        if !self.is_connected() || self.page != Page::Grid {
            return;
        }
        let Some(o) = &self.open else {
            return;
        };
        let top = o.list.logical_scroll_top().item_ix;
        let sight = top..o.work.len().min(top + 40);
        let mut rows = sight.filter_map(|r| o.work.get(r));
        if !o.matches.rating && rows.any(|s| !s.header && !o.matches.is_rated(s.id, true)) {
            self.rate_rows(cx);
        }
    }

    /// Works out the best rate of every row that has none yet, some at a time.
    pub fn rate_rows(&mut self, cx: &mut Context<Self>) {
        let show = self.settings.match_column;
        let there = self.is_connected();
        let Some(o) = &mut self.open else {
            return;
        };
        if !show || o.matches.rating {
            return;
        }
        let Some(shelf) = o.matches.shelf.clone() else {
            return;
        };
        // Those in sight first. The server is asked for these, and for the others only when a filter needs them all: many
        // people ask it, and hardly anybody looks at every row.
        let every = there && self.filter.waits;
        let top = o.list.logical_scroll_top().item_ix;
        let n = o.work.len();
        let known = &o.matches;
        let missing = |row: &usize, there: bool| {
            let s = o.work.get(*row);
            s.is_some_and(|s| !s.header && !known.is_rated(s.id, there))
        };
        let sight = top..n.min(top + 40);
        let mut rows: Vec<usize> = sight.filter(|r| missing(r, there)).collect();
        let ask = !rows.is_empty() || every;
        if rows.is_empty() {
            let from = if every { 0 } else { o.matches.rated };
            let rest = (from..n).filter(|r| missing(r, every));
            rows = rest.take(ROWS).collect();
            if let Some(first) = rows.first().filter(|_| !every) {
                o.matches.rated = *first;
            }
        }
        rows.truncate(ROWS);
        let wanted: Vec<Wanted> = rows.iter().filter_map(|&r| o.work.wanted(r)).collect();
        if wanted.is_empty() {
            cx.notify();
            return;
        }
        o.matches.rating = true;
        let number = o.matches.number;
        let stop = Arc::clone(&o.matches.stop.0);
        let ids: Vec<SegmentId> = wanted.iter().map(|w| w.segment).collect();
        let there = self.rates_there();
        let ask = ask && there.is_some();
        let rates = cx.background_executor().spawn(async move {
            let there = there.filter(|_| ask);
            let there = there.map(|there| there(&ids)).unwrap_or_default();
            // a segment that the server does not know any more is not asked for again
            let answered = !there.is_empty();
            let mut out = Vec::with_capacity(wanted.len());
            for w in wanted {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let mut shelf = lock(&shelf);
                let rate = shelf.rate(&w)?;
                let words = shelf.words(&w.source);
                drop(shelf);
                let theirs = there.get(&w.segment).copied().unwrap_or(0);
                out.push((w.segment, rate.unwrap_or(0).max(theirs), words, answered));
            }
            Ok::<_, Error>(out)
        });
        cx.spawn(async move |this, cx| {
            let rates = rates.await;
            this.update(cx, |this, cx| {
                let current = this
                    .open
                    .as_ref()
                    .is_some_and(|o| o.matches.number == number);
                if !current {
                    return;
                }
                let rates = this.tell(rates, cx);
                let Some(o) = &mut this.open else {
                    return;
                };
                o.matches.rating = false;
                let Some(rates) = rates else {
                    return;
                };
                for (id, rate, words, asked) in rates {
                    // what the pane does not show is no match here either
                    let rate = if rate < LOWEST { 0 } else { rate };
                    let before = o.matches.rates.insert(id, rate);
                    if asked {
                        o.matches.asked.insert(id);
                    } else if let Some(before) = before {
                        o.matches.rates.insert(id, rate.max(before));
                    }
                    o.matches.words.insert(id, words);
                }
                // a picture for each handful would be too many
                let now = Instant::now();
                let last = o.matches.shown_at;
                if last.is_none_or(|t| now - t > Duration::from_millis(300)) {
                    o.matches.shown_at = Some(now);
                    cx.notify();
                }
                this.rate_rows(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Before the project is closed: what is still to be told to the TMs.
    pub fn finish_matches(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let changes = o.work.take_changes();
        let done = match (&o.matches.shelf, changes) {
            (Some(shelf), changes) => apply(&mut lock(shelf), changes),
            // the TMs were not open yet
            (None, Some(c)) if !c.confirmed.is_empty() => o.work.memory_files().and_then(|files| {
                let (from, to) = (o.work.source_language(), o.work.language());
                let (mut shelf, _) = Shelf::open(from, to, &files, Vec::new())?;
                shelf.confirmed(&c.confirmed)
            }),
            _ => Ok(()),
        };
        self.tell(done, cx);
    }

    /// Puts a match in the open segment, as if somebody had typed it.
    pub fn insert_match(&mut self, number: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Grid {
            return;
        }
        let Some(o) = &self.open else {
            return;
        };
        let Some(s) = o.work.get(o.active) else {
            return;
        };
        let offer = o
            .matches
            .offers
            .get(number)
            .filter(|_| o.matches.offers_for == Some(s.id));
        let Some(offer) = offer else {
            // the terms are numbered after the matches
            let before = o.matches.offers.len();
            let term = number.checked_sub(before);
            if term.is_some_and(|n| self.insert_term(n, window, cx)) {
                return;
            }
            return self.say(tw("match.no_number", &[&(number + 1)]), cx);
        };
        if let Some(why) = o.work.why_not(o.active) {
            return self.say_bad(why.to_string(), cx);
        }
        let swapped = o.matches.swapped.get(number).and_then(Option::as_ref);
        let text = swapped.map_or_else(|| offer.fitted(&s.source), |s| s.target.clone());
        self.set_translation(&text, window, cx);
    }

    /// The matches of the open segment, for the pane.
    pub fn offers(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let Some(o) = &self.open else {
            return Vec::new();
        };
        let Some(s) = o.work.get(o.active) else {
            return Vec::new();
        };
        let say = |key: &str| {
            let words = div().text_color(look.text3).child(t(key));
            vec![words.into_any_element()]
        };
        if o.matches.shelf.is_none() {
            return say("match.opening");
        }
        if o.matches.offers.is_empty() {
            return say("match.none");
        }
        let (from, to) = (o.work.source_language(), o.work.language());
        let offers = o.matches.offers.iter().enumerate();
        offers
            .map(|(i, offer)| {
                let entry = &offer.found.entry;
                let rate = offer.found.rate;
                let same = rate >= 100;
                let changed = difference(&s.source, &entry.source);
                let show = self.settings.show();
                let source = shown(changed.pieces.iter().map(|(p, t)| (*p, t)), show, look);
                let swapped = o.matches.swapped.get(i).and_then(Option::as_ref);
                let target = swapped.map_or_else(|| offer.fitted(&s.source), |s| s.target.clone());
                let mut parts = Vec::new();
                let mut at = 0;
                for place in swapped.iter().flat_map(|s| &s.places) {
                    parts.push((Part::Same, target.slice(at..place.start)));
                    parts.push((Part::New, target.slice(place.clone())));
                    at = place.end;
                }
                parts.push((Part::Same, target.slice(at..target.chars().len())));
                let translation = shown(parts.iter().map(|(p, t)| (*p, t)), show, look);
                let origin = match &offer.from {
                    Origin::Project => t("match.project"),
                    Origin::Memory(name) => name.clone(),
                };
                let mut about = vec![origin];
                if !entry.changed_by.is_empty() {
                    about.push(entry.changed_by.clone());
                }
                if entry.changed_at > 0 {
                    about.push(time(entry.changed_at));
                }
                let tip = if entry.document.is_empty() {
                    tw("match.insert", &[&(i + 1)])
                } else {
                    let insert = tw("match.insert", &[&(i + 1)]);
                    format!("{insert}\n{}", entry.document)
                };
                let tip = match swapped {
                    Some(s) => {
                        let terms = s.terms.iter().map(|(old, new)| format!("{old} → {new}"));
                        let terms = terms.collect::<Vec<_>>().join(", ");
                        format!("{tip}\n{}", tw("match.terms", &[&terms]))
                    }
                    None => tip,
                };
                let right = |on: bool, d: Div| if on { d.text_right() } else { d };
                div()
                    .id(("offer", i))
                    .role(gpui_kit::Role::Button)
                    .aria_label(tw("match.name", &[&(i + 1), &rate, &target.spelled()]))
                    .flex()
                    .gap_2()
                    .py(px(5.))
                    .border_b_1()
                    .border_color(look.border)
                    .cursor_pointer()
                    .hover(|d| d.bg(look.raised))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.insert_match(i, window, cx);
                    }))
                    .child(
                        div()
                            .flex_none()
                            .w(px(38.))
                            .child(
                                div()
                                    .text_color(look.text3)
                                    .text_size(px(11.))
                                    .child((i + 1).to_string()),
                            )
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rate_colour(rate, look))
                                    .child(format!("{rate}%")),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(right(
                                tags::right_to_left(&target, to),
                                div().text_size(px(13.)).child(translation),
                            ))
                            .when(!same, |d| {
                                d.child(right(
                                    tags::right_to_left(&entry.source, from),
                                    div().text_color(look.text2).child(source),
                                ))
                            })
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(look.text3)
                                    .child(about.join(", ")),
                            ),
                    )
                    .into_any_element()
            })
            .collect()
    }
}

/// Whether two texts, by their words, are near enough for a match.
fn like(a: &[u32], b: &[u32]) -> bool {
    let (short, long) = (a.len().min(b.len()), a.len().max(b.len()));
    2 * short >= long && (a == b || similarity(a, b) >= 50)
}

/// The colour of a rate: ready, nearly, and with work left.
pub fn rate_colour(rate: u8, look: Look) -> Rgba {
    match rate {
        100.. => look.success,
        75.. => look.warning,
        _ => look.text2,
    }
}

/// A text, or the pieces of one, as they are read: what is gone struck through, what is new underlined, tags in their
/// colour.
pub fn shown<'a>(
    pieces: impl IntoIterator<Item = (Part, &'a Text)>,
    show: Show,
    look: Look,
) -> StyledText {
    let mut chars = String::new();
    let mut styles: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    // what the pairs that are open now do to the look
    let mut turns: Vec<(u32, Turn)> = Vec::new();
    for (part, text) in pieces {
        let base = match part {
            Part::Same => HighlightStyle::default(),
            Part::Gone => HighlightStyle {
                color: Some(look.error_text.into()),
                strikethrough: Some(StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(look.error_text.into()),
                }),
                ..HighlightStyle::default()
            },
            Part::New => HighlightStyle {
                color: Some(look.accent.into()),
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(look.accent.into()),
                    wavy: false,
                }),
                ..HighlightStyle::default()
            },
        };
        for piece in text.pieces() {
            let start = chars.len();
            let face = turns
                .iter()
                .fold(Face::PLAIN, |face, (_, t)| t.turned(face));
            let of_face = faces::style(face);
            let mut style = HighlightStyle {
                font_weight: of_face.font_weight,
                font_style: of_face.font_style,
                underline: base.underline.or(of_face.underline),
                strikethrough: base.strikethrough.or(of_face.strikethrough),
                ..base
            };
            match piece {
                // the end of a pair may not say what it ends
                Piece::Tag(tag)
                    if tag.kind == TagKind::Close
                        && turns.iter().any(|(n, _)| *n == tag.number) =>
                {
                    turns.retain(|(n, _)| *n != tag.number);
                }
                Piece::Tag(tag)
                    if show.faces
                        && let Some(turn) = tag.turn().filter(|t| t.whole) =>
                {
                    if tag.kind == TagKind::Open {
                        turns.push((tag.number, turn));
                    }
                }
                Piece::Chars(s) => chars.push_str(&s.replace('\n', "⏎ ").replace('\t', "⇥")),
                Piece::Tag(tag) => {
                    // on its own, or "%s" between Arabic words is read "s%"
                    chars.push('\u{2068}');
                    chars.push_str(&tags::label(tag, show.short));
                    chars.push('\u{2069}');
                    if part == Part::Same {
                        style.color = Some(look.tag.into());
                    }
                }
            }
            if style != HighlightStyle::default() && chars.len() > start {
                styles.push((start..chars.len(), style));
            }
        }
    }
    StyledText::new(chars).with_highlights(styles)
}
