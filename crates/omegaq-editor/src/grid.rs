// SPDX-License-Identifier: GPL-3.0-or-later
//! The page with the segments: source and translation side by side.

use std::time::Instant;

use gpui_kit::{
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Copy, Cut, InlineTokenContext, Input, Paste, Textarea, TextareaState},
        menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
        scroll::{Scrollbar, ScrollbarMode},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Face, TagKind, TagProblem, Text, Turn,
    limits::Measured,
    project::Segment,
    qa::Severity,
    workflow::{Role as Works, Step},
};

use crate::{
    changes::{dress, seen as seen_changes},
    commands::{Command, Do},
    editor::{Editor, Side},
    faces::{style, view},
    heights::{Measures, WholeList, time_for},
    layout::Dock,
    limits::width_note,
    look::Look,
    matches::rate_colour,
    side::form_label,
    slices::slice_label,
    tags,
    texts::{language, t, tw},
};

/// The space the toolkit's text box leaves around its text.
const SPACE_X: f32 = 10.;
const SPACE_Y: f32 = 8.;
/// The least that the column of the numbers has.
const GUTTER: f32 = 76.;
/// The column of the match rates; the scroll bar is over its end.
const RATE: f32 = 60.;

/// The commands of the right-click menu, in groups.
const MENU: [&[Command]; 4] = [
    &[Command::Confirm, Command::TakeBack, Command::DiscardDraft],
    &[
        Command::CopySource,
        Command::Clear,
        Command::NextTag,
        Command::EditTag,
    ],
    &[Command::Join, Command::Split],
    &[Command::Lock],
];

/// A row's texts and state, taken out of the project to draw it.
struct Row {
    ix: usize,
    /// Its number in the document or view.
    number: usize,
    open: bool,
    source: Text,
    target: Text,
    /// It has a translation, if only a draft.
    begun: bool,
    draft: bool,
    locked: bool,
    done: [bool; 3],
    limit: Option<u32>,
    /// What it takes in its box, if it has one.
    width: Option<Measured>,
    starts: bool,
    header: bool,
    id: i64,
    /// What QA found and nobody ignored.
    mark: Option<(Severity, String)>,
}

impl Row {
    fn new(s: &Segment, ix: usize, open: bool, typed: Option<&Text>) -> Self {
        let target = typed.or(s.target()).cloned().unwrap_or_default();
        Self {
            ix,
            number: ix + 1,
            open,
            source: s.source.clone(),
            begun: typed.is_some() || s.target().is_some(),
            draft: typed.map_or(s.draft.is_some(), |t| s.translation.as_ref() != Some(t)),
            target,
            locked: s.locked,
            done: s.confirmed.each_ref().map(Option::is_some),
            limit: s.max_length,
            width: None,
            starts: s.starts,
            header: s.header,
            id: s.id,
            mark: None,
        }
    }

    fn state(&self) -> String {
        let key = if self.draft {
            "state.draft"
        } else if self.done[2] {
            "state.reviewer2"
        } else if self.done[1] {
            "state.reviewer1"
        } else if self.done[0] {
            "state.translator"
        } else if self.begun {
            "state.translated"
        } else {
            "state.empty"
        };
        let state = t(key);
        if self.locked {
            format!("{state}, {}", t("state.locked"))
        } else {
            state
        }
    }
}

