// SPDX-License-Identifier: GPL-3.0-or-later
//! Tracked changes and highlights in the editor. What was added is underlined in the colour of who did it, and what was
//! taken out stands struck through in its place, also while one types; it is never a part of the text in the box.

use std::ops::Range;

use gpui_kit::{
    base::input::InlineNote,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{TextDecoration, TextareaState},
    },
    *,
};
use omegaq_core::{
    Text,
    project::Segment,
    text::Piece,
    tracked::{Change, Tracked},
    workflow::Role,
};

use crate::{
    commands::Command,
    editor::{Editor, Side},
    faces::View,
    look::Look,
    settings::Settings,
    side::time,
    tags,
    terms::underlined,
    texts::{t, tw},
    work::Work,
};

/// Of a longer part that was taken out, the text shows only the beginning and the end; the pane has all of it.
const LONGEST: usize = 40;

/// A part of a box's text and how it looks.
pub type Clothed = (Range<usize>, HighlightStyle);

/// How a text box draws its text.
pub struct Dress {
    pub decorations: Vec<TextDecoration>,
    pub notes: Vec<InlineNote>,
    /// It starts at the right when no letter says otherwise.
    rtl: bool,
}

impl Dress {
    pub fn put_on(self, state: &mut TextareaState, cx: &mut Context<TextareaState>) {
        state.set_decorations(self.decorations, cx);
        state.set_inline_notes(self.notes, cx);
        state.set_rtl(self.rtl, cx);
    }
}

/// A text as it is read in a line: tags by their short names.
fn in_a_line(text: &Text) -> String {
    let pieces = text.pieces().map(|piece| match piece {
        Piece::Chars(s) => s.to_owned(),
        Piece::Tag(tag) => tags::label(tag, true),
    });
    pieces.collect()
}

fn shortened(text: &str) -> String {
    let n = text.chars().count();
    if n <= LONGEST {
        return text.to_owned();
    }
    let start: String = text.chars().take(LONGEST - 12).collect();
    let end: String = text.chars().skip(n - 10).collect();
    format!("{start}…{end}")
}

/// Parts that may lie over each other as parts that do not, each with all that is said of it.
fn apart(all: &[Clothed]) -> Vec<Clothed> {
    let mut cuts: Vec<usize> = all.iter().flat_map(|(r, _)| [r.start, r.end]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let parts = cuts.windows(2).filter_map(|w| {
        let &[from, to] = w else { return None };
        let around = all.iter().filter(|(r, _)| r.start <= from && to <= r.end);
        let style = around.map(|(_, s)| *s).reduce(HighlightStyle::highlight)?;
        Some((from..to, style))
    });
    parts.collect()
}

fn colour_of(work: &Work, look: Look, person: &str) -> Rgba {
    look.authors[work.number_of(person) % look.authors.len()]
}

/// How a text is drawn: `styles` (its bold and italics, its terms), its highlights and its tracked changes.
#[allow(clippy::too_many_arguments)]
pub fn dress(
    view: &View,
    text: &Text,
    segment: &Segment,
    side: Side,
    mut styles: Vec<Clothed>,
    tracked: Option<&Tracked>,
    work: &Work,
    look: Look,
) -> Dress {
    let mut notes = Vec::new();
    let part =
        |range: &Range<usize>| view.place_of(text, range.start)..view.place_of(text, range.end);
    for h in work.highlights(segment.id) {
        let Some(range) = h.range(text).filter(|_| h.target == (side == Side::Target)) else {
            continue;
        };
        let colour = look.highlights[usize::from(h.colour.clamp(1, 5)) - 1];
        let style = HighlightStyle {
            background_color: Some(colour.into()),
            ..HighlightStyle::default()
        };
        styles.push((part(&range), style));
    }
    for change in tracked.map(Tracked::changes).unwrap_or_default() {
        let colour: Hsla = colour_of(work, look, &change.by).into();
        if !change.added.is_empty() {
            let style = HighlightStyle {
                color: Some(colour),
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(colour),
                    wavy: false,
                }),
                ..HighlightStyle::default()
            };
            styles.push((part(&change.place), style));
        }
        if !change.taken.is_empty() {
            notes.push(InlineNote {
                offset: view.place_of(text, change.place.start),
                text: shortened(&in_a_line(&change.taken)).into(),
                style: HighlightStyle {
                    color: Some(colour),
                    strikethrough: Some(StrikethroughStyle {
                        thickness: px(1.),
                        color: Some(colour),
                    }),
                    ..HighlightStyle::default()
                },
            });
        }
    }
    let decorations = apart(&styles).into_iter();
    Dress {
        decorations: decorations
            .map(|(range, style)| TextDecoration::new(range, style))
            .collect(),
        notes,
        rtl: match side {
            Side::Source => work.source_language(),
            Side::Target => work.language(),
        }
        .is_rtl(),
    }
}

