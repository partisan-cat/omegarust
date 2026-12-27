// SPDX-License-Identifier: GPL-3.0-or-later
//! The box that changes the inside of a tag in the translation: the address of a link, `%s` into `%1$s`.

use std::ops::Range;

use gpui_kit::{
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{Tag, TagKind, Text, formats::Format};

use crate::{
    editor::{Editor, Side},
    faces::view,
    tags,
    texts::{t, tw},
};

pub struct TagBox {
    /// Which tag of the translation.
    tag: usize,
    /// As it is now, and as it is in the source, if that has one like it.
    now: Tag,
    own: Option<Tag>,
    format: Format,
    code: Entity<InputState>,
    /// Why it cannot be so.
    wrong: Option<String>,
    place: Point<Pixels>,
    _subscription: Subscription,
}

/// The tag that is meant: the one at the caret (for the end of a pair, its beginning), or else the next one that can
/// be changed, or the last. `ranges` are the places of the tags in the box.
fn meant(
    text: &Text,
    ranges: &[Option<Range<usize>>],
    chosen: &Range<usize>,
    can: impl Fn(&Tag) -> bool,
) -> Option<usize> {
    let tags = text.tags();
    let ok = |i: &usize| tags.get(*i).is_some_and(&can);
    let start_of = |i: usize| {
        let tag = tags.get(i).filter(|t| t.kind == TagKind::Close)?;
        let mut all = tags.iter();
        all.position(|t| t.kind == TagKind::Open && t.number == tag.number)
    };
    let shown = || {
        let all = ranges.iter().enumerate();
        all.filter_map(|(i, r)| Some((i, r.as_ref()?)))
    };
    let here = shown()
        .filter(|(_, r)| r.start <= chosen.end && chosen.start <= r.end)
        .map(|(i, _)| start_of(i).unwrap_or(i));
    here.clone()
        .find(ok)
        .or_else(|| {
            let mut after = shown().filter(|(_, r)| r.start >= chosen.end);
            after.find(|(i, _)| ok(i)).map(|(i, _)| i)
        })
        .or_else(|| shown().map(|(i, _)| i).filter(ok).last())
}

impl Editor {
    pub fn open_tag_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let show = self.settings.show();
        let Some(o) = &self.open else {
            return;
        };
        if let Some(why) = o.work.why_not(o.active) {
            return self.say_bad(why.to_string(), cx);
        }
        let (Some(s), Some(format)) = (o.work.get(o.active), o.work.format(o.active)) else {
            return;
        };
        let text = s.target().cloned().unwrap_or_default();
        if text.tags().is_empty() {
            return self.say(t("inside.none"), cx);
        }
        let seen = view(&text, &s.source, show);
        let places = seen.places.iter().zip(text.tags());
        let ranges: Vec<Option<Range<usize>>> = places
            .map(|(at, tag)| at.map(|at| at..at + tags::name(tag).len()))
            .collect();
        let box_ = self.target.read(cx);
        let caret = box_.selected_range();
        let Some(tag) = meant(&text, &ranges, &caret, |t| format.can_change(t)) else {
            return self.say(t("inside.fixed"), cx);
        };
        let place = ranges.get(tag).cloned().flatten();
        let place = place.and_then(|r| box_.range_to_bounds(&r));
        let place = place.unwrap_or_else(|| box_.input_bounds()).bottom_left();
        let now = text.tags()[tag].clone();
        let mut source = s.source.tags().iter();
        let own = source.find(|t| t.kind == now.kind && t.number == now.number);
        let own = own.cloned();
        let code = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            s.set_value(now.code.clone(), window, cx);
            s
        });
        let subscription =
            cx.subscribe_in(
                &code,
                window,
                |this, _, e: &InputEvent, window, cx| match e {
                    InputEvent::Change => {
                        if let Some(b) = &mut this.tag_box {
                            b.wrong = None;
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.change_tag(window, cx),
                    _ => {}
                },
            );
        code.update(cx, |s, cx| s.focus(window, cx));
        self.tag_box = Some(TagBox {
            tag,
            now,
            own,
            format,
            code,
            wrong: None,
            place,
            _subscription: subscription,
        });
        cx.notify();
    }

    pub fn close_tag_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tag_box = None;
        self.target.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    /// Puts what is in the box in the tag.
    fn change_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &mut self.tag_box else {
            return;
        };
        let new = b.code.read(cx).value().to_string();
        let new = match b.format.changed_tag(&b.now, &new) {
            Ok(new) => new,
            Err(e) => {
                b.wrong = Some(e.to_string());
                return cx.notify();
            }
        };
        let (tag, now) = (b.tag, b.now.clone());
        let Some(o) = &mut self.open else {
            return;
        };
        let row = o.active;
        let text = o.work.get(row).and_then(|s| s.target()).cloned();
        // it is still the same text: the box took the keyboard
        let text = text.filter(|t| t.tags().get(tag) == Some(&now));
        self.tag_box = None;
        if let Some(text) = text.filter(|_| new != now.code) {
            let caret = self.target.read(cx).cursor();
            let done = o.work.keep_draft(row, &text.with_code(tag, &new));
            o.progress = o.work.progress();
            if self.tell(done, cx).is_some() {
                let show = self.settings.show();
                if let Some(o) = &self.open {
                    o.measure(show, self.settings.changes);
                }
                self.open_row(row, Side::Target, Some((caret, true)), window, cx);
            }
        }
        self.target.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub fn tag_popup(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let look = self.look;
        let b = self.tag_box.as_ref()?;
        let own = b.own.as_ref().map(|t| t.code.clone());
        let other = own
            .clone()
            .filter(|own| *own != b.code.read(cx).value().as_ref());
        Some(
            deferred(
                anchored()
                    .position(b.place + point(px(0.), px(4.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(
                        div()
                            .id("tag-box")
                            .key_context("TagBox")
                            .role(gpui_kit::Role::Dialog)
                            .aria_label(t("command.edit_tag"))
                            .occlude()
                            .w(px(480.))
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .bg(look.raised)
                            .border_1()
                            .border_color(look.outline)
                            .rounded(px(6.))
                            .shadow_lg()
                            .text_size(px(12.))
                            .text_color(look.text)
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(t("command.edit_tag")),
                            )
                            .child(Input::new(&b.code).small().aria_label(t("inside.code")))
                            .children(b.wrong.clone().map(|why| {
                                div()
                                    .id("tag-wrong")
                                    .role(gpui_kit::Role::Status)
                                    .aria_label(why.clone())
                                    .text_color(look.error_text)
                                    .child(why)
                            }))
                            .when_some(own, |d, own| {
                                d.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(look.text2)
                                        .child(tw("inside.source", &[&own])),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        Button::new("tag-change")
                                            .small()
                                            .primary()
                                            .label(t("inside.change"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.change_tag(window, cx);
                                            })),
                                    )
                                    .when_some(other, |d, own| {
                                        d.child(
                                            Button::new("tag-own")
                                                .small()
                                                .label(t("inside.own"))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        if let Some(b) = &this.tag_box {
                                                            b.code.update(cx, |s, cx| {
                                                                s.set_value(
                                                                    own.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                                s.focus(window, cx);
                                                            });
                                                        }
                                                        cx.notify();
                                                    },
                                                )),
                                        )
                                    })
                                    .child(
                                        Button::new("tag-leave")
                                            .small()
                                            .ghost()
                                            .label(t("inside.leave"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.close_tag_box(window, cx);
                                            })),
                                    ),
                            ),
                    ),
            )
            .with_priority(2),
        )
    }
}

