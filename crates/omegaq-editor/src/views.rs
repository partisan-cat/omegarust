// SPDX-License-Identifier: GPL-3.0-or-later
//! Views: segments of several documents as one list. The page that makes one, the page with all of them, and opening
//! them.

use std::{
    collections::{HashMap, HashSet},
    sync::atomic::Ordering,
};

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
        radio::{Radio, RadioGroup},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Error, Result,
    filter::{Filter, Known, Order},
    project::{DocumentId, Segment, SegmentId, View},
    tm::{Wanted, delta::size},
    view::Conditions,
};

use crate::{
    commands::Command,
    editor::{Editor, Page},
    matches::lock,
    side::time,
    texts::{t, tw},
    work::Work,
};

/// What the page that makes a view has chosen.
pub struct NewView {
    name: Entity<InputState>,
    /// 0: the open document, 1: all, 2: those that are ticked.
    where_: usize,
    ticked: HashSet<DocumentId>,
    /// 0: all segments, 1: those with a repeated source, 2: from one number to another.
    what: usize,
    at_least: usize,
    one_of_each: bool,
    from: Entity<InputState>,
    to: Entity<InputState>,
    /// Only what the filter bar lets through, in its order.
    filtered: bool,
    /// Segments that somebody found and wants as a view.
    listed: Vec<SegmentId>,
    /// How many there would be.
    counted: Option<String>,
    _subscription: Subscription,
}

/// What is being done in the page with all views.
#[derive(Default)]
pub struct Listed {
    renaming: Option<(i64, Entity<InputState>, Subscription)>,
    /// Somebody pressed Delete once.
    deleting: Option<i64>,
}

type Rates = HashMap<SegmentId, u8>;

impl Editor {
    // ------------------------------------------------------------------ opening

    pub fn show_view(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        // the matches are told what changed before other segments come
        self.look_up(cx);
        self.busy = None;
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.show_view(id);
        if self.tell(done, cx).is_none() {
            return;
        }
        self.page = Page::Grid;
        if let Some(o) = &mut self.open {
            o.matches.other_rows();
        }
        self.rows_changed(Some(0), window, cx);
        if !self.filter.is_empty() {
            self.apply_filter(window, cx);
        }
        self.rate_rows(cx);
    }

