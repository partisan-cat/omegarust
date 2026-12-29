// SPDX-License-Identifier: GPL-3.0-or-later
//! Documents cut into slices: the page where that is done, and opening one of them.

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
        radio::{Radio, RadioGroup},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Language,
    project::{
        DocumentId, Segment,
        slices::{Measure, Slice, Slicing},
    },
    wire::Inventory,
    workflow::Step,
};

use crate::{
    editor::{Editor, Page},
    texts::{language, t, tw},
};

const MEASURES: [(Measure, &str); 3] = [
    (Measure::Words, "slices.words"),
    (Measure::Segments, "slices.segments"),
    (Measure::Characters, "slices.characters"),
];

/// The boxes of a slice.
struct Boxes {
    first: Entity<InputState>,
    person: Entity<InputState>,
    _typed: [Subscription; 2],
}

/// A document that is being cut.
pub struct SlicePage {
    document: usize,
    id: DocumentId,
    name: String,
    language: Language,
    slicing: Slicing,
    /// As it is kept.
    kept: Slicing,
    by: Measure,
    parts: Entity<InputState>,
    boxes: Vec<Boxes>,
    /// Of each segment: whether it is translated, and confirmed by the role that works.
    done: Vec<(bool, bool)>,
}

/// What a slice is called where there is little room: "story.docx [2/4]".
pub fn slice_label(document: &str, name: &str, all: usize) -> String {
    format!("{document} [{name}/{all}]")
}

impl Editor {
    // ------------------------------------------------------------------ opening one

    /// Opens a document, or a slice of it.
    pub fn show_part(
        &mut self,
        document: usize,
        slice: Option<String>,
        to: Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let there = self
            .open
            .as_ref()
            .is_some_and(|o| document == o.work.document_index() && *o.work.language() == to);
        // a slice is a part of a document that is open
        if !there || slice.is_none() {
            self.show_document(document, to, window, cx);
        } else {
            self.save_typed(cx);
            self.look_up(cx);
        }
        let Some(name) = slice else {
            return;
        };
        self.busy = None;
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.show_slice(document, &name);
        if self.tell(done, cx).is_none() {
            return;
        }
        self.page = Page::Grid;
        if let Some(o) = &mut self.open {
            o.matches.other_rows();
        }
        let next = self.open.as_ref().and_then(|o| {
            let last = o.work.len().checked_sub(1)?;
            o.work.next_unconfirmed(last)
        });
        self.rows_changed(Some(next.unwrap_or_default()), window, cx);
        if !self.filter.is_empty() {
            self.apply_filter(window, cx);
        }
        self.rate_rows(cx);
        cx.notify();
    }

    // ------------------------------------------------------------------ the page

    /// The page where the open document is cut, or another one.
    pub fn cut_document(
        &mut self,
        document: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.link.is_some() {
            let then = move |this: &mut Self,
                             all: Inventory,
                             window: &mut Window,
                             cx: &mut Context<Self>| {
                this.cut_this(document, Some(all.slices), window, cx);
            };
            return self.with_inventory(then, window, cx);
        }
        self.cut_this(document, None, window, cx);
    }

    /// `there`: the slices of all documents, if a server has them.
    fn cut_this(
        &mut self,
        document: Option<usize>,
        there: Option<Vec<(DocumentId, Vec<Slice>)>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_typed(cx);
        let Some(o) = &self.open else {
            return;
        };
        let document = document.unwrap_or_else(|| o.work.document_index());
        let Some(d) = o.work.documents().get(document) else {
            return;
        };
        let (id, name) = (d.id, d.name.clone());
        let slicing = match there {
            Some(all) => {
                let own = all.into_iter().find(|(d, _)| *d == id);
                let own = own.map(|(_, slices)| slices).unwrap_or_default();
                o.work.slicing_by(id, own)
            }
            None => o.work.slicing(id),
        };
        let read = slicing.and_then(|s| Ok((s, o.work.segments_of(id)?)));
        let to = o.work.language().clone();
        let step = match o.work.role {
            omegaq_core::workflow::Role::Works(step) => step,
            omegaq_core::workflow::Role::Lqa => Step::Translator,
        };
        let Some((slicing, segments)) = self.tell(read, cx) else {
            return;
        };
        let done = |s: &Segment| (s.translation.is_some(), s.confirmations().has(step));
        let parts = slicing.parts.len().max(2).to_string();
        let parts = cx.new(|cx| InputState::new(window, cx).default_value(parts));
        self.enter_page(Page::Slices, window, cx);
        self.slicing = Some(SlicePage {
            document,
            id,
            name,
            language: to,
            kept: slicing.clone(),
            slicing,
            by: Measure::Words,
            parts,
            boxes: Vec::new(),
            done: segments.iter().map(done).collect(),
        });
        self.slice_boxes(window, cx);
        cx.notify();
    }

