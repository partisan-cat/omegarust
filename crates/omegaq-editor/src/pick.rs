// SPDX-License-Identifier: GPL-3.0-or-later
//! AutoPick: a list at the caret with what the source has that usually goes into the translation as it is. What is typed
//! makes the list shorter.

use std::ops::Range;

use gpui_kit::{
    component::{
        Icon, Sizable as _,
        input::{Input, InputEvent, InputState, MoveDown, MoveUp},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::pick::{Item, What, items};

use crate::{
    editor::{Editor, Side},
    grid::{chip, face_name},
    tags,
    texts::t,
};

pub struct Picker {
    items: Vec<Item>,
    /// Those that have what was typed, by their place in `items`.
    shown: Vec<usize>,
    at: usize,
    typed: Entity<InputState>,
    /// What goes when one is put in: the selection, or the start of an item that was typed already.
    range: Range<usize>,
    /// Where the caret was in the window.
    place: Point<Pixels>,
    _subscription: Subscription,
}

fn words(item: &Item) -> String {
    match &item.what {
        What::Chars(c) => c.clone(),
        What::Tag(tag) => tag.code.clone(),
        What::Pair(a, b) => format!("{}…{}", a.code, b.code),
    }
}

impl Picker {
    fn narrow(&mut self, typed: &str) {
        let typed = typed.trim().to_lowercase();
        let has = |i: &usize| words(&self.items[*i]).to_lowercase().contains(&typed);
        self.shown = (0..self.items.len()).filter(has).collect();
        // the first that is not in the translation yet
        let new = self.shown.iter().position(|i| !self.items[*i].used);
        self.at = new.unwrap_or(0);
    }
}

impl Editor {
    /// Opens the list, or closes it.
    pub fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.is_some() {
            return self.close_picker(window, cx);
        }
        let Some(o) = &self.open else {
            return;
        };
        let Some(s) = o.work.get(o.active).filter(|s| !s.header) else {
            return;
        };
        if let Some(why) = o.work.why_not(o.active) {
            return self.say_bad(why.to_string(), cx);
        }
        let state = self.target.read(cx);
        let selected = state.selected_range();
        let all = items(
            &s.source,
            &self.now_typed(),
            &o.terms.hits,
            !selected.is_empty(),
        );
        // bold and the like are no tags to be seen: only around what is selected
        let faces = self.settings.faces;
        let hidden = |i: &Item| {
            let tag = |t: &omegaq_core::Tag| t.turn().is_some_and(|t| t.whole);
            faces && matches!(&i.what, What::Tag(t) if tag(t))
        };
        let items: Vec<Item> = all.into_iter().filter(|i| !hidden(i)).collect();
        if items.is_empty() {
            return self.say(t("pick.none"), cx);
        }
        // the start of one of them may be there already
        let value = state.value();
        let mut range = selected;
        let mut begun = String::new();
        if range.is_empty() {
            let before = &value[..range.start];
            let word = before.rfind(char::is_whitespace);
            let from = word.map_or(0, |i| {
                i + before[i..].chars().next().map_or(0, char::len_utf8)
            });
            let typed = &before[from..];
            let starts = |i: &Item| {
                let words = words(i).to_lowercase();
                words.starts_with(&typed.to_lowercase())
            };
            if !typed.is_empty() && items.iter().any(starts) {
                typed.clone_into(&mut begun);
                range = from..range.end;
            }
        }
        let caret = state.cursor();
        let place = state.range_to_bounds(&(caret..caret));
        let place = place.unwrap_or_else(|| state.input_bounds()).bottom_left();
        let typed = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(t("pick.type"));
            s.set_value(begun.clone(), window, cx);
            s
        });
        let subscription = cx.subscribe_in(
            &typed,
            window,
            |this, state, e: &InputEvent, window, cx| match e {
                InputEvent::Change => {
                    let typed = state.read(cx).value();
                    if let Some(p) = &mut this.picker {
                        p.narrow(&typed);
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    let at = this.picker.as_ref().map(|p| p.at);
                    this.pick(at.unwrap_or(0), window, cx);
                }
                InputEvent::Blur => {
                    this.picker = None;
                    cx.notify();
                }
                InputEvent::Focus => {}
            },
        );
        typed.update(cx, |s, cx| s.focus(window, cx));
        let mut picker = Picker {
            items,
            shown: Vec::new(),
            at: 0,
            typed,
            range,
            place,
            _subscription: subscription,
        };
        picker.narrow(&begun);
        self.picker = Some(picker);
        cx.notify();
    }

    pub fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picker = None;
        self.target.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn move_pick(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.picker
            && !p.shown.is_empty()
        {
            let n = p.shown.len().cast_signed();
            p.at = (p.at.cast_signed() + by).rem_euclid(n).cast_unsigned();
        }
        cx.notify();
    }

    /// Puts one of those that are shown in the translation.
    fn pick(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.picker.take() else {
            return;
        };
        let item = p.shown.get(at).map(|i| p.items[*i].clone());
        if let Some(o) = &mut self.open {
            o.side = Side::Target;
        }
        let range = p.range;
        self.target.update(cx, |s, cx| {
            s.focus(window, cx);
            s.set_selected_range(range.clone(), cx);
        });
        match item.map(|i| i.what) {
            Some(What::Chars(chars)) => {
                self.target.update(cx, |s, cx| s.replace(chars, window, cx));
            }
            Some(What::Tag(tag)) => self.insert_tag(&tag, window, cx),
            Some(What::Pair(open, close)) => {
                if self.settings.faces && open.turn().is_some_and(|t| t.whole) {
                    // both halves are one look
                    self.insert_tag(&open, window, cx);
                } else {
                    self.target.update(cx, |s, cx| {
                        let inside = s.selected_text().to_string();
                        let new = format!("{}{inside}{}", tags::name(&open), tags::name(&close));
                        s.replace(new, window, cx);
                    });
                }
            }
            None => {}
        }
        cx.notify();
    }

    pub fn picker_box(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let look = self.look;
        let p = self.picker.as_ref()?;
        let short = self.settings.short_tags;
        let size = self.settings.text_size;
        let name = |item: &Item| -> AnyElement {
            let tag = |tag| chip(tags::label(tag, short).into(), false, false, size, look);
            match &item.what {
                What::Chars(c) => div().child(c.clone()).into_any_element(),
                What::Tag(t) => div().flex().child(tag(t)).into_any_element(),
                What::Pair(a, b) => match a.turn().filter(|t| t.whole && self.settings.faces) {
                    Some(turn) => div().child(face_name(turn)).into_any_element(),
                    None => div()
                        .flex()
                        .items_center()
                        .child(tag(a))
                        .child("…")
                        .child(tag(b))
                        .into_any_element(),
                },
            }
        };
        let lines = p.shown.iter().enumerate().map(|(n, i)| {
            let item = &p.items[*i];
            let on = n == p.at;
            div()
                .id(("pick", n))
                .role(gpui_kit::Role::ListItem)
                .aria_label(words(item))
                .aria_selected(on)
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py(px(3.))
                .cursor_pointer()
                .when(on, |d| d.bg(look.selected))
                .hover(|d| d.bg(look.selected))
                .child(div().w(px(14.)).flex_none().when(item.used, |d| {
                    d.child(
                        Icon::empty()
                            .path("icons/check.svg")
                            .size(px(13.))
                            .text_color(look.success),
                    )
                }))
                .child(div().flex_1().min_w_0().truncate().child(name(item)))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(look.text3)
                        .child(t(&format!("pick.{}", item.kind.name()))),
                )
                // before the list loses the keyboard, which closes it
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.pick(n, window, cx);
                    }),
                )
        });
        let lines: Vec<_> = lines.collect();
        let none = lines.is_empty();
        Some(
            deferred(
                anchored()
                    .position(p.place + point(px(0.), px(4.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(
                        div()
                            .key_context("Picker")
                            .occlude()
                            .w(px(340.))
                            .bg(look.raised)
                            .border_1()
                            .border_color(look.outline)
                            .rounded(px(6.))
                            .shadow_lg()
                            .text_size(px(12.))
                            .text_color(look.text)
                            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                                cx.stop_propagation();
                                this.move_pick(-1, cx);
                            }))
                            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                                cx.stop_propagation();
                                this.move_pick(1, cx);
                            }))
                            .child(
                                div()
                                    .p_1()
                                    .child(Input::new(&p.typed).small().aria_label(t("pick.type"))),
                            )
                            .child(
                                div()
                                    .id("picks")
                                    .role(gpui_kit::Role::List)
                                    .max_h(px(260.))
                                    .overflow_y_scroll()
                                    .pb_1()
                                    .children(lines)
                                    .when(none, |d| {
                                        d.child(
                                            div()
                                                .px_2()
                                                .text_color(look.text3)
                                                .child(t("pick.nothing")),
                                        )
                                    }),
                            ),
                    ),
            )
            .with_priority(2),
        )
    }
}
