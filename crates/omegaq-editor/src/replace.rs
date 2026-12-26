// SPDX-License-Identifier: GPL-3.0-or-later
//! Find and replace, under the segments: one place after the other, or all of them in a list.

use std::{collections::HashMap, ops::Range};

use gpui_kit::{
    component::{
        Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Text,
    project::{Segment, SegmentId},
    search::{Hit, Search, Wanted, replaced},
    tm::delta::Part,
};

use crate::{
    editor::{Editor, Side},
    faces::view,
    matches::shown,
    texts::{t, tw},
};

/// A list has no more segments than these.
const MOST: usize = 5000;
/// So many characters of a text are seen before the first place found.
const BEFORE: usize = 30;

/// A segment where the words are.
struct Line {
    document: usize,
    place: usize,
    segment: SegmentId,
    side: Side,
    text: Text,
    hits: Vec<Hit>,
    /// The role may change it.
    free: bool,
    ticked: bool,
}

#[derive(Default)]
struct List {
    lines: Vec<Line>,
    more: bool,
    /// They are about to be replaced, and not only shown.
    replace: bool,
    /// The one that was gone to last.
    at: Option<usize>,
}

pub struct Replacer {
    find: Entity<InputState>,
    new: Entity<InputState>,
    case: bool,
    words: bool,
    regex: bool,
    /// In the source and not in the translation.
    source: bool,
    everywhere: bool,
    /// It is of one language and goes when another one is shown.
    list: Option<List>,
    _subscriptions: [Subscription; 2],
}

impl Replacer {
    pub fn drop_list(&mut self) {
        self.list = None;
    }

    fn wanted(&self, cx: &App) -> Wanted {
        Wanted {
            find: self.find.read(cx).value().into(),
            replace: self.new.read(cx).value().into(),
            match_case: self.case,
            whole_words: self.words,
            regex: self.regex,
        }
    }

    fn side(&self) -> Side {
        if self.source {
            Side::Source
        } else {
            Side::Target
        }
    }
}

impl Editor {
    /// Opens the panel, or goes to it, with what is selected in the open segment.
    pub fn open_replacer(&mut self, new: bool, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.open.as_ref().map_or(Side::Target, |o| o.side);
        let from = match side {
            Side::Source => &self.source,
            Side::Target => &self.target,
        };
        let selected = from.read(cx).selected_text().to_string();
        if self.replacer.is_none() {
            let mut input =
                |key: &str| cx.new(|cx| InputState::new(window, cx).placeholder(t(key)));
            let (find, with) = (input("find.find"), input("find.new"));
            let subscriptions = [&find, &with].map(|state| {
                cx.subscribe_in(state, window, |this, _, e: &InputEvent, window, cx| {
                    if matches!(e, InputEvent::PressEnter { .. }) {
                        this.find_next(window, cx);
                    }
                })
            });
            self.replacer = Some(Replacer {
                find,
                new: with,
                case: false,
                words: false,
                regex: false,
                source: side == Side::Source && !new,
                everywhere: false,
                list: None,
                _subscriptions: subscriptions,
            });
            self.quality = None;
        }
        let Some(r) = &mut self.replacer else {
            return;
        };
        if new {
            r.source = false;
        }
        if !selected.is_empty() && !selected.contains('\n') {
            r.find.update(cx, |s, cx| s.set_value(selected, window, cx));
        }
        let to = if new && !r.find.read(cx).value().is_empty() {
            &r.new
        } else {
            &r.find
        };
        to.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub fn close_replacer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.replacer = None;
        self.target.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn searcher(&mut self, cx: &mut Context<Self>) -> Option<(Search, Side)> {
        let r = self.replacer.as_ref()?;
        let (wanted, side) = (r.wanted(cx), r.side());
        let search = self.tell(Search::new(&wanted), cx)?;
        Some((search, side))
    }

    /// The texts of a row, as they are now.
    fn text_of_row(&self, row: usize, side: Side) -> Option<Text> {
        let o = self.open.as_ref()?;
        let s = o.work.get(row)?;
        Some(match side {
            Side::Source => s.source.clone(),
            Side::Target if row == o.active => self.now_typed(),
            Side::Target => s.target().cloned().unwrap_or_default(),
        })
    }

    /// What is selected in the open segment, as a part of its text's characters.
    fn selected(&self, side: Side, cx: &App) -> Option<Range<usize>> {
        let o = self.open.as_ref()?;
        let text = self.text_of_row(o.active, side)?;
        let source = &o.work.get(o.active)?.source;
        let seen = view(&text, source, self.settings.show());
        let state = match side {
            Side::Source => &self.source,
            Side::Target => &self.target,
        };
        let part = state.read(cx).selected_range();
        Some(seen.place_in(&text, part.start)?..seen.place_in(&text, part.end)?)
    }

    /// Selects a part of a row's text.
    fn select(
        &mut self,
        row: usize,
        side: Side,
        range: &Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open.as_ref().is_some_and(|o| o.active != row) {
            self.jump(row, window, cx);
        }
        let Some(text) = self.text_of_row(row, side) else {
            return;
        };
        let source = self.open.as_ref().and_then(|o| o.work.get(row));
        let Some(source) = source.map(|s| s.source.clone()) else {
            return;
        };
        let part = view(&text, &source, self.settings.show()).part(&text, range);
        if let Some(o) = &mut self.open {
            o.side = side;
        }
        let state = match side {
            Side::Source => &self.source,
            Side::Target => &self.target,
        };
        state.update(cx, |s, cx| {
            s.focus(window, cx);
            s.set_selected_range(part, cx);
        });
        cx.notify();
    }

    /// Goes to the next place in the rows, after the caret, round the document.
    pub fn find_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.replacer.is_none() {
            return self.open_replacer(false, window, cx);
        }
        let Some((search, side)) = self.searcher(cx) else {
            return;
        };
        let Some(o) = &self.open else {
            return;
        };
        let (active, n) = (o.active, o.work.len());
        let after = if o.side == side {
            self.selected(side, cx).map_or(0, |r| r.end)
        } else {
            0
        };
        for step in 0..=n {
            let row = (active + step) % n.max(1);
            let Some(text) = self.text_of_row(row, side) else {
                continue;
            };
            let hits = search.hits(&text);
            let hit = hits.iter().find(|h| match step {
                0 => h.range.start >= after,
                // round, up to where it began
                _ if step == n => h.range.start < after,
                _ => true,
            });
            if let Some(hit) = hit {
                let range = hit.range.clone();
                return self.select(row, side, &range, window, cx);
            }
        }
        self.say(t("find.none"), cx);
    }

    /// Replaces what is selected, if it was found, and goes to the next one.
    fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((search, side)) = self.searcher(cx) else {
            return;
        };
        if side == Side::Source {
            return self.say(t("find.only_target"), cx);
        }
        let active = self.open.as_ref().map_or(0, |o| o.active);
        let here = self.open.as_ref().is_some_and(|o| o.side == side);
        let selected = self.selected(side, cx).filter(|_| here);
        let hit = self.text_of_row(active, side).and_then(|text| {
            search
                .hits(&text)
                .into_iter()
                .find(|h| Some(&h.range) == selected.as_ref())
        });
        let Some(hit) = hit else {
            return self.find_next(window, cx);
        };
        if let Some(why) = self.open.as_ref().and_then(|o| o.work.why_not(active)) {
            self.say_bad(why.to_string(), cx);
            return self.find_next(window, cx);
        }
        self.target
            .update(cx, |s, cx| s.replace(hit.new, window, cx));
        // when the box has told that it has another text
        cx.defer_in(window, |this, window, cx| this.find_next(window, cx));
    }

    /// Lists all places; with `replace`, to be replaced.
    fn list_all(&mut self, replace: bool, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let Some((search, side)) = self.searcher(cx) else {
            return;
        };
        let everywhere = self.replacer.as_ref().is_some_and(|r| r.everywhere);
        let side = if replace { Side::Target } else { side };
        let Some(o) = &self.open else {
            return;
        };
        let segments = o.work.searched(everywhere);
        let mut list = List {
            replace,
            ..List::default()
        };
        let Some(segments) = self.tell(segments, cx) else {
            return;
        };
        let Some(o) = &self.open else {
            return;
        };
        for (document, place, s) in segments {
            let text = match side {
                Side::Source => Some(&s.source),
                Side::Target => s.target(),
            };
            let Some(text) = text else {
                continue;
            };
            let hits = search.hits(text);
            if hits.is_empty() {
                continue;
            }
            if list.lines.len() == MOST {
                list.more = true;
                break;
            }
            let free = o.work.may_change(&s);
            list.lines.push(Line {
                document,
                place,
                segment: s.id,
                side,
                text: text.clone(),
                hits,
                free,
                ticked: free,
            });
        }
        if let Some(r) = &mut self.replacer {
            r.list = Some(list);
        }
        cx.notify();
    }

    /// Replaces in the segments that are ticked, as one change. A segment that has another translation than when the
    /// list was made stays as it is.
    fn replace_ticked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let list = self.replacer.as_mut().and_then(|r| r.list.take());
        let (Some(list), Some(o)) = (list, &self.open) else {
            return;
        };
        let Some(now) = self.tell(o.work.searched(true), cx) else {
            return;
        };
        let Some(o) = &mut self.open else {
            return;
        };
        let now: HashMap<SegmentId, Segment> = now.into_iter().map(|(_, _, s)| (s.id, s)).collect();
        let same = |l: &&Line| {
            let s = now.get(&l.segment);
            s.is_some_and(|s| s.target() == Some(&l.text) && o.work.may_change(s))
        };
        let ticked = list.lines.iter().filter(|l| l.ticked && l.free).count();
        let texts: Vec<(SegmentId, Text)> = list
            .lines
            .iter()
            .filter(|l| l.ticked && l.free)
            .filter(same)
            .map(|l| (l.segment, replaced(&l.text, &l.hits)))
            .collect();
        let done = o.work.put(&texts);
        if self.tell(done, cx).is_some() {
            let keep = self.replacer.as_ref().map(|r| r.new.clone());
            self.rows_changed(None, window, cx);
            if let Some(new) = keep {
                new.update(cx, |s, cx| s.focus(window, cx));
            }
            let mut said = tw("find.replaced", &[&texts.len()]);
            if texts.len() < ticked {
                said = format!("{said} {}", tw("find.changed", &[&(ticked - texts.len())]));
            }
            self.say(said, cx);
        }
    }

    fn go_to_line(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = &mut self.replacer else {
            return;
        };
        let Some(list) = &mut r.list else {
            return;
        };
        let Some(line) = list.lines.get(at) else {
            return;
        };
        let (document, segment, side) = (line.document, line.segment, line.side);
        let range = line.hits.first().map(|h| h.range.clone());
        list.at = Some(at);
        if self.go_to_segment(document, segment, window, cx) {
            let row = self.open.as_ref().map(|o| o.active);
            if let (Some(row), Some(range)) = (row, range) {
                self.select(row, side, &range, window, cx);
            }
        }
    }

    /// Goes to a segment of any document, also one that the filter hides. Whether it is still there.
    pub fn go_to_segment(
        &mut self,
        document: usize,
        segment: SegmentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(o) = &self.open else {
            return false;
        };
        if document != o.work.document_index() {
            let language = o.work.language().clone();
            self.show_document(document, language, window, cx);
        }
        let row = self.open.as_mut().and_then(|o| o.work.reveal(segment));
        match row {
            Some(row) => {
                self.view_changed();
                self.jump(row, window, cx);
            }
            None => self.say(t("qa.gone"), cx),
        }
        row.is_some()
    }

    // ------------------------------------------------------------------ the panel

    pub fn replace_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = self.look;
        let r = self.replacer.as_ref()?;
        let this = cx.entity().downgrade();
        let choice = |id: &'static str, on: bool, set: fn(&mut Replacer, bool)| {
            let this = this.clone();
            Checkbox::new(id)
                .label(t(&format!("find.{id}")))
                .checked(on)
                .on_change(move |on, _, cx| {
                    this.update(cx, |this, cx| {
                        if let Some(r) = &mut this.replacer {
                            set(r, *on);
                            r.list = None;
                        }
                        cx.notify();
                    })
                    .ok();
                })
        };
        let several = self
            .open
            .as_ref()
            .is_some_and(|o| o.work.documents().len() > 1);
        let column = || div().flex().flex_col().gap(px(5.));
        let buttons = || div().flex().items_center().gap_2();
        let line = |key: &str, state: &Entity<InputState>, off: bool| {
            let name = div().w(px(90.)).flex_none().text_color(look.text2);
            let field = Input::new(state).small().disabled(off).aria_label(t(key));
            buttons()
                .child(name.child(t(key)))
                .child(div().w(px(420.)).child(field))
        };
        let button = |id: &'static str| Button::new(id).small().label(t(&format!("find.{id}")));
        let mut panel = div()
            .id("replacer")
            .key_context("Replacer")
            .flex_none()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(look.outline)
            .bg(look.panel)
            // the two fields before the buttons, so that Tab goes from one to the other
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .px_2()
                    .pt(px(5.))
                    .child(
                        column()
                            .child(line("find.find", &r.find, false))
                            .child(line("find.new", &r.new, r.source)),
                    )
                    .child(
                        column()
                            .child(
                                buttons()
                                    .child(button("next").primary().on_click(cx.listener(
                                        |this, _, window, cx| this.find_next(window, cx),
                                    )))
                                    .child(button("all").on_click(
                                        cx.listener(|this, _, _, cx| this.list_all(false, cx)),
                                    )),
                            )
                            .child(
                                buttons()
                                    .child(button("replace").disabled(r.source).on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.replace_one(window, cx);
                                        }),
                                    ))
                                    .child(button("replace_all").disabled(r.source).on_click(
                                        cx.listener(|this, _, _, cx| this.list_all(true, cx)),
                                    )),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("find-close")
                            .small()
                            .ghost()
                            .icon(Icon::empty().path("icons/x.svg"))
                            .accessibility_label(t("find.close"))
                            .tooltip(t("find.close"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_replacer(window, cx)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .px_2()
                    .py(px(5.))
                    .child(choice("case", r.case, |r, on| r.case = on))
                    .child(choice("words", r.words, |r, on| r.words = on))
                    .child(choice("regex", r.regex, |r, on| r.regex = on))
                    .child(choice("source", r.source, |r, on| r.source = on))
                    .when(several, |d| {
                        d.child(choice("everywhere", r.everywhere, |r, on| {
                            r.everywhere = on;
                        }))
                    }),
            );
        if let Some(list) = &r.list {
            panel = panel.child(self.found_list(list, cx));
        }
        Some(panel.into_any_element())
    }

    fn found_list(&self, list: &List, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let n = list.lines.len();
        let ticked = list.lines.iter().filter(|l| l.ticked).count();
        let locked = list.lines.iter().filter(|l| !l.free).count();
        let mut summary = if n == 0 {
            t("find.none")
        } else {
            let places: usize = list.lines.iter().map(|l| l.hits.len()).sum();
            tw("find.count", &[&places, &n])
        };
        if list.more {
            summary = format!("{summary} {}", t("find.more"));
        }
        if list.replace && locked > 0 {
            summary = format!("{summary} {}", tw("find.locked", &[&locked]));
        }
        let lines = uniform_list(
            "found",
            n,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .filter_map(|i| this.found_line(i, cx))
                    .collect::<Vec<_>>()
            }),
        );
        div()
            .h(px(210.))
            .flex()
            .flex_col()
            .bg(look.editor)
            .border_t_1()
            .border_color(look.border)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .py(px(4.))
                    .border_b_1()
                    .border_color(look.border)
                    .child(div().text_color(look.text2).child(summary))
                    .when(list.replace && n > 0, |d| {
                        d.child(
                            Button::new("replace-now")
                                .small()
                                .primary()
                                .disabled(ticked == 0)
                                .label(tw("find.now", &[&ticked]))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.replace_ticked(window, cx);
                                })),
                        )
                    }),
            )
            .child(lines.flex_1().min_h_0())
            .into_any_element()
    }

    fn found_line(&self, i: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = self.look;
        let r = self.replacer.as_ref()?;
        let list = r.list.as_ref()?;
        let line = list.lines.get(i)?;
        let mut place = (line.place + 1).to_string();
        if r.everywhere {
            let documents = self.open.as_ref()?.work.documents();
            let name = documents.get(line.document).map_or("", |d| d.name.as_str());
            place = format!("{name} {place}");
        }
        // from a little before the first place, or it might not be seen
        let first = line.hits.first()?.range.start;
        let before = line.text.chars()[..first].char_indices().rev();
        let from = before.take(BEFORE).last().map_or(first, |(at, _)| at);
        let mut pieces: Vec<(Part, Text)> = Vec::new();
        if from > 0 {
            pieces.push((Part::Same, "…".into()));
        }
        let mut at = from;
        for hit in &line.hits {
            pieces.push((Part::Same, line.text.slice(at..hit.range.start)));
            let old = line.text.slice(hit.range.clone());
            if list.replace {
                pieces.push((Part::Gone, old));
                pieces.push((Part::New, hit.new.as_str().into()));
            } else {
                pieces.push((Part::New, old));
            }
            at = hit.range.end;
        }
        let end = line.text.chars().len();
        pieces.push((Part::Same, line.text.slice(at..end)));
        let show = self.settings.show();
        let text = shown(pieces.iter().map(|(p, t)| (*p, t)), show, look);
        let tip = if line.free || !list.replace {
            None
        } else {
            Some(t("find.not_free"))
        };
        let this = cx.entity().downgrade();
        Some(
            div()
                .id(("found-line", i))
                .role(gpui_kit::Role::Button)
                .aria_label(format!("{place}: {}", line.text.spelled()))
                .h(px(26.))
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .border_b_1()
                .border_color(look.border)
                .cursor_pointer()
                .when(list.at == Some(i), |d| d.bg(look.selected))
                .hover(|d| d.bg(look.raised))
                .when_some(tip, |d, tip| {
                    d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                })
                .on_click(cx.listener(move |this, _, window, cx| this.go_to_line(i, window, cx)))
                .when(list.replace, |d| {
                    d.child(
                        Checkbox::new(("tick", i))
                            .checked(line.ticked)
                            .disabled(!line.free)
                            .accessibility_label(tw("find.tick", &[&place]))
                            .on_change(move |on, _, cx| {
                                cx.stop_propagation();
                                this.update(cx, |this, cx| {
                                    let list = this.replacer.as_mut().and_then(|r| r.list.as_mut());
                                    if let Some(line) = list.and_then(|l| l.lines.get_mut(i)) {
                                        line.ticked = *on;
                                    }
                                    cx.notify();
                                })
                                .ok();
                            }),
                    )
                })
                .child(
                    div()
                        .w(px(if r.everywhere { 190. } else { 44. }))
                        .flex_none()
                        .truncate()
                        .text_color(look.text3)
                        .child(place),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(text),
                )
                .into_any_element(),
        )
    }
}
