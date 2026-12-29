// SPDX-License-Identifier: GPL-3.0-or-later
//! "Forget a person", on the page of the server's people: what goes, what stays, what this does not reach, and the name
//! typed once more, because it cannot be undone. What the server does is in its own `forgetting.rs`.

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputState},
    },
    *,
};
use omegaq_core::wire::{Forget, Person};
use omegaq_net::Server;

use crate::{
    editor::Editor,
    texts::{t, tw},
};

/// Somebody who is about to be forgotten.
pub struct Forgetting {
    pub person: Person,
    typed: Entity<InputState>,
}

impl Editor {
    /// Opens the box under the person, or closes it.
    pub fn begin_forgetting(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let page = &mut self.on_server;
        page.sure = None;
        let open = page.forgetting.take().map(|f| f.person.id);
        if open != Some(id) {
            let person = page.people.iter().find(|p| p.id == id).cloned();
            page.forgetting = person.map(|person| {
                let typed = cx.new(|cx| InputState::new(window, cx).placeholder(t("server.user")));
                typed.update(cx, |b, cx| b.focus(window, cx));
                Forgetting { person, typed }
            });
        }
        cx.notify();
    }

    fn forget_person(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = &self.on_server.forgetting else {
            return;
        };
        let (id, name) = (asked.person.id, asked.person.name.clone());
        let user = asked.typed.read(cx).value().trim().to_owned();
        let work =
            move |s: &Server| s.post::<Person>(&format!("/people/{id}/forget"), &Forget { user });
        let then =
            move |this: &mut Self, now: Person, window: &mut Window, cx: &mut Context<Self>| {
                this.on_server.forgetting = None;
                this.say(tw("forget.done", &[&name, &now.name]), cx);
                this.read_server(window, cx);
            };
        self.with_server(work, then, window, cx);
    }

    /// What is under a person who is about to be forgotten.
    pub fn forgetting_there(&self, id: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let asked = self.on_server.forgetting.as_ref();
        let asked = asked.filter(|f| f.person.id == id)?;
        let look = self.look;
        let person = &asked.person;
        let part = |text: String| div().pt_1().child(text);
        Some(
            div()
                .my_2()
                .p_3()
                .border_1()
                .border_color(look.warning)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(tw("forget.title", &[&person.name])),
                )
                .child(part(t("forget.what")))
                .child(part(t("forget.stays")).text_color(look.text2))
                .child(part(t("forget.beyond")).text_color(look.text2))
                .child(part(tw("forget.type", &[&person.user])))
                .child(
                    div()
                        .pt_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div().w(px(170.)).child(
                                Input::new(&asked.typed)
                                    .small()
                                    .aria_label(t("server.user")),
                            ),
                        )
                        .child(
                            Button::new("server-forget-person")
                                .small()
                                .danger()
                                .label(t("forget.do"))
                                .disabled(self.on_server.busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.forget_person(window, cx);
                                })),
                        )
                        .child(
                            Button::new("server-forget-not")
                                .small()
                                .label(t("new.cancel"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.begin_forgetting(id, window, cx);
                                })),
                        ),
                )
                .into_any_element(),
        )
    }
}