/// The changes that a segment shows, if they are to be seen.
pub fn seen(
    settings: &Settings,
    work: &Work,
    segment: &Segment,
    typed: Option<&Text>,
) -> Option<Tracked> {
    let any = segment.tracked.is_some() || (typed.is_some() && work.tracks());
    (settings.changes && any)
        .then(|| work.tracked(segment, typed))
        .flatten()
}

/// How many characters more than its text a row shows.
pub fn taken_out(segment: &Segment) -> usize {
    let all = segment.tracked.iter().flat_map(Tracked::changes);
    all.map(|c| in_a_line(&c.taken).chars().count().min(LONGEST))
        .sum()
}

impl Editor {
    /// The part of the open segment that a command is about: the side, its text, and what is chosen in it.
    fn part_chosen(&self, cx: &App) -> Option<(Side, Text, Range<usize>)> {
        let o = self.open.as_ref()?;
        let s = o.work.get(o.active)?;
        let (state, text) = match o.side {
            Side::Source => (&self.source, s.source.clone()),
            Side::Target => (&self.target, self.now_typed()),
        };
        let view = crate::faces::view(&text, &s.source, self.settings.show());
        let chosen = state.read(cx).selected_range();
        let place = |at| view.place_in(&text, at).unwrap_or(text.chars().len());
        Some((o.side, text.clone(), place(chosen.start)..place(chosen.end)))
    }

    /// Tracks the changes of the role that works, or does not any more.
    pub fn toggle_tracking(&mut self, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let Some(o) = &mut self.open else {
            return;
        };
        let on = !o.work.tracks();
        let role = Self::role_name(o.work.role);
        let done = o.work.set_tracks(on);
        if self.tell(done, cx).is_some() {
            let key = if on { "track.on" } else { "track.off" };
            self.say(tw(key, &[&role]), cx);
        }
    }