    /// New boxes for the slices as they are now.
    fn slice_boxes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.slicing else {
            return;
        };
        let code = page.language.code().to_owned();
        let of: Vec<(String, String)> = (page.slicing.parts.iter().enumerate())
            .map(|(i, p)| {
                let person = p.people.get(&code).cloned().unwrap_or_default();
                (page.slicing.numbers(i).0.to_string(), person)
            })
            .collect();
        let boxes = of.into_iter().enumerate().map(|(i, (first, person))| {
            let first = cx.new(|cx| InputState::new(window, cx).default_value(first));
            let person = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(t("slices.nobody"))
                    .default_value(person)
            });
            let typed = [
                cx.subscribe_in(
                    &first,
                    window,
                    move |this, _, e: &InputEvent, window, cx| {
                        if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                            this.move_slice(i, window, cx);
                        }
                    },
                ),
                cx.subscribe(&person, move |this, state, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::Change) {
                        let name = state.read(cx).value().trim().to_owned();
                        this.give_slice(i, &name);
                        cx.notify();
                    }
                }),
            ];
            Boxes {
                first,
                person,
                _typed: typed,
            }
        });
        let boxes = boxes.collect();
        if let Some(page) = &mut self.slicing {
            page.boxes = boxes;
        }
    }

    fn give_slice(&mut self, slice: usize, person: &str) {
        let Some(page) = &mut self.slicing else {
            return;
        };
        let code = page.language.code().to_owned();
        if let Some(part) = page.slicing.parts.get_mut(slice) {
            if person.is_empty() {
                part.people.remove(&code);
            } else {
                part.people.insert(code, person.to_owned());
            }
        }
    }

    /// A slice begins where its box says.
    fn move_slice(&mut self, slice: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.slicing else {
            return;
        };
        let Some(boxes) = page.boxes.get(slice) else {
            return;
        };
        let typed = boxes.first.read(cx).value().trim().to_owned();
        let now = page.slicing.numbers(slice).0.to_string();
        if typed == now {
            return;
        }
        let number = typed.parse().unwrap_or(0);
        let done = page.slicing.begin_at(slice, number);
        self.tell(done, cx);
        self.slice_boxes(window, cx);
        cx.notify();
    }

    fn change_slicing(
        &mut self,
        change: impl FnOnce(&mut Slicing, Measure),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(page) = &mut self.slicing {
            change(&mut page.slicing, page.by);
        }
        self.slice_boxes(window, cx);
        cx.notify();
    }

    fn cut_equal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.slicing else {
            return;
        };
        let parts: usize = page.parts.read(cx).value().trim().parse().unwrap_or(0);
        if parts < 1 {
            return self.say_bad(t("slices.how_many"), cx);
        }
        self.change_slicing(|s, by| s.cut(parts, by), window, cx);
    }

    /// Keeps the slices; with `whole`, the document is in one piece again.
    fn keep_slicing(&mut self, whole: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.slicing else {
            return;
        };
        if whole {
            page.slicing.cut(1, page.by);
        }
        let (id, slicing, name) = (page.id, page.slicing.clone(), page.name.clone());
        if self.link.is_some() {
            let kept = slicing.clone();
            let then = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.slicing_kept(kept, &name, window, cx);
            };
            return self.slice_there(id, &slicing, then, window, cx);
        }
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.set_slicing(id, &slicing);
        if self.tell(done, cx).is_none() {
            return;
        }
        // an open slice may have other segments now
        self.rows_changed(Some(0), window, cx);
        self.slicing_kept(slicing, &name, window, cx);
    }

    fn slicing_kept(
        &mut self,
        slicing: Slicing,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let n = slicing.parts.len();
        if let Some(page) = &mut self.slicing {
            page.kept = slicing;
        }
        self.slice_boxes(window, cx);
        self.page = Page::Slices;
        // and not in the box of a segment that is not in sight
        self.focus.focus(window, cx);
        self.say(
            if n > 1 {
                tw("slices.saved", &[&name, &n])
            } else {
                tw("slices.whole_again", &[&name])
            },
            cx,
        );
        cx.notify();
    }

    pub fn slices_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &self.slicing else {
            return div().into_any_element();
        };
        let look = self.look;
        let mut out: Vec<AnyElement> = Vec::new();
        let by = page.by;
        let this = cx.entity().downgrade();
        out.push(
            div()
                .pt_3()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(
                    div().w(px(70.)).child(
                        Input::new(&page.parts)
                            .small()
                            .aria_label(t("slices.how_many")),
                    ),
                )
                .child(t("slices.equal_in"))
                .child(
                    div().flex_none().child(
                        RadioGroup::horizontal("slices-by")
                            .children(MEASURES.map(|(_, key)| Radio::new(key).label(t(key))))
                            .selected_index(MEASURES.iter().position(|(m, _)| *m == by))
                            .on_change(move |i, _, cx| {
                                let by = MEASURES.get(*i).map(|(m, _)| *m).unwrap_or_default();
                                this.update(cx, |this, cx| {
                                    if let Some(page) = &mut this.slicing {
                                        page.by = by;
                                    }
                                    cx.notify();
                                })
                                .ok();
                            }),
                    ),
                )
                .child(
                    Button::new("slices-cut")
                        .small()
                        .label(t("slices.cut"))
                        .on_click(cx.listener(|this, _, window, cx| this.cut_equal(window, cx))),
                )
                .into_any_element(),
        );
        out.push(self.slice_heads(page));
        for i in 0..page.slicing.parts.len() {
            out.push(self.slice_line(page, i, cx));
        }
        if self.link.is_some() {
            out.push(self.hint(t("slices.there")).pt_2().into_any_element());
        }
        let changed = page.slicing != page.kept;
        out.push(
            div()
                .pt_4()
                .flex()
                .gap_2()
                .items_center()
                .child(
                    Button::new("slices-keep")
                        .primary()
                        .label(t("slices.keep"))
                        .disabled(!changed)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.keep_slicing(false, window, cx);
                        })),
                )
                .when(page.kept.parts.len() > 1, |d| {
                    d.child(
                        Button::new("slices-whole")
                            .label(t("slices.whole"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.keep_slicing(true, window, cx);
                            })),
                    )
                })
                .when(changed, |d| {
                    d.child(div().text_color(look.warning).child(t("slices.not_kept")))
                })
                .into_any_element(),
        );
        self.framed_page(tw("slices.title", &[&page.name]), t("slices.help"), out, cx)
            .into_any_element()
    }

    fn slice_heads(&self, page: &SlicePage) -> AnyElement {
        let look = self.look;
        let head = |text: String| div().w(px(78.)).flex_none().text_right().child(text);
        div()
            .pt_4()
            .pb_1()
            .flex()
            .gap_2()
            .text_size(px(11.))
            .text_color(look.text3)
            .border_b_1()
            .border_color(look.border)
            .child(div().w(px(24.)).flex_none())
            .child(div().w(px(150.)).flex_none().child(t("slices.from_to")))
            .child(head(t("slices.segments")))
            .child(head(t("slices.words")))
            .child(head(t("slices.done")))
            .child(
                div()
                    .flex_1()
                    .pl_3()
                    // there it is said in the team who gets which slice
                    .when(self.link.is_none(), |d| {
                        d.child(tw("slices.person", &[&language(page.language.code())]))
                    }),
            )
            .into_any_element()
    }

    fn slice_line(&self, page: &SlicePage, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let part = &page.slicing.parts[i];
        let (first, last) = page.slicing.numbers(i);
        let length = page.slicing.length(i);
        let share = page.slicing.share(i, page.by);
        let of = page
            .done
            .get(first.saturating_sub(1)..last)
            .unwrap_or_default();
        let confirmed = of.iter().filter(|(_, c)| *c).count();
        let done = confirmed * 100 / of.len().max(1);
        let cell = |text: String| div().w(px(78.)).flex_none().text_right().child(text);
        let last_one = i + 1 == page.slicing.parts.len();
        let one = page.slicing.parts.len() == 1;
        let boxes = page.boxes.get(i);
        let (document, name) = (page.document, part.name.clone());
        let to = page.language.clone();
        let changed = page.slicing != page.kept;
        div()
            .py(px(5.))
            .border_b_1()
            .border_color(look.border)
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w(px(24.))
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(part.name.clone()),
            )
            .child(
                div()
                    .w(px(150.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(match boxes {
                        Some(b) if i > 0 => div()
                            .w(px(72.))
                            .child(Input::new(&b.first).small().aria_label(t("slices.begins")))
                            .into_any_element(),
                        _ => div()
                            .w(px(72.))
                            .pl_2()
                            .child(first.to_string())
                            .into_any_element(),
                    })
                    .child(tw("slices.to", &[&last])),
            )
            .child(cell(length.segments.to_string()))
            .child(cell(tw("slices.share", &[&length.words, &share])))
            .child(cell(tw("project.percent", &[&done])))
            .child(div().flex_1().min_w_0().pl_3().children(
                boxes.filter(|_| self.link.is_none()).map(|b| {
                    Input::new(&b.person)
                        .small()
                        .aria_label(tw("slices.person", &[&language(page.language.code())]))
                }),
            ))
            .child(
                Button::new(("slice-split", i))
                    .xsmall()
                    .ghost()
                    .label(t("slices.split"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.change_slicing(|s, by| s.split(i, 2, by), window, cx);
                    })),
            )
            .child(
                Button::new(("slice-join", i))
                    .xsmall()
                    .ghost()
                    .label(t("slices.join"))
                    .disabled(last_one)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.change_slicing(|s, _| s.join(i), window, cx);
                    })),
            )
            .when(self.link.is_none(), |d| {
                d.child(
                    Button::new(("slice-open", i))
                        .xsmall()
                        .label(t("slices.open"))
                        .disabled(changed || one)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.slicing = None;
                            this.show_part(document, Some(name.clone()), to.clone(), window, cx);
                        })),
                )
            })
            .into_any_element()
    }
}
