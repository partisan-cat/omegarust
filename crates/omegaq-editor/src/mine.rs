// SPDX-License-Identifier: GPL-3.0-or-later
//! What the person has to do on the server, as a list; and, over the grid, whether the copy is in step.

use gpui_kit::{
    component::{
        Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{Error, wire::Mine};

use crate::{
    away::Start,
    commands::Command,
    editor::Editor,
    server::Sure,
    serverpage::part_name,
    texts::{language, t, tw},
    tmlist::moment,
};

/// Milliseconds since 1970.
fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

const DAY: i64 = 24 * 60 * 60 * 1000;

impl Editor {
    /// The tab with what the person has to do.
    pub fn mine_there(&self, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let page = &self.on_server;
        out.push(
            div()
                .pt_3()
                .pb_2()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(self.hint(t("mine.help"))))
                .child(
                    Button::new("mine-again")
                        .small()
                        .label(t("server.again"))
                        .disabled(page.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.read_mine(window, cx))),
                )
                .into_any_element(),
        );
        if page.mine.is_empty() && !page.busy {
            let none = div().text_color(self.look.text2).child(t("mine.none"));
            out.push(none.into_any_element());
        }
        for (i, mine) in page.mine.iter().enumerate() {
            out.push(self.one_of_mine(i, mine, cx));
        }
    }

    fn one_of_mine(&self, i: usize, mine: &Mine, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let a = &mine.assignment;
        let (id, done) = (a.id, a.delivered.is_some());
        let documents = match (&mine.documents[..], &a.slice) {
            ([(_, name)], Some(slice)) => tw("server.slices", &[name, slice]),
            ([(_, name)], None) if a.document.is_some() => name.clone(),
            (all, _) => tw("mine.all", &[&all.len()]),
        };
        let what = [language(a.language.code()), part_name(a.part), documents].join(" · ");
        let (state, bad) = match (a.delivered, a.deadline, &mine.closed) {
            (Some(at), ..) => (tw("mine.delivered.at", &[&moment(at)]), false),
            (None, Some(at), _) if at < now() => (tw("mine.late", &[&moment(at)]), true),
            (None, Some(at), None) => (tw("server.until", &[&moment(at)]), at - now() < DAY),
            (None, _, Some(no)) => (Error::from(no.clone()).to_string(), false),
            (None, None, None) => (String::new(), false),
        };
        let part = a.part.step().is_some();
        let progress = if part {
            tw("mine.progress", &[&mine.done, &mine.segments])
        } else {
            tw("mine.segments", &[&mine.segments])
        };
        let (project, name, into) = (mine.project, mine.name.clone(), a.language.clone());
        let start = Start {
            document: a.document,
            part: Some(a.part),
            segment: None,
            ..Start::default()
        };
        let sure = self.on_server.sure == Some(Sure::Deliver(id));
        let hand_in = if done {
            Button::new(("mine-open-again", i))
                .xsmall()
                .label(t("mine.open_again"))
                .on_click(cx.listener(move |this, _, window, cx| this.open_again(id, window, cx)))
        } else {
            Button::new(("mine-deliver", i))
                .xsmall()
                .label(t(if sure {
                    "mine.deliver.sure"
                } else {
                    "mine.deliver"
                }))
                .on_click(cx.listener(move |this, _, window, cx| this.deliver(id, window, cx)))
        };
        self.line()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(mine.name.clone()),
                    )
                    .child(div().text_color(look.text2).child(what)),
            )
            .child(
                div()
                    .w(px(170.))
                    .flex_none()
                    .child(div().text_color(look.text2).child(progress))
                    .child(
                        div()
                            .text_color(if bad { look.error } else { look.text2 })
                            .child(state),
                    ),
            )
            .child(
                // so that the rows stand under each other, whatever the second button says
                div()
                    .w(px(210.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new(("mine-open", i))
                            .xsmall()
                            .primary()
                            .label(t("mine.open"))
                            .disabled(self.on_server.busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let (into, start) = (into.clone(), start.clone());
                                this.open_there(project, &name, into, start, window, cx);
                            })),
                    )
                    .child(hand_in.disabled(self.on_server.busy)),
            )
            .into_any_element()
    }

    /// Over the grid: whether what was done has gone to the server, and the button to hand it in.
    pub fn link_state(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = self.look;
        let link = self.link.as_ref()?;
        let (words, colour, icon) = match (&link.trouble, link.unsent) {
            (Some(_), 0) => (t("away.off"), look.warning, "cloud-off"),
            (Some(_), n) => (tw("away.off.unsent", &[&n]), look.warning, "cloud-off"),
            (None, 0) => (t("away.in_step"), look.text2, "cloud"),
            (None, n) => (tw("away.sending", &[&n]), look.text2, "cloud"),
        };
        let help = link
            .trouble
            .as_ref()
            .map_or_else(|| t("away.help"), Error::to_string);
        let mine = self.assignment_here();
        let sure = |id: i64| self.on_server.sure == Some(Sure::Deliver(id));
        let deliver = mine.map(|m| {
            let (id, done) = (m.assignment.id, m.assignment.delivered.is_some());
            let label = if done {
                "mine.open_again"
            } else if sure(id) {
                "mine.deliver.sure"
            } else {
                "mine.deliver"
            };
            Button::new("bar-deliver")
                .xsmall()
                .label(t(label))
                .disabled(self.on_server.busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if done {
                        this.open_again(id, window, cx);
                    } else {
                        this.deliver(id, window, cx);
                    }
                }))
        });
        let state = div()
            .id("away-state")
            .role(gpui_kit::Role::Button)
            .aria_label(words.clone())
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .cursor_pointer()
            .text_color(colour)
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(help.clone()).build(window, cx)
            })
            .child(Icon::empty().path(format!("icons/{icon}.svg")).size_4())
            .child(words)
            .on_click(cx.listener(|this, _, window, cx| {
                this.run(Command::MyAssignments, window, cx);
            }));
        let row = div().flex().items_center().gap_1().child(state);
        Some(row.when_some(deliver, Div::child).into_any_element())
    }
}