    pub fn toggle_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        self.settings.changes = !self.settings.changes;
        self.save_settings(cx);
        self.rows_changed(None, window, cx);
    }

    /// Goes to the next change: in the open segment after the caret, or else in the next one that has some.
    pub fn next_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let part = self.part_chosen(cx);
        let Some(o) = &self.open else {
            return;
        };
        let Some(s) = o.work.get(o.active) else {
            return;
        };
        let from = match part {
            Some((Side::Target, _, part)) => Some(part),
            _ => None,
        };
        let changes = s.tracked.as_ref().map(Tracked::changes).unwrap_or_default();
        let here = changes.iter().find(|c| match &from {
            Some(p) => c.place.start > p.start || (c.place.end > p.end && c.place.start >= p.start),
            None => true,
        });
        if let Some(change) = here {
            return self.choose_change(&change.place.clone(), window, cx);
        }
        match o.work.next_tracked(o.active) {
            Some(row) => {
                if row == o.active {
                    self.open_row(row, Side::Target, None, window, cx);
                } else {
                    self.jump(row, window, cx);
                }
                let first = self.open.as_ref().and_then(|o| {
                    let all = o.work.get(o.active)?.tracked.as_ref()?.changes();
                    all.first().map(|c| c.place.clone())
                });
                if let Some(place) = first {
                    self.choose_change(&place, window, cx);
                }
            }
            None => self.say(t("track.none"), cx),
        }
    }

    /// Selects what a change added, or puts the caret where something was taken out.
    fn choose_change(&mut self, place: &Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(s) = o.work.get(o.active) else {
            return;
        };
        let text = s.target().cloned().unwrap_or_default();
        let view = crate::faces::view(&text, &s.source, self.settings.show());
        let range = view.place_of(&text, place.start)..view.place_of(&text, place.end);
        o.side = Side::Target;
        self.target.update(cx, |s, cx| {
            s.focus(window, cx);
            s.set_selected_range(range, cx);
        });
        cx.notify();
    }

    /// Accepts or rejects: the change at the caret or those that are selected; in several chosen rows, all.
    pub fn decide_here(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows();
        if rows.len() > 1 {
            return self.decide_in(&rows, accept, |_| true, window, cx);
        }
        self.save_typed(cx);
        let part = match self.part_chosen(cx) {
            Some((Side::Target, _, part)) => part,
            _ => return self.say(t("track.not_here"), cx),
        };
        let touched = move |c: &Change| {
            if part.is_empty() {
                c.place.start <= part.start && part.start <= c.place.end
            } else {
                c.place.start < part.end && part.start < c.place.end
                    || (c.place.is_empty()
                        && part.start <= c.place.start
                        && c.place.end <= part.end)
            }
        };
        let any = self.open.as_ref().and_then(|o| {
            let all = o.work.get(o.active)?.tracked.as_ref()?.changes();
            all.iter().any(&touched).then_some(())
        });
        if any.is_none() {
            return self.say(t("track.not_here"), cx);
        }
        self.decide_in(&rows, accept, touched, window, cx);
        self.next_change(window, cx);
    }

    /// Accepts or rejects those changes of some rows that `which` says.
    pub fn decide_in(
        &mut self,
        rows: &[usize],
        accept: bool,
        which: impl Fn(&Change) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_typed(cx);
        let Some(o) = &mut self.open else {
            return;
        };
        let one = rows.len() == 1;
        let why = o.work.why_not(o.active).filter(|_| one);
        let done = o.work.decide(rows, accept, which);
        let Some((n, left)) = self.tell(done, cx) else {
            return;
        };
        if let Some(why) = why {
            return self.say_bad(why.to_string(), cx);
        }
        if n == 0 && left == 0 {
            return self.say(t("track.none"), cx);
        }
        self.rows_changed(None, window, cx);
        let key = if accept {
            "track.accepted"
        } else {
            "track.rejected"
        };
        let mut text = tw(key, &[&n]);
        if left > 0 {
            text.push(' ');
            text += &tw("track.left", &[&left]);
        }
        self.say(text, cx);
    }

    /// All changes of the document's rows that are shown.
    pub fn decide_document(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let Some(o) = &self.open else {
            return;
        };
        let rows: Vec<usize> = (0..o.work.len())
            .filter(|&r| o.work.get(r).is_some_and(|s| s.tracked.is_some()))
            .collect();
        if rows.is_empty() {
            return self.say(t("track.none"), cx);
        }
        self.decide_in(&rows, accept, |_| true, window, cx);
    }

    /// Colours what is selected in the source or the translation; without a selection the word at the caret. Without a
    /// colour, takes it away there, or from the whole text when nothing is selected.
    pub fn mark_with(&mut self, colour: Option<u8>, cx: &mut Context<Self>) {
        let Some((side, text, mut part)) = self.part_chosen(cx) else {
            return;
        };
        if part.is_empty() {
            part = match colour {
                Some(_) => word_at(&text, part.start),
                None => 0..text.chars().len(),
            };
        }
        if part.is_empty() {
            return self.say(t("highlight.nothing"), cx);
        }
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o
            .work
            .highlight(o.active, side == Side::Target, &text, part, colour);
        if self.tell(done, cx).is_none() {
            return;
        }
        self.dress_open(cx);
        cx.notify();
    }

    /// Draws the open segment's boxes anew, with what is in them now.
    pub fn dress_open(&mut self, cx: &mut Context<Self>) {
        let look = self.look;
        let show = self.settings.show();
        let target = self.now_typed();
        let Some(o) = &self.open else {
            return;
        };
        let Some(s) = o.work.get(o.active) else {
            return;
        };
        let tracked = seen(&self.settings, &o.work, s, o.typed.as_ref());
        for (state, side, text, tracked) in [
            (&self.source, Side::Source, &s.source, None),
            (&self.target, Side::Target, &target, tracked.as_ref()),
        ] {
            let view = crate::faces::view(text, &s.source, show);
            // while a letter is being composed the box has more than the text
            if state.read(cx).value() != view.value.as_str() {
                continue;
            }
            let mut styles = view.styles(s.face);
            if side == Side::Source && o.terms.hits_for == Some(s.id) {
                styles.extend(underlined(&view, text, &o.terms.hits, look));
            }
            let dress = dress(&view, text, s, side, styles, tracked, &o.work, look);
            state.update(cx, |s, cx| dress.put_on(s, cx));
        }
    }

    /// The pane's list of the open segment's changes, each with its buttons.
    pub fn changes_here(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let Some(o) = &self.open else {
            return Vec::new();
        };
        let Some(s) = o.work.get(o.active) else {
            return Vec::new();
        };
        let changes = o.work.tracked(s, o.typed.as_ref());
        let changes = changes.as_ref().map(Tracked::changes).unwrap_or_default();
        let may = o.work.role != Role::Lqa && o.work.why_not(o.active).is_none();
        let line = |(n, change): (usize, Change)| {
            let colour = colour_of(&o.work, look, &change.by);
            let (gone, new) = (in_a_line(&change.taken), in_a_line(&change.added));
            let space = if gone.is_empty() || new.is_empty() {
                ""
            } else {
                " "
            };
            let words = format!("{gone}{space}{new}");
            let hsla: Hsla = colour.into();
            let styles = [
                (
                    0..gone.len(),
                    HighlightStyle {
                        color: Some(hsla),
                        strikethrough: Some(StrikethroughStyle {
                            thickness: px(1.),
                            color: Some(hsla),
                        }),
                        ..HighlightStyle::default()
                    },
                ),
                (
                    gone.len() + space.len()..words.len(),
                    HighlightStyle {
                        color: Some(hsla),
                        underline: Some(UnderlineStyle {
                            thickness: px(1.),
                            color: Some(hsla),
                            wavy: false,
                        }),
                        ..HighlightStyle::default()
                    },
                ),
            ];
            let styles = styles.into_iter().filter(|(r, _)| !r.is_empty());
            let button = |id: &'static str, icon: &'static str, key: &'static str, accept: bool| {
                Button::new((id, n))
                    .ghost()
                    .xsmall()
                    .icon(gpui_kit::component::Icon::empty().path(icon))
                    .accessibility_label(t(key))
                    .tooltip(t(key))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.save_typed(cx);
                        // the one with this number, in the text as it is now
                        let at = this.open.as_ref().and_then(|o| {
                            let all = o.work.get(o.active)?.tracked.as_ref()?.changes();
                            all.into_iter().nth(n)
                        });
                        if let (Some(change), Some(row)) =
                            (at, this.open.as_ref().map(|o| o.active))
                        {
                            this.decide_in(&[row], accept, move |c| *c == change, window, cx);
                        }
                    }))
            };
            div()
                .flex()
                .items_start()
                .gap_1()
                .py_1()
                .border_b_1()
                .border_color(look.border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(look.text2)
                                .child(format!("{}, {}", change.by, time(change.at))),
                        )
                        .child(StyledText::new(words.clone()).with_highlights(styles)),
                )
                .children(may.then(|| button("accept", "icons/check.svg", "command.accept", true)))
                .children(may.then(|| button("reject", "icons/x.svg", "command.reject", false)))
                .into_any_element()
        };
        changes.into_iter().enumerate().map(line).collect()
    }

    /// What the commands about changes and highlights do.
    pub fn run_change(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.open.as_ref().map_or(0, |o| o.active);
        match command {
            Command::TrackChanges => self.toggle_tracking(cx),
            Command::ShowChanges => self.toggle_changes(window, cx),
            Command::NextChange => self.next_change(window, cx),
            Command::Accept => self.decide_here(true, window, cx),
            Command::Reject => self.decide_here(false, window, cx),
            Command::AcceptSegment => self.decide_in(&[row], true, |_| true, window, cx),
            Command::RejectSegment => self.decide_in(&[row], false, |_| true, window, cx),
            Command::AcceptDocument => self.decide_document(true, window, cx),
            Command::RejectDocument => self.decide_document(false, window, cx),
            other => self.mark_with(other.highlight(), cx),
        }
    }
}