    /// Finds the segments of the open view again, by what decided on them.
    pub fn renew_open_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.open.as_ref().and_then(|o| o.work.view()).map(|v| v.id);
        match id {
            Some(id) => self.renew_view(id, window, cx),
            None => self.say(t("view.none_open"), cx),
        }
    }

    fn renew_view(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let view = self
            .open
            .as_ref()
            .and_then(|o| o.work.views().iter().find(|v| v.id == id).cloned());
        let Some(view) = view else {
            return;
        };
        let (conditions, listed) = (view.conditions.clone(), view.segments.clone());
        let then =
            move |this: &mut Self, found: Found, window: &mut Window, cx: &mut Context<Self>| {
                let Some(o) = &mut this.open else {
                    return;
                };
                let before = view.segments.len();
                let done = o.work.renew_view(id, &found.segments, found.words);
                let open = o.work.view().is_some_and(|v| v.id == id);
                if this.tell(done, cx).is_none() {
                    return;
                }
                if open && this.page == Page::Grid {
                    this.show_view(id, window, cx);
                }
                this.say(
                    tw(
                        "view.renewed",
                        &[&view.name, &found.segments.len(), &before],
                    ),
                    cx,
                );
            };
        self.find_segments(conditions, listed, then, window, cx);
    }

    /// "In this document", or in the view that is open.
    pub fn in_this(&self) -> String {
        let work = self.open.as_ref().map(|o| &o.work);
        if work.is_some_and(|w| w.slice().is_some()) {
            return t("fill.where.slice");
        }
        let view = work.is_some_and(|w| w.view().is_some());
        t(if view {
            "fill.where.view"
        } else {
            "fill.where.document"
        })
    }

    /// The segments that conditions decide on. When their match rates are asked for, those are worked out first, in
    /// the background.
    fn find_segments(
        &mut self,
        conditions: Conditions,
        listed: Vec<SegmentId>,
        then: impl FnOnce(&mut Self, Found, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(o) = &self.open else {
            return;
        };
        let rates = o.matches.rates.clone();
        let missing: Result<Vec<Wanted>> = if conditions.filter.needs_rates() {
            let documents = o.work.documents().iter();
            let documents = documents.filter(|d| conditions.takes(d.id));
            documents
                .map(|d| o.work.wanted_in(d, |s| !rates.contains_key(&s.id)))
                .collect::<Result<Vec<_>>>()
                .map(|all| all.into_iter().flatten().collect())
        } else {
            Ok(Vec::new())
        };
        let Some(missing) = self.tell(missing, cx) else {
            return;
        };
        if missing.is_empty() {
            let found = self.chosen(&conditions, &listed, &rates);
            if let Some(found) = self.tell(found, cx) {
                then(self, found, window, cx);
            }
            return;
        }
        let shelf = self.open.as_ref().and_then(|o| o.matches.shelf.clone());
        let Some(shelf) = shelf else {
            return self.say(t("match.opening"), cx);
        };
        let (done, stop) = self.begin_busy(missing.len(), cx);
        let found = cx.background_executor().spawn(async move {
            let mut rates = rates;
            for w in missing {
                if stop.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                let rate = lock(&shelf).rate(&w)?;
                rates.insert(w.segment, rate.unwrap_or(0));
                done.fetch_add(1, Ordering::Relaxed);
            }
            Ok::<_, Error>(Some(rates))
        });
        cx.spawn_in(window, async move |this, cx| {
            let rates = found.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                cx.notify();
                let Some(Some(rates)) = this.tell(rates, cx) else {
                    return;
                };
                let found = this.chosen(&conditions, &listed, &rates);
                if let Some(found) = this.tell(found, cx) {
                    then(this, found, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn chosen(
        &self,
        conditions: &Conditions,
        listed: &[SegmentId],
        rates: &Rates,
    ) -> Result<Found> {
        let Some(o) = &self.open else {
            return Ok(Found::default());
        };
        let all = o.work.segments_for(conditions)?;
        let found: HashSet<SegmentId> = all
            .iter()
            .filter(|s| self.mark_of(s.id, s.target()).is_some())
            .map(|s| s.id)
            .collect();
        let [commented, lqa] = o.work.remarked()?;
        let known = Known {
            role: o.work.role,
            rates,
            commented: &commented,
            lqa: &lqa,
            lqa_open: o.work.lqa_open(),
            highlighted: &o.work.highlighted(),
            found: &found,
            queries: &o.queries.states(o.work.language()),
            pictured: o.screens.pictured(),
            two: o.work.with_two(),
            measurer: o.measurer.as_deref(),
        };
        let segments = conditions.choose(&all, listed, &known)?;
        let texts: HashMap<SegmentId, &Segment> = all.iter().map(|s| (s.id, s)).collect();
        let words = |id: &SegmentId| texts.get(id).map_or(0, |s| size(&s.source).words);
        Ok(Found {
            words: segments.iter().map(words).sum(),
            segments,
        })
    }

    // ------------------------------------------------------------------ making one

    /// The page that makes a view. `listed`: of these segments; otherwise of what the page chooses.
    pub fn begin_view(
        &mut self,
        listed: Vec<SegmentId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.enter_page(Page::NewView, window, cx);
        let mut input = |key: &str| cx.new(|cx| InputState::new(window, cx).placeholder(t(key)));
        let name = input("view.name");
        let (from, to) = (input("view.from"), input("view.to"));
        let subscription = cx.subscribe_in(&name, window, |this, _, e: &InputEvent, window, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.make_view(window, cx);
            }
        });
        name.update(cx, |s, cx| s.focus(window, cx));
        let several = self
            .open
            .as_ref()
            .is_some_and(|o| o.work.documents().len() > 1);
        self.new_view = Some(NewView {
            name,
            where_: usize::from(several || !listed.is_empty()),
            ticked: HashSet::new(),
            what: 0,
            at_least: 2,
            one_of_each: true,
            from,
            to,
            filtered: !self.filter.is_empty() && listed.is_empty(),
            listed,
            counted: None,
            _subscription: subscription,
        });
        cx.notify();
    }

    /// What the page has chosen, as conditions.
    fn conditions(&self, cx: &App) -> Option<Conditions> {
        let (v, o) = (self.new_view.as_ref()?, self.open.as_ref()?);
        if !v.listed.is_empty() {
            return Some(Conditions {
                listed: true,
                ..Conditions::default()
            });
        }
        let documents = match v.where_ {
            0 => Some(vec![o.work.document()?.id]),
            1 => None,
            _ => {
                let all = o.work.documents().iter().map(|d| d.id);
                Some(all.filter(|id| v.ticked.contains(id)).collect())
            }
        };
        let one = documents.as_ref().is_some_and(|d| d.len() == 1);
        let number = |state: &Entity<InputState>| {
            let text = state.read(cx).value();
            text.trim().parse::<usize>().unwrap_or(0)
        };
        let rows = v.what == 2 && one;
        Some(Conditions {
            documents,
            filter: if v.filtered {
                self.filter.now()
            } else {
                Filter::default()
            },
            at_least: if v.what == 1 { v.at_least } else { 0 },
            one_of_each: v.what == 1 && v.one_of_each,
            from: if rows { number(&v.from) } else { 0 },
            to: if rows { number(&v.to) } else { 0 },
            listed: false,
        })
    }

    fn count_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let listed = self.new_view.as_ref().map(|v| v.listed.clone());
        let (Some(conditions), Some(listed)) = (self.conditions(cx), listed) else {
            return;
        };
        let then = |this: &mut Self, found: Found, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(v) = &mut this.new_view {
                v.counted = Some(tw("view.size", &[&found.segments.len(), &found.words]));
            }
            cx.notify();
        };
        self.find_segments(conditions, listed, then, window, cx);
    }

    fn make_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((name, listed)) = self
            .new_view
            .as_ref()
            .map(|v| (v.name.read(cx).value().to_string(), v.listed.clone()))
        else {
            return;
        };
        let Some(conditions) = self.conditions(cx) else {
            return;
        };
        let keep = conditions.clone();
        let then =
            move |this: &mut Self, found: Found, window: &mut Window, cx: &mut Context<Self>| {
                let Some(o) = &mut this.open else {
                    return;
                };
                let done = o.work.add_view(&name, &keep, &found.segments, found.words);
                let Some(id) = this.tell(done, cx) else {
                    return;
                };
                this.new_view = None;
                // the view has what the filter let through, so all of it is shown
                this.page = Page::Grid;
                this.clear_filter(window, cx);
                this.show_view(id, window, cx);
                this.say(tw("view.made", &[&found.segments.len(), &found.words]), cx);
            };
        self.find_segments(conditions, listed, then, window, cx);
    }

    pub fn new_view_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let (Some(v), Some(o)) = (&self.new_view, &self.open) else {
            return div().into_any_element();
        };
        let look = self.look;
        let this = cx.entity().downgrade();
        let set = |f: fn(&mut NewView, usize)| {
            let this = this.clone();
            move |i: &usize, _: &mut Window, cx: &mut App| {
                let i = *i;
                this.update(cx, |this, cx| {
                    if let Some(v) = &mut this.new_view {
                        f(v, i);
                        v.counted = None;
                    }
                    cx.notify();
                })
                .ok();
            }
        };
        let radios = |id: &'static str, labels: Vec<(String, bool)>, at: usize| {
            let radios = labels.into_iter().enumerate();
            RadioGroup::vertical(id)
                .children(radios.map(|(i, (l, on))| Radio::new((id, i)).label(l).disabled(!on)))
                .selected_index(Some(at))
        };
        let check = |id: &'static str, label: String, on: bool, f: fn(&mut NewView, usize)| {
            let set = set(f);
            Checkbox::new(id)
                .label(label)
                .checked(on)
                .on_change(move |on, window, cx| set(&usize::from(*on), window, cx))
        };
        let mut parts: Vec<AnyElement> = vec![
            self.heading(t("view.name")).into_any_element(),
            div()
                .w(px(380.))
                .child(Input::new(&v.name).small().aria_label(t("view.name")))
                .into_any_element(),
        ];
        if v.listed.is_empty() {
            let here = o
                .work
                .document()
                .map(|d| d.name.clone())
                .unwrap_or_default();
            parts.push(self.heading(t("view.where")).into_any_element());
            parts.push(
                radios(
                    "view-where",
                    vec![
                        (tw("view.where.this", &[&here]), true),
                        (t("view.where.all"), true),
                        (t("view.where.these"), true),
                    ],
                    v.where_,
                )
                .on_change(set(|v, i| v.where_ = i))
                .into_any_element(),
            );
            if v.where_ == 2 {
                let boxes = o.work.documents().iter().enumerate().map(|(i, d)| {
                    let (this, id) = (this.clone(), d.id);
                    Checkbox::new(("view-document", i))
                        .label(d.name.clone())
                        .checked(v.ticked.contains(&id))
                        .on_change(move |on, _, cx| {
                            let on = *on;
                            this.update(cx, |this, cx| {
                                if let Some(v) = &mut this.new_view {
                                    if on {
                                        v.ticked.insert(id);
                                    } else {
                                        v.ticked.remove(&id);
                                    }
                                    v.counted = None;
                                }
                                cx.notify();
                            })
                            .ok();
                        })
                });
                let boxes = div()
                    .id("view-documents")
                    .ml_6()
                    .mt_2()
                    .p_2()
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .border_1()
                    .border_color(look.border)
                    .rounded(px(4.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(boxes);
                parts.push(boxes.into_any_element());
            }
            let one = v.where_ == 0 || (v.where_ == 2 && v.ticked.len() == 1);
            parts.push(self.heading(t("view.what")).into_any_element());
            // each with its details right under it
            let choice = |i: usize, key: &str, on: bool| {
                let set = set(|v, i| v.what = i);
                Radio::new(("view-what", i))
                    .label(t(key))
                    .checked(v.what == i)
                    .disabled(!on)
                    .on_change(move |_, window, cx| set(&i, window, cx))
            };
            let line = |radio: Radio| div().py_1().child(radio).into_any_element();
            parts.push(line(choice(0, "view.what.all", true)));
            parts.push(line(choice(1, "view.what.repeated", true)));
            if v.what == 1 {
                let step = |id: &'static str, sign: &'static str, name: &str, up: usize| {
                    Button::new(id)
                        .small()
                        .label(sign)
                        .accessibility_label(t(name))
                        .on_click({
                            let set = set(|v, up| {
                                v.at_least = if up == 1 {
                                    v.at_least + 1
                                } else {
                                    v.at_least.saturating_sub(1).max(2)
                                };
                            });
                            move |_, window, cx| set(&up, window, cx)
                        })
                };
                let details = div()
                    .ml_6()
                    .py_1()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(check(
                        "view-one-of-each",
                        t("view.one_of_each"),
                        v.one_of_each,
                        |v, on| v.one_of_each = on == 1,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(t("view.at_least"))
                            .child(step("fewer-times", "−", "view.fewer", 0))
                            .child(v.at_least.to_string())
                            .child(step("more-times", "+", "view.more", 1))
                            .child(t("view.times")),
                    );
                parts.push(details.into_any_element());
            }
            parts.push(line(choice(2, "view.what.rows", one)));
            if v.what == 2 && one {
                let field = |state: &Entity<InputState>, key: &str| {
                    let field = Input::new(state).small().aria_label(t(key));
                    div().w(px(110.)).child(field)
                };
                let details = div()
                    .ml_6()
                    .py_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(field(&v.from, "view.from"))
                    .child("–")
                    .child(field(&v.to, "view.to"));
                parts.push(details.into_any_element());
            }
            parts.push(self.heading(t("view.filter")).into_any_element());
            parts.push(if self.filter.is_empty() {
                self.hint(t("view.filter.none")).into_any_element()
            } else {
                let what = filter_words(&self.filter.now()).join("; ");
                check(
                    "view-filtered",
                    tw("view.filter.use", &[&what]),
                    v.filtered,
                    |v, on| v.filtered = on == 1,
                )
                .into_any_element()
            });
        } else {
            let text = tw("view.listed", &[&v.listed.len()]);
            parts.push(div().pt_4().child(text).into_any_element());
        }
        let nothing = v.where_ == 2 && v.ticked.is_empty() && v.listed.is_empty();
        let off = nothing || self.busy.is_some();
        parts.push(
            div()
                .pt_4()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("view-now")
                        .primary()
                        .label(t("view.now"))
                        .disabled(off)
                        .on_click(cx.listener(|this, _, window, cx| this.make_view(window, cx))),
                )
                .child(
                    Button::new("view-count")
                        .label(t("view.count"))
                        .disabled(off)
                        .on_click(cx.listener(|this, _, window, cx| this.count_view(window, cx))),
                )
                .children(v.counted.clone())
                .into_any_element(),
        );
        parts.extend(self.progress_bar(cx));
        self.framed_page(Command::NewView.label(), t("view.help"), parts, cx)
            .into_any_element()
    }

    // ------------------------------------------------------------------ all of them

    pub fn views_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(o) = &self.open else {
            return div().into_any_element();
        };
        let look = self.look;
        let open = o.work.view().map(|v| v.id);
        let done = o.work.views_done().unwrap_or_default();
        let mut parts: Vec<AnyElement> = vec![
            div()
                .py_2()
                .flex()
                .child(
                    Button::new("new-view")
                        .small()
                        .label(Command::NewView.short())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.begin_view(Vec::new(), window, cx);
                        })),
                )
                .into_any_element(),
        ];
        if o.work.views().is_empty() {
            let none = div().py_2().text_color(look.text3).child(t("view.none"));
            parts.push(none.into_any_element());
        }
        for (i, view) in o.work.views().iter().enumerate() {
            let id = view.id;
            let all = view.segments.len();
            let part = (done.get(i).copied().unwrap_or(0) * 100).checked_div(all);
            let about = [
                tw("view.size", &[&all, &view.words]),
                tw("view.done", &[&part.unwrap_or(0)]),
                time(view.at),
            ];
            let naming = self.views.renaming.as_ref().filter(|(n, ..)| *n == id);
            let name = match naming {
                Some((_, state, _)) => {
                    let field = Input::new(state).small().aria_label(t("view.name"));
                    div().w(px(300.)).child(field).into_any_element()
                }
                None => div()
                    .id(("view-name", i))
                    .role(gpui_kit::Role::Button)
                    .aria_label(tw("view.open.one", &[&view.name]))
                    .cursor_pointer()
                    .font_weight(FontWeight::SEMIBOLD)
                    .hover(|d| d.text_color(look.accent))
                    .child(view.name.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_view(id, window, cx);
                    }))
                    .into_any_element(),
            };
            let sure = self.views.deleting == Some(id);
            let button =
                |name: &'static str, key: &str| Button::new((name, i)).small().label(t(key));
            parts.push(
                div()
                    .py_2()
                    .border_b_1()
                    .border_color(look.border)
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(name)
                            .child(div().text_color(look.text2).child(about.join(" · ")))
                            .child(self.hint(described(view, &o.work))),
                    )
                    .child(
                        button("view-open", "view.open")
                            .disabled(open == Some(id))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.show_view(id, window, cx);
                            })),
                    )
                    .child(button("view-again", "view.again").on_click(
                        cx.listener(move |this, _, window, cx| this.renew_view(id, window, cx)),
                    ))
                    .child(button("view-rename", "view.rename").on_click(
                        cx.listener(move |this, _, window, cx| this.begin_renaming(id, window, cx)),
                    ))
                    .child(
                        button(
                            "view-delete",
                            if sure {
                                "view.delete.sure"
                            } else {
                                "view.delete"
                            },
                        )
                        .when(sure, |b| b.danger())
                        .on_click(cx.listener(move |this, _, _, cx| this.delete_view(id, cx))),
                    )
                    .into_any_element(),
            );
        }
        parts.extend(self.progress_bar(cx));
        self.framed_page(Command::Views.label(), t("view.all.help"), parts, cx)
            .into_any_element()
    }

    fn begin_renaming(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let views = self.open.as_ref().map(|o| o.work.views());
        let old = views.and_then(|all| all.iter().find(|v| v.id == id));
        let Some(old) = old.map(|v| v.name.clone()) else {
            return;
        };
        let state = cx.new(|cx| InputState::new(window, cx).default_value(old));
        state.update(cx, |s, cx| s.focus(window, cx));
        let subscription =
            cx.subscribe_in(&state, window, move |this, state, e: &InputEvent, _, cx| {
                match e {
                    InputEvent::PressEnter { .. } => {
                        let name = state.read(cx).value().to_string();
                        let Some(o) = &mut this.open else {
                            return;
                        };
                        let done = o.work.rename_view(id, &name);
                        if this.tell(done, cx).is_some() {
                            this.views.renaming = None;
                        }
                    }
                    InputEvent::Blur => this.views.renaming = None,
                    _ => {}
                }
                cx.notify();
            });
        self.views.deleting = None;
        self.views.renaming = Some((id, state, subscription));
        cx.notify();
    }

    fn delete_view(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.views.deleting != Some(id) {
            self.views.deleting = Some(id);
            return cx.notify();
        }
        self.views.deleting = None;
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.remove_view(id);
        o.matches.other_rows();
        self.tell(done, cx);
        cx.notify();
    }
}