#[cfg(test)]
mod tests {
    // not the toolkit's macro of that name
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn the_tag_at_the_caret_or_the_next_one() {
        let mut text = Text::default();
        text.push_numbered(TagKind::Open, "<a>", 1);
        text.push_str("one");
        text.push_numbered(TagKind::Close, "</a>", 1);
        text.push_str(" two ");
        text.push_numbered(TagKind::Alone, "<br>", 2);
        text.push_numbered(TagKind::Literal, "%s", 3);
        // <g1>one</g1> two <x2/>%s
        let ranges = [Some(0..4), Some(7..12), Some(17..22), Some(22..24)];
        let can = |t: &Tag| t.kind != TagKind::Close && t.code != "<br>";
        let at = |range: Range<usize>| meant(&text, &ranges, &range, can);
        assert_eq!(at(0..0), Some(0));
        assert_eq!(at(5..5), Some(3), "the next one that can be changed");
        assert_eq!(at(12..12), Some(0), "the beginning of the pair");
        assert_eq!(at(22..22), Some(3));
        let first = |t: &Tag| t.kind == TagKind::Open;
        assert_eq!(
            meant(&text, &ranges, &(24..24), first),
            Some(0),
            "or the last"
        );
        assert_eq!(meant(&text, &ranges, &(0..0), |_| false), None);
    }
}