impl Editor {
    pub fn grid_page(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.picture += 1;
        // boxes of rows out of sight for some pictures go
        let keep = self.picture.saturating_sub(30);
        if let Some(o) = &mut self.open {
            o.closed.retain(|_, (used, _)| *used >= keep);
        }
        let look = self.look;
        let ribbon = self.ribbon(cx);
        let bar = self.bar(cx);
        let side = self.dock(Dock::Side, cx);
        let bottom = self.dock(Dock::Bottom, cx);
        let status = self.status(cx);
        let quality = self.quality_panel(cx);
        let replacer = self.replace_panel(cx);
        let filter = self.filter_bar(cx);
        let rows = self.open.as_ref().map_or(0, |o| o.work.len());
        let nothing = rows == 0 && !self.filter.is_empty();
        let go_to = self.go_to.clone();
        let whole = self.open.as_ref().map(|o| WholeList {
            list: o.list.clone(),
            heights: o.heights.clone(),
        });
        let head = |text: String| {
            div()
                .flex_1()
                .min_w_0()
                .px_2()
                .border_l_1()
                .border_color(look.border)
                .child(text)
        };
        let (from, to) = self.open.as_ref().map_or_else(Default::default, |o| {
            (
                language(o.work.source_language().code()),
                language(o.work.language().code()),
            )
        });
        let grid = div()
            .key_context("Grid")
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(look.editor)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .py_1()
                    .bg(look.panel)
                    .border_b_1()
                    .border_color(look.border)
                    .text_color(look.text2)
                    .child(div().w(px(self.gutter_width())).flex_none())
                    .child(head(from))
                    .child(head(to))
                    .when(self.settings.match_column, |d| {
                        d.child(
                            div()
                                .w(px(RATE))
                                .flex_none()
                                .pl_2()
                                .border_l_1()
                                .border_color(look.border)
                                .child(t("grid.match")),
                        )
                    }),
            )
            .when_some(whole, |d, whole| {
                let rows = cx.processor(Self::row);
                let measure = cx.processor(Self::measure_rows);
                d.child(
                    div()
                        .id("grid")
                        .role(gpui_kit::Role::Table)
                        .aria_label(t("grid.name"))
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(list(whole.list.clone(), rows).size_full())
                        // between the list and its bar: here the rows in sight are laid out, and the bar is not
                        .child(
                            canvas(
                                move |bounds, window, cx| measure(bounds.size.width, window, cx),
                                |_, (), _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .right_0()
                                .bottom_0()
                                .w(px(14.))
                                .child(Scrollbar::vertical(&whole).mode(ScrollbarMode::Always)),
                        )
                        .context_menu({
                            let this = cx.entity().downgrade();
                            move |menu, _, cx| {
                                let menu = match this.upgrade() {
                                    Some(e) => {
                                        e.update(cx, |this, cx| this.spelling_menu(menu, cx))
                                    }
                                    None => menu,
                                };
                                let mut menu = menu
                                    .menu(t("edit.cut"), Box::new(Cut))
                                    .menu(t("edit.copy"), Box::new(Copy))
                                    .menu(t("edit.paste"), Box::new(Paste));
                                for group in &MENU {
                                    menu = menu.separator();
                                    for &command in *group {
                                        menu = menu.menu(command.label(), Box::new(Do(command)));
                                    }
                                }
                                menu
                            }
                        }),
                )
            })
            .when(nothing, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(60.))
                        .left_0()
                        .w_full()
                        .text_center()
                        .text_color(look.text2)
                        .child(t("filter.nothing")),
                )
            })
            .when_some(go_to, |d, state| {
                d.child(
                    div()
                        .absolute()
                        .top(px(150.))
                        .left(px(90.))
                        .w(px(220.))
                        .p_2()
                        .bg(look.raised)
                        .border_1()
                        .border_color(look.border)
                        .rounded(px(6.))
                        .child(Input::new(&state).small().aria_label(t("command.go_to"))),
                )
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(ribbon)
            .child(bar)
            .children(filter)
            .child(div().flex_1().min_h_0().flex().child(grid).children(side))
            .children(bottom)
            .children(quality)
            .children(replacer)
            .child(status)
    }

    /// The document, the languages and the role: what is being worked on.
    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = self.look;
        let this = cx.entity().downgrade();
        let Some(o) = &self.open else {
            return div();
        };
        let pick = |id: &'static str, icon: &'static str, label: String, tip: &str| {
            Button::new(id)
                .ghost()
                .small()
                .icon(Icon::empty().path(format!("icons/{icon}.svg")))
                .label(label.clone())
                .accessibility_label(format!("{tip}: {label}"))
                .dropdown_caret(true)
        };
        let view = o.work.view().map(|v| v.id);
        let slice = o.work.slice().map(|(s, n)| (s.name.clone(), n));
        let name = match (o.work.view(), o.work.document()) {
            (Some(view), _) => view.name.clone(),
            (None, document) => {
                let name = document.map(|d| d.name.clone()).unwrap_or_default();
                match &slice {
                    Some((slice, n)) => slice_label(&name, slice, *n),
                    None => name,
                }
            }
        };
        let views: Vec<(i64, String)> = {
            let all = o.work.views().iter();
            all.map(|v| (v.id, v.name.clone())).collect()
        };
        let icon = if view.is_some() {
            "layers"
        } else {
            "file-text"
        };
        let slice = slice.map(|(name, _)| name);
        let code = o.work.language().code();
        // each document, and its slices with who works on them
        let mut names: Vec<(usize, Option<String>, String)> = Vec::new();
        for (i, d) in o.work.documents().iter().enumerate() {
            names.push((i, None, d.name.clone()));
            let all = o.work.slices(d.id);
            names.extend(all.iter().map(|s| {
                let mut label = tw("slices.menu", &[&s.name, &all.len()]);
                if let Some(person) = s.people.get(code) {
                    label = format!("{label} · {person}");
                }
                (i, Some(s.name.clone()), format!("    {label}"))
            }));
        }
        let (at, now) = (o.work.document_index(), o.work.language().clone());
        let documents = pick("document", icon, name, &t("bar.document")).dropdown_menu({
            let (this, now) = (this.clone(), now.clone());
            move |mut menu: PopupMenu, _, _| {
                for (i, part, name) in names.clone() {
                    let (this, now) = (this.clone(), now.clone());
                    let here = view.is_none() && i == at && part == slice;
                    menu = menu.item(PopupMenuItem::new(name).checked(here).on_click(
                        move |_, window, cx| {
                            this.update(cx, |this, cx| {
                                this.show_part(i, part.clone(), now.clone(), window, cx);
                            })
                            .ok();
                        },
                    ));
                }
                menu = menu.separator();
                for (id, name) in views.clone() {
                    let this = this.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name)
                            .icon(Icon::empty().path("icons/layers.svg"))
                            .checked(view == Some(id))
                            .on_click(move |_, window, cx| {
                                this.update(cx, |this, cx| this.show_view(id, window, cx))
                                    .ok();
                            }),
                    );
                }
                let new = Command::NewView;
                menu = menu.item(
                    PopupMenuItem::new(new.label())
                        .icon(Icon::empty().path(new.icon()))
                        .action(Box::new(Do(new))),
                );
                menu.scrollable(true).max_h(px(400.))
            }
        });
        let all = o.work.languages();
        let languages = pick(
            "language",
            "languages",
            language(now.code()),
            &t("bar.language"),
        )
        .dropdown_menu({
            let this = this.clone();
            move |mut menu: PopupMenu, _, _| {
                for l in &all {
                    let (this, l) = (this.clone(), l.clone());
                    menu = menu.item(
                        PopupMenuItem::new(language(l.code()))
                            .checked(l == now)
                            .on_click(move |_, window, cx| {
                                this.update(cx, |this, cx| {
                                    let slice = this.open.as_ref().and_then(|o| o.work.slice());
                                    let slice = slice.map(|(s, _)| s.name.clone());
                                    this.show_part(at, slice, l.clone(), window, cx);
                                })
                                .ok();
                            }),
                    );
                }
                menu
            }
        });
        let role = o.work.role;
        let here = o.work.document().map(|d| d.id);
        let may = |r: &Works| {
            let link = self.link.as_ref().zip(here);
            link.is_none_or(|(link, document)| *r == role || link.allows(document, *r))
        };
        let all = [
            Works::Works(Step::Translator),
            Works::Works(Step::Reviewer1),
            Works::Works(Step::Reviewer2),
            Works::Lqa,
        ];
        let all: Vec<Works> = all.into_iter().filter(may).collect();
        let roles = pick("role", "user", Self::role_name(role), &t("bar.role")).dropdown_menu(
            move |mut menu: PopupMenu, _, _| {
                for r in all.clone() {
                    let this = this.clone();
                    menu = menu.item(
                        PopupMenuItem::new(Self::role_name(r))
                            .checked(r == role)
                            .on_click(move |_, window, cx| {
                                this.update(cx, |this, cx| this.set_role(r, window, cx))
                                    .ok();
                            }),
                    );
                }
                menu
            },
        );
        let p = o.progress;
        let part = |n: usize| {
            // as many hundredths as there are, never 100 before the end
            (n * 100).checked_div(p.segments).unwrap_or_default()
        };
        let full = p.segments > 0 && p.confirmed == p.segments;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_2()
            .py(px(3.))
            .bg(look.panel)
            .border_b_1()
            .border_color(look.border)
            .child(documents)
            .child(languages)
            .child(roles)
            .children(self.link_state(cx))
            .children(self.near_names(cx))
            .child(div().flex_1())
            .child(
                div()
                    .text_color(if full { look.success } else { look.text2 })
                    .child(tw(
                        "bar.progress",
                        &[&part(p.confirmed), &p.confirmed, &p.segments],
                    )),
            )
            .child(
                div()
                    .w(px(120.))
                    .h(px(4.))
                    .rounded(px(2.))
                    .bg(look.border)
                    .child(
                        div()
                            .h_full()
                            .rounded(px(2.))
                            .w(relative(ratio(p.confirmed, p.segments)))
                            .bg(if full { look.success } else { look.text2 }),
                    ),
            )
    }

    fn status(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let look = self.look;
        let mut parts: Vec<String> = Vec::new();
        if let Some(o) = &self.open {
            if o.work.len() > 0 {
                let number = o.work.number(o.active);
                parts.push(match o.work.slice() {
                    Some((slice, n)) => {
                        let label = tw("slices.menu", &[&slice.name, &n]);
                        tw("status.slice", &[&number, &label, &o.work.total()])
                    }
                    None => tw("status.segment", &[&number, &o.work.total()]),
                });
            }
            if o.work.view().is_some()
                && let Some((document, number)) = o.work.home_of(o.active)
            {
                parts.push(tw("status.document", &[&document.name, &number]));
            }
            if o.chosen.len() > 1 {
                parts.push(tw("status.chosen", &[&o.chosen.len()]));
            }
            if o.progress.drafts > 0 {
                parts.push(tw("status.drafts", &[&o.progress.drafts]));
            }
            if o.typed.is_some() {
                parts.push(t("status.typing"));
            }
            if let Some(s) = o.work.get(o.active) {
                parts.extend(self.near(s.id).map(Self::near_words));
            }
            if let Some(why) = o.work.why_not(o.active) {
                parts.push(why.to_string());
            }
        }
        div()
            .flex()
            .flex_none()
            .gap_4()
            .px_2()
            .py_1()
            .bg(look.app)
            .border_t_1()
            .border_color(look.border)
            .text_size(px(11.))
            .text_color(look.text3)
            .children(parts)
            .children(self.queries_status(cx))
            .children(self.versions_status(cx))
            .children(self.actions_status(cx))
            .child(div().flex_1())
            .child(
                div()
                    .id("person")
                    .cursor_pointer()
                    .child(self.person_here())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.run(Command::Settings, window, cx);
                    })),
            )
    }

    fn row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let Some(o) = &self.open else {
            return div().into_any_element();
        };
        let open = ix == o.active;
        let chosen = o.chosen.len() > 1 && o.chosen.contains(&ix);
        let typed = o.typed.as_ref().filter(|_| open);
        let Some(s) = o.work.get(ix) else {
            return div().into_any_element();
        };
        let mut row = Row::new(s, ix, open, typed);
        row.number = o.work.number(ix);
        let total = o.work.total();
        row.mark = self.mark_of(s.id, typed.or(s.target()));
        let measurer = o.measurer.as_ref();
        row.width = measurer.and_then(|m| m.measure(&row.target, &s.room));
        let last_step = o.last_step;
        let (language, from) = (o.work.language().clone(), o.work.source_language().clone());
        let here = |side| open && o.side == side;
        let (at_source, at_target) = (here(Side::Source), here(Side::Target));
        let writable = o.work.why_not(ix).is_none();
        let fixing = o.fixing;
        let rate = o.matches.rates.get(&row.id).copied().unwrap_or(0);

        let state = row.state();
        let mut label = tw("grid.row", &[&row.number, &total, &state]);
        for near in self.near(row.id) {
            label = [label, Self::near_words(near)].join(". ");
        }
        let form = form_label(s, &language);
        let gutter = self.gutter(&row, last_step, chosen, cx);
        let check = if row.target.is_empty() {
            omegaq_core::TagCheck::default()
        } else {
            row.target.check_tags_in(&row.source, o.work.has_faces(ix))
        };
        let cell = || {
            div()
                .flex_1()
                .min_w_0()
                .relative()
                .border_l_1()
                .border_color(look.border)
                .px_2()
                .py(px(5.))
        };
        let source_name = tw("grid.source", &[&row.number]);
        let target_name = tw("grid.target", &[&row.number, &state]);
        let rtl = (
            tags::right_to_left(&row.source, &from),
            tags::right_to_left(&row.target, &language),
        );
        let (source, target) = if open {
            (
                self.text_box(&self.source, &row, Side::Source, rtl.0, &[], source_name)
                    .readonly(!fixing),
                self.text_box(
                    &self.target,
                    &row,
                    Side::Target,
                    rtl.1,
                    &check.wrong,
                    target_name,
                )
                .readonly(!writable),
            )
        } else {
            let source = self.closed_box(&row, Side::Source, window, cx);
            let target = self.closed_box(&row, Side::Target, window, cx);
            (
                self.text_box(&source, &row, Side::Source, rtl.0, &[], source_name)
                    .readonly(true),
                self.text_box(
                    &target,
                    &row,
                    Side::Target,
                    rtl.1,
                    &check.wrong,
                    target_name,
                )
                .readonly(true),
            )
        };
        let (source, target) = if open {
            (framed(source), framed(target))
        } else {
            (
                self.press(framed(source), &row, Side::Source, cx),
                self.press(framed(target), &row, Side::Target, cx),
            )
        };
        let foot = self.foot(&row, &check, rtl.1, writable, cx);
        let beside = |side| {
            cx.listener(move |this: &mut Self, e: &MouseDownEvent, window, cx| {
                this.press_beside(ix, side, e.modifiers, window, cx);
            })
        };
        let (beside_source, beside_target) = (beside(Side::Source), beside(Side::Target));
        let size = self.settings.text_size;
        // laid over the cell: a frame of its own would move the text
        let frame = |on: bool| {
            on.then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .border_1()
                    .border_color(look.accent)
            })
        };
        let bar = |left: f32, colour: Rgba| {
            div()
                .absolute()
                .left(px(left))
                .top_0()
                .bottom_0()
                .w(px(3.))
                .bg(colour)
        };
        div()
            .id(("row", ix))
            .role(gpui_kit::Role::Row)
            .aria_label(label)
            .relative()
            .flex()
            .w_full()
            .min_h(px(30.))
            .border_b_1()
            .border_color(look.border)
            .bg(if open || chosen {
                look.selected
            } else {
                look.editor
            })
            .when(!open && !chosen, |d| d.hover(|d| d.bg(look.raised)))
            .text_size(px(size))
            .line_height(px((size * 1.4).round()))
            .when(open, |d| d.child(bar(0., look.accent)))
            .when(row.draft, |d| {
                d.child(bar(4., look.warning).top(px(2.)).bottom(px(2.)))
            })
            .child(gutter)
            .child(
                cell()
                    .on_mouse_down(MouseButton::Left, beside_source)
                    .text_color(look.text2)
                    .children(form.map(|form| {
                        div()
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .text_color(look.accent)
                            .child(form)
                    }))
                    .child(source)
                    .children(frame(at_source)),
            )
            .child(
                cell()
                    .on_mouse_down(MouseButton::Left, beside_target)
                    .when(open, |d| {
                        d.on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, e: &MouseDownEvent, _, cx| {
                                this.note_misspelt(e.position, cx);
                            }),
                        )
                    })
                    .text_color(if row.locked { look.text2 } else { look.text })
                    .child(target)
                    .children(foot)
                    .children(frame(at_target)),
            )
            .when(self.settings.match_column, |d| {
                d.child(
                    div()
                        .w(px(RATE))
                        .flex_none()
                        .pl_2()
                        .pt(px(7.))
                        .border_l_1()
                        .border_color(look.border)
                        .text_size(px(11.))
                        .text_color(rate_colour(rate, look))
                        .when(rate > 0, |d| d.child(format!("{rate}%"))),
                )
            })
            .into_any_element()
    }

    /// Finds out how high the rows are that nobody has seen, as many as there is time for, so that the scroll bar is
    /// about the whole document.
    fn measure_rows(&mut self, width: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let letter = self.settings.text_size;
        let rate = if self.settings.match_column { RATE } else { 0. };
        let Some(o) = &self.open else {
            return;
        };
        let heights = o.heights.clone();
        heights.measures(Measures {
            width: width.into(),
            // each cell has 8 at both sides and a line; and a little less than there is, to be sure
            room: (f32::from(width) - self.gutter_width() - rate) / 2. - 17. - 4.,
            letter,
        });
        let mut seen = o.list.logical_scroll_top().item_ix;
        while let Some(bounds) = o.list.bounds_for_item(seen) {
            heights.learn(seen, bounds.size.height.into());
            seen += 1;
        }
        let begun = Instant::now();
        let typing = o.typed.as_ref().map(|_| o.typed_at);
        let time = time_for(heights.is_new(), typing);
        let space = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
        while let Some(ix) = heights.wanted() {
            if begun.elapsed() > time {
                window.request_animation_frame();
                return;
            }
            let id = self
                .open
                .as_ref()
                .and_then(|o| o.work.get(ix))
                .map(|s| s.id);
            let height = self
                .row(ix, window, cx)
                .layout_as_root(space, window, cx)
                .height;
            heights.answer(ix, height.into());
            // its boxes were only for this
            if let (Some(o), Some(id)) = (&mut self.open, id) {
                o.closed.remove(&(id, Side::Source));
                o.closed.remove(&(id, Side::Target));
            }
        }
    }

    /// The state, a QA mark, the mark of a query if there is a query sheet, and the number have to fit.
    fn gutter_width(&self) -> f32 {
        let Some(o) = &self.open else {
            return GUTTER;
        };
        let digits = o.work.total().max(1).ilog10() + 1;
        #[expect(clippy::cast_precision_loss, reason = "it has a few digits")]
        let number = digits as f32 * 7.5;
        let query = if o.queries.sheet.is_some() { 17. } else { 0. };
        let shot = if o.screens.has_some() { 16. } else { 0. };
        let lqa = if o.work.lqa_open().is_empty() {
            0.
        } else {
            16.
        };
        // always there in a project of a server, so that no text moves when somebody comes
        let near = if self.link.is_some() { 20. } else { 0. };
        (55. + query + shot + lqa + near + number).max(GUTTER)
    }

    /// The number and the state: the only place that shows them.
    fn gutter(
        &self,
        row: &Row,
        last_step: usize,
        chosen: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let look = self.look;
        let all = row.done.iter().take(last_step + 1).all(|d| *d) && !row.draft;
        let bars = [5., 8., 11.]
            .into_iter()
            .zip(row.done)
            .map(move |(h, done)| {
                div()
                    .w(px(3.))
                    .h(px(h))
                    .when(done, |d| d.bg(if all { look.success } else { look.text2 }))
                    .when(!done, |d| d.border_1().border_color(look.text3))
            });
        let (ix, open) = (row.ix, row.open);
        div()
            .id(("number", ix))
            .w(px(self.gutter_width()))
            .flex_none()
            .flex()
            .items_start()
            .justify_between()
            .pl(px(10.))
            .pr_2()
            .pt(px(7.))
            .cursor_pointer()
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(2.))
                    .h(px(15.))
                    .children(bars),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when_some(row.mark.clone(), |d, (severity, tip)| {
                        let (icon, colour) = match severity {
                            Severity::Error => ("circle-x", look.error),
                            Severity::Warning => ("triangle-alert", look.warning),
                        };
                        d.child(
                            div()
                                .id("mark")
                                .child(
                                    Icon::empty()
                                        .path(format!("icons/{icon}.svg"))
                                        .size(px(12.))
                                        .text_color(colour),
                                )
                                .tooltip(move |window, cx| {
                                    Tooltip::new(tip.clone()).build(window, cx)
                                }),
                        )
                    })
                    .children(self.near_mark(row.id))
                    .children(self.lqa_mark(row.id))
                    .children(self.query_mark(row.id))
                    .children(self.screenshot_mark(row.id))
                    .when(row.locked, |d| {
                        d.child(
                            Icon::empty()
                                .path("icons/lock.svg")
                                .size(px(11.))
                                .text_color(look.text2),
                        )
                    })
                    // a sentence that goes on in the paragraph of the one before
                    .when(!row.starts, |d| {
                        d.child(div().text_size(px(11.)).text_color(look.text3).child("↳"))
                    })
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(if open || chosen {
                                look.text
                            } else {
                                look.text3
                            })
                            .when(open, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .child((row.number).to_string()),
                    ),
            )
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.press_number(ix, e.modifiers(), window, cx);
            }))
    }

    /// A press on a number opens the row; with Ctrl it adds or takes out the row, with Shift all up to it.
    fn press_number(
        &mut self,
        ix: usize,
        with: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(o) = &mut self.open else {
            return;
        };
        if with.shift {
            o.chosen = (o.anchor.min(ix)..=o.anchor.max(ix)).collect();
        } else if with.secondary(cx) {
            if o.chosen.is_empty() {
                o.chosen.insert(o.active);
            }
            if !o.chosen.remove(&ix) {
                o.chosen.insert(ix);
            }
            o.anchor = ix;
        } else {
            o.chosen.clear();
            o.anchor = ix;
            self.open_row(ix, Side::Target, None, window, cx);
        }
        cx.notify();
    }

    /// A press in a cell where its text is not, as under a short translation of a long text: it is meant for the text.
    fn press_beside(
        &mut self,
        ix: usize,
        side: Side,
        with: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.prevent_default();
        if with.secondary(cx) || with.shift {
            return self.press_number(ix, with, window, cx);
        }
        let Some(o) = &mut self.open else {
            return;
        };
        if ix != o.active {
            o.chosen.clear();
            o.anchor = ix;
            return self.open_row(ix, side, None, window, cx);
        }
        // a press on the text itself comes here too, when the text box is done with it: the caret stays where it is
        o.side = side;
        let text = match side {
            Side::Source => &self.source,
            Side::Target => &self.target,
        };
        text.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    /// Under the translation: missing tags, what is wrong with the others, and the length.
    fn foot(
        &self,
        row: &Row,
        check: &omegaq_core::TagCheck,
        rtl: bool,
        writable: bool,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let look = self.look;
        let short = self.settings.short_tags;
        let counter = row.limit.map(|limit| {
            let n = u32::try_from(row.target.length()).unwrap_or(u32::MAX);
            let (colour, text) = if n > limit {
                (look.error_text, format!("{n}/{limit} (+{})", n - limit))
            } else if u64::from(n) * 5 >= u64::from(limit) * 4 {
                (look.warning, format!("{n}/{limit}"))
            } else {
                (look.text2, format!("{n}/{limit}"))
            };
            div().text_size(px(11.)).text_color(colour).child(text)
        });
        let width = row.width.as_ref().map(|m| {
            let (text, colour) = width_note(m, look);
            div()
                .ml_2()
                .text_size(px(11.))
                .text_color(colour)
                .child(text)
        });
        if check.is_fine() && check.changed.is_empty() && counter.is_none() && width.is_none() {
            return None;
        }
        let ix = row.ix;
        let small = |text: String, colour| div().text_size(px(11.)).text_color(colour).child(text);
        let wrong = check.wrong.iter().filter_map(|(i, problem)| {
            let tag = row.target.tags().get(*i)?;
            let what = match problem {
                TagProblem::NotInSource => "tags.not_in_source",
                TagProblem::TooMany => "tags.too_many",
                TagProblem::WrongOrder => "tags.wrong_order",
                TagProblem::Alone => "tags.alone",
                TagProblem::Crossed => "tags.crossed",
            };
            let name = tags::facing(&tags::label(tag, short), rtl);
            Some(small(tw(what, &[&name]), look.error_text))
        });
        let changed = check.changed.iter().filter_map(|(i, own)| {
            let tag = row.target.tags().get(*i)?;
            let short = |code: &str| match code.char_indices().nth(45) {
                Some((at, _)) => format!("{}…", &code[..at]),
                None => code.to_owned(),
            };
            let text = tw("tags.changed", &[&short(&tag.code), &short(&own.code)]);
            Some(small(text, look.text2).max_w_full().truncate())
        });
        let seen = |tag: &omegaq_core::Tag| tag.turn().filter(|t| t.whole && self.settings.faces);
        // both halves of a pair that nobody sees are one button
        let second = |tag: &omegaq_core::Tag| {
            let mut all = check.missing.iter();
            tag.kind == TagKind::Close
                && all
                    .any(|t| t.kind == TagKind::Open && t.number == tag.number && seen(t).is_some())
        };
        let missing = check.missing.iter().filter(|t| !second(t));
        let missing = missing.enumerate().map(|(n, tag)| {
            let look_of = seen(tag);
            let name = match look_of {
                Some(turn) => face_name(turn).into(),
                None => tags::facing(&tags::label(tag, short), rtl),
            };
            let drawn = style(look_of.map(|t| t.on).unwrap_or_default());
            let tag = tag.clone();
            div()
                .id(("missing", ix * 1000 + n))
                .role(gpui_kit::Role::Button)
                .aria_label(tw("tags.insert", &[&tag.code]))
                .px_1()
                .rounded(px(2.))
                .border_1()
                .border_color(look.error)
                .bg(look.error_fill)
                .text_color(look.error_text)
                .text_size(px(11.))
                .child(StyledText::new(name.clone()).with_highlights([(0..name.len(), drawn)]))
                .when(writable, |d| {
                    d.cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.open.as_ref().is_some_and(|o| o.active != ix) {
                                this.open_row(ix, Side::Target, None, window, cx);
                            }
                            this.insert_tag(&tag, window, cx);
                        }))
                })
        });
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .pt_1()
                .when(!check.missing.is_empty(), |d| {
                    d.child(small(t("tags.missing"), look.text2))
                })
                .children(missing)
                .children(wrong)
                .children(changed)
                .child(div().flex_1())
                .children(counter)
                .children(width),
        )
    }

    /// The box of a row that is not open: a text box as in the open one, so nothing moves when it opens.
    fn closed_box(
        &mut self,
        row: &Row,
        side: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        let picture = self.picture;
        let show = self.settings.show();
        let text = match side {
            Side::Source => &row.source,
            Side::Target => &row.target,
        };
        let key = (row.id, side);
        if let Some(o) = &mut self.open
            && let Some((used, state)) = o.closed.get_mut(&key)
        {
            *used = picture;
            return state.clone();
        }
        let speller = (side == Side::Target && !row.header)
            .then(|| self.speller_of(&row.source, &row.target))
            .flatten();
        let seen = view(text, &row.source, show);
        let work = self.open.as_ref().map(|o| &o.work);
        let clothes = work.and_then(|work| {
            let s = work.get(row.ix)?;
            let tracked = (side == Side::Target)
                .then(|| seen_changes(&self.settings, work, s, None))
                .flatten();
            let styles = seen.styles(s.face);
            Some(dress(
                &seen,
                text,
                s,
                side,
                styles,
                tracked.as_ref(),
                work,
                self.look,
            ))
        });
        let state = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx)
                .auto_grow(1, 200)
                .context_menu(false);
            s.set_value(seen.content.clone(), window, cx);
            if let Some(clothes) = clothes {
                clothes.put_on(&mut s, cx);
            }
            s.set_spell_checker(speller, cx);
            s
        });
        if let Some(o) = &mut self.open {
            o.closed.insert(key, (picture, state.clone()));
        }
        state
    }

    /// A press on a text that is not open opens it with the caret where it was pressed.
    fn press(&self, text: Div, row: &Row, side: Side, cx: &mut Context<Self>) -> Div {
        let (ix, id) = (row.ix, row.id);
        text.relative().child(
            div()
                .id((if side == Side::Source { "s" } else { "t" }, ix))
                .absolute()
                .inset_0()
                // the wheel goes on to the list
                .block_mouse_except_scroll()
                .cursor_text()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        let Some(o) = &mut this.open else {
                            return;
                        };
                        if e.modifiers.secondary(cx) || e.modifiers.shift {
                            return this.press_number(ix, e.modifiers, window, cx);
                        }
                        o.chosen.clear();
                        o.anchor = ix;
                        let at = o
                            .closed
                            .get(&(id, side))
                            .map(|(_, s)| s.read(cx).index_for_mouse_position(e.position));
                        window.prevent_default();
                        cx.stop_propagation();
                        this.open_row(ix, side, at, window, cx);
                    }),
                )
                // the menu is about the row it was asked for on
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        let Some(o) = &mut this.open else {
                            return;
                        };
                        this.misspelt = None;
                        if !o.chosen.contains(&ix) {
                            o.chosen.clear();
                            o.anchor = ix;
                            let at = o.closed.get(&(id, side));
                            let at =
                                at.map(|(_, s)| s.read(cx).index_for_mouse_position(e.position));
                            this.open_row(ix, side, at, window, cx);
                            if side == Side::Target {
                                this.note_misspelt_at(at.map_or(0, |a| a.0), cx);
                            }
                        }
                    }),
                ),
        )
    }

    /// A text box without a frame. `wrong` are the tags with a problem, by their order.
    fn text_box(
        &self,
        state: &Entity<TextareaState>,
        row: &Row,
        side: Side,
        rtl: bool,
        wrong: &[(usize, TagProblem)],
        name: String,
    ) -> Textarea {
        let look = self.look;
        // where the wrong ones are in the box
        let wrong: Vec<usize> = {
            let text = match side {
                Side::Source => &row.source,
                Side::Target => &row.target,
            };
            let places = if wrong.is_empty() {
                Vec::new()
            } else {
                view(text, &row.source, self.settings.show()).places
            };
            let wrong = wrong.iter();
            wrong
                .filter_map(|(i, _)| places.get(*i).copied().flatten())
                .collect()
        };
        let size = self.settings.text_size;
        let area = Textarea::new(state)
            .appearance(false)
            .bordered(false)
            .aria_label(name)
            .token(move |t: &InlineTokenContext, _: &mut Window, _: &mut App| {
                if t.token().id().as_ref() == tags::TAB {
                    let sign = div().px(px(2.)).text_color(look.text3);
                    return sign.child(t.token().label().clone()).into_any_element();
                }
                chip(
                    tags::facing(t.token().label(), t.is_rtl()),
                    t.is_selected(),
                    wrong.contains(&t.range().start),
                    size,
                    look,
                )
                .into_any_element()
            });
        if rtl {
            area.text_right()
        } else {
            area.text_left()
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn ratio(part: usize, all: usize) -> f32 {
    if all == 0 {
        0.
    } else {
        part as f32 / all as f32
    }
}

/// "Bold, italics", "not bold".
pub fn face_name(turn: Turn) -> String {
    let names = |face: Face, not: bool| {
        let all = Face::ALL.iter().filter(move |(f, _)| face.has(*f));
        all.map(move |(_, name)| {
            let name = t(&format!("face.{name}"));
            if not { tw("face.not", &[&name]) } else { name }
        })
    };
    let all: Vec<String> = names(turn.on, false).chain(names(turn.off, true)).collect();
    all.join(", ")
}

/// The toolkit's own space around the text, taken back.
fn framed(area: Textarea) -> Div {
    div()
        .w_full()
        .child(div().mx(px(-SPACE_X)).my(px(-SPACE_Y)).child(area))
}

/// A tag as a block.
pub fn chip(
    label: SharedString,
    selected: bool,
    wrong: bool,
    size: f32,
    look: Look,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .h(px((size * 1.3).round()))
        .px(px(4.))
        .mx(px(1.))
        .rounded(px(2.))
        .when(!wrong, |d| d.bg(look.tag).text_color(white()))
        .when(wrong, |d| {
            d.bg(look.error_fill)
                .text_color(look.error_text)
                .border_1()
                .border_color(look.error)
        })
        .when(selected, |d| d.border_1().border_color(look.accent))
        .child(label)
}