/// The segments of a view, and how many words their sources have.
#[derive(Debug, Default)]
struct Found {
    segments: Vec<SegmentId>,
    words: usize,
}

/// A filter in words, a part for each thing it asks for.
fn filter_words(f: &Filter) -> Vec<String> {
    let mut out = Vec::new();
    if !f.source.is_empty() {
        out.push(tw("view.said.source", &[&f.source]));
    }
    if !f.target.is_empty() {
        out.push(tw("view.said.target", &[&f.target]));
    }
    if !f.states.is_empty() {
        let states = f.states.iter();
        let states = states.map(|s| t(&format!("filter.state.{}", s.name())));
        out.push(states.collect::<Vec<_>>().join(", "));
    }
    if f.order != Order::Document {
        out.push(t(&format!("filter.order.{}", f.order.name())));
    }
    out
}

/// What decided on the segments of a view, in words.
fn described(view: &View, work: &Work) -> String {
    let c = &view.conditions;
    if c.listed {
        return t("view.said.listed");
    }
    let name = |id: &DocumentId| {
        let all = work.documents().iter();
        all.clone().find(|d| d.id == *id).map(|d| d.name.clone())
    };
    let mut out = vec![match c.documents.as_deref() {
        None => t("view.said.all"),
        Some([one]) => name(one).unwrap_or_default(),
        Some(several) => tw("view.said.several", &[&several.len()]),
    }];
    if c.at_least > 1 {
        out.push(tw("view.said.repeated", &[&c.at_least]));
    }
    if c.one_of_each {
        out.push(t("view.one_of_each"));
    }
    if c.from > 0 || c.to > 0 {
        let to = if c.to == 0 {
            "…".to_owned()
        } else {
            c.to.to_string()
        };
        out.push(tw("view.said.rows", &[&c.from.max(1), &to]));
    }
    out.extend(filter_words(&c.filter));
    out.join("; ")
}