/// The word around a place, in the text's characters.
fn word_at(text: &Text, at: usize) -> Range<usize> {
    let chars = text.chars();
    let inside = |c: char| c.is_alphanumeric() || matches!(c, '\'' | '’' | '-');
    let before = chars[..at].chars().rev().take_while(|c| inside(*c));
    let after = chars[at..].chars().take_while(|c| inside(*c));
    at - before.map(char::len_utf8).sum::<usize>()..at + after.map(char::len_utf8).sum::<usize>()
}

#[cfg(test)]
mod tests {
    // not the toolkit's macro of that name
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn long_and_overlapping_parts() {
        assert_eq!(shortened("short"), "short");
        let long = shortened(&"abcdefghij".repeat(9));
        assert_eq!(long.chars().count(), LONGEST - 1);
        assert!(long.starts_with("abc") && long.contains('…') && long.ends_with("hij"));
        let of = |range, bold: bool, back: bool| {
            let style = HighlightStyle {
                font_weight: bold.then_some(FontWeight::BOLD),
                background_color: back.then(white),
                ..HighlightStyle::default()
            };
            (range, style)
        };
        let all = apart(&[of(4..9, false, true), of(0..6, true, false)]);
        let ranges: Vec<_> = all.iter().map(|(r, _)| r.clone()).collect();
        assert_eq!(ranges, [0..4, 4..6, 6..9]);
        assert!(all[1].1.font_weight.is_some() && all[1].1.background_color.is_some());
        assert_eq!(word_at(&"el árbol verde".into(), 5), 3..9);
        assert_eq!(word_at(&"a, b".into(), 2), 2..2);
    }
}
