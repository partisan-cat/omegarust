// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of OmegaQ's server: connecting, signing in, projects, people, and the server's book.

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputState},
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    customer::customer,
    wire::{Assignment, Kind, Opened, Part, Person, Team, Work},
};

use crate::{
    away::Start,
    editor::Editor,
    server::{Giving, OnServer, Sure, Tab},
    texts::{language, t, tw},
    tmlist::moment,
};

/// A choice of a menu, with what it sets.
pub type Choice = (String, bool, fn(&mut OnServer, usize), usize);

fn kind_name(kind: Kind) -> String {
    t(match kind {
        Kind::Linguist => "server.kind.linguist",
        Kind::Manager => "server.kind.manager",
        Kind::Admin => "server.kind.admin",
    })
}

pub fn part_name(part: Part) -> String {
    t(match part {
        Part::Translator => "role.translator",
        Part::Reviewer1 => "role.reviewer1",
        Part::Reviewer2 => "role.reviewer2",
        Part::Lqa => "role.lqa",
    })
}

impl Editor {
    pub fn line(&self) -> Div {
        div()
            .py(px(5.))
            .border_b_1()
            .border_color(self.look.border)
            .flex()
            .items_center()
            .gap_2()
    }

    pub fn box_of(&self, of: &Entity<InputState>, label: &str, wide: f32) -> Div {
        div()
            .w(px(wide))
            .child(Input::new(of).small().aria_label(t(label)))
    }

    /// A button with what can be chosen. The last number says which one it is.
    pub fn choose_one(
        &self,
        id: &'static str,
        label: String,
        all: Vec<Choice>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.entity().downgrade();
        Button::new(id)
            .small()
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for (name, on, set, i) in &all {
                    let (this, set, i) = (this.clone(), *set, *i);
                    let item = PopupMenuItem::new(name.clone()).checked(*on);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            set(&mut this.on_server, i);
                            cx.notify();
                        })
                        .ok();
                    }));
                }
                menu.scrollable(true).max_h(px(400.))
            })
    }

    pub fn server_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = &self.on_server;
        let Some(boxes) = &page.boxes else {
            return div().into_any_element();
        };
        let known = !self.settings.server.address.is_empty();
        let parts = if let Some(found) = &page.found {
            self.compare_fingerprint(found, cx)
        } else if !known {
            vec![
                div()
                    .pt_3()
                    .flex()
                    .gap_2()
                    .child(self.box_of(&boxes.address, "server.address", 340.))
                    .child(
                        Button::new("server-connect")
                            .small()
                            .primary()
                            .label(t("server.connect"))
                            .disabled(page.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.look_for_server(window, cx);
                            })),
                    )
                    .into_any_element(),
                self.hint(t("server.address.help"))
                    .pt_2()
                    .into_any_element(),
            ]
        } else if let Some(person) = &page.person {
            self.signed_in(person, cx)
        } else {
            self.sign_in_form(cx)
        };
        let mut parts = parts;
        if let Some(newer) = self.newer_there(cx) {
            parts.insert(0, newer);
        }
        let title = if known {
            tw("server.title.at", &[&self.settings.server.address])
        } else {
            t("server.title")
        };
        self.framed_page(title, t("server.help"), parts, cx)
            .into_any_element()
    }

    fn compare_fingerprint(
        &self,
        found: &omegaq_net::Found,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let look = self.look;
        let print = found.0.fingerprint().unwrap_or_default();
        let found = found.clone();
        vec![
            self.heading(tw("server.compare", &[&found.0.address]))
                .into_any_element(),
            div()
                .text_color(look.text2)
                .child(t("server.compare.help"))
                .into_any_element(),
            div()
                .my_3()
                .p_3()
                .border_1()
                .border_color(look.outline)
                .font_family("Consolas")
                .text_size(px(16.))
                .child(print)
                .into_any_element(),
            div()
                .flex()
                .gap_2()
                .child(
                    Button::new("server-same")
                        .primary()
                        .label(t("server.compare.same"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.accept_server(found.clone(), window, cx);
                        })),
                )
                .child(
                    Button::new("server-other")
                        .label(t("server.compare.other"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.on_server.found = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        ]
    }

    fn sign_in_form(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let page = &self.on_server;
        let Some(boxes) = &page.boxes else {
            return Vec::new();
        };
        let sure = page.sure == Some(Sure::Forget);
        vec![
            div()
                .pt_3()
                .flex()
                .gap_2()
                .child(self.box_of(&boxes.user, "server.user", 220.))
                .child(self.box_of(&boxes.password, "server.password", 260.))
                .child(
                    Button::new("server-sign-in")
                        .small()
                        .primary()
                        .label(t("server.sign_in"))
                        .disabled(page.busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.sign_in_at_server(window, cx);
                        })),
                )
                .into_any_element(),
            self.hint(t("server.sign_in.help"))
                .pt_2()
                .children(customer().map(|c| div().pt_1().child(c.support.clone())))
                .into_any_element(),
            div()
                .pt_4()
                .flex()
                .child(
                    Button::new("server-forget")
                        .small()
                        .label(t(if sure { "server.sure" } else { "server.forget" }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.is_sure(Sure::Forget, cx) {
                                this.forget_server(cx);
                            }
                        })),
                )
                .into_any_element(),
        ]
    }

    fn signed_in(&self, person: &Person, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let page = &self.on_server;
        let mut out = vec![
            div()
                .pt_3()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(person.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .text_color(look.text2)
                        .child(kind_name(person.kind)),
                )
                .when(page.busy, |d| d.child(self.hint(t("server.busy"))))
                .when(!person.new_password, |d| {
                    d.child(
                        Button::new("server-password")
                            .small()
                            .label(t("server.password.change"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.on_server.changing = !this.on_server.changing;
                                cx.notify();
                            })),
                    )
                })
                .child(
                    Button::new("server-sign-out")
                        .small()
                        .label(t("server.sign_out"))
                        .on_click(cx.listener(|this, _, _, cx| this.sign_out_of_server(cx))),
                )
                .into_any_element(),
        ];
        if page.changing {
            out.push(self.password_form(person, cx));
            return out;
        }
        let tabs: &[(Tab, &str)] = match person.kind {
            Kind::Linguist => &[
                (Tab::Mine, "server.tab.mine"),
                (Tab::Projects, "server.tab.projects"),
            ],
            Kind::Manager => &[
                (Tab::Mine, "server.tab.mine"),
                (Tab::Projects, "server.tab.projects"),
                (Tab::People, "server.tab.people"),
                (Tab::Library, "server.tab.library"),
            ],
            Kind::Admin => &[
                (Tab::Mine, "server.tab.mine"),
                (Tab::Projects, "server.tab.projects"),
                (Tab::People, "server.tab.people"),
                (Tab::Library, "server.tab.library"),
                (Tab::Care, "server.tab.care"),
                (Tab::Book, "server.tab.book"),
            ],
        };
        let tabs = tabs.iter().enumerate().map(|(i, &(tab, name))| {
            let on = tab == page.tab;
            div()
                .id(("server-tab", i))
                .role(gpui_kit::Role::Tab)
                .aria_label(t(name))
                .aria_selected(on)
                .pb_1()
                .border_b_2()
                .border_color(if on { look.accent } else { look.editor })
                .text_color(if on { look.text } else { look.text2 })
                .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                .cursor_pointer()
                .hover(|d| d.text_color(look.text))
                .child(t(name))
                .on_click(cx.listener(move |this, _, window, cx| {
                    (this.on_server.tab, this.on_server.given) = (tab, None);
                    this.on_server.forgetting = None;
                    this.read_server(window, cx);
                }))
        });
        let tabs: Vec<_> = tabs.collect();
        out.push(
            div()
                .pt_3()
                .flex()
                .gap_4()
                .children(tabs)
                .into_any_element(),
        );
        match page.tab {
            Tab::Mine => self.mine_there(&mut out, cx),
            Tab::Projects => self.projects_there(person, &mut out, cx),
            Tab::People => self.people_there(person, &mut out, cx),
            Tab::Library => self.library_there(&mut out, cx),
            Tab::Care => self.care_there(&mut out, cx),
            Tab::Book => self.book_there(&mut out),
        }
        out
    }

    fn password_form(&self, person: &Person, cx: &mut Context<Self>) -> AnyElement {
        let page = &self.on_server;
        let Some(boxes) = &page.boxes else {
            return div().into_any_element();
        };
        div()
            .child(self.heading(t(if person.new_password {
                "server.password.first"
            } else {
                "server.password.change"
            })))
            .child(
                div()
                    .pt_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.box_of(&boxes.password, "server.password", 300.))
                    .child(self.box_of(&boxes.new, "server.password.new", 300.))
                    .child(self.box_of(&boxes.again, "server.password.again", 300.)),
            )
            .child(self.hint(t("server.password.help")).py_2())
            .child(
                div().flex().child(
                    Button::new("server-password-keep")
                        .small()
                        .primary()
                        .label(t("server.password.keep"))
                        .disabled(page.busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.choose_password(window, cx);
                        })),
                ),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------------ projects

    fn projects_there(&self, person: &Person, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let look = self.look;
        let page = &self.on_server;
        let may_bring = person.kind > Kind::Linguist;
        out.push(
            div()
                .pt_3()
                .pb_2()
                .flex()
                .items_center()
                .gap_2()
                .when(may_bring && self.open.is_some() && !self.is_copy(), |d| {
                    d.child(
                        Button::new("server-put-open")
                            .small()
                            .primary()
                            .label(t("server.project.put_open"))
                            .disabled(page.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.put_open_project(window, cx);
                            })),
                    )
                })
                .when(may_bring, |d| {
                    d.child(
                        Button::new("server-put")
                            .small()
                            .label(t("server.project.put"))
                            .disabled(page.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.put_project_file(window, cx);
                            })),
                    )
                })
                .when(may_bring, |d| {
                    d.child(
                        Checkbox::new("server-with")
                            .label(t("server.project.with"))
                            .checked(!page.shelves.without)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                this.on_server.shelves.without = !*on;
                                cx.notify();
                            })),
                    )
                })
                .child(
                    Button::new("server-again")
                        .small()
                        .label(t("server.again"))
                        .disabled(page.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.read_server(window, cx))),
                )
                .into_any_element(),
        );
        if page.projects.is_empty() && !page.busy {
            let none = if may_bring {
                "server.projects.none"
            } else {
                "server.projects.none.linguist"
            };
            out.push(
                div()
                    .text_color(look.text2)
                    .child(t(none))
                    .into_any_element(),
            );
        }
        let open = page.opened.as_ref().map(|o| o.about.id);
        for p in &page.projects {
            let (id, on) = (p.id, open == Some(p.id));
            let to: Vec<String> = p.targets.iter().map(|l| l.code().to_owned()).collect();
            out.push(
                self.line()
                    .id(("server-project", usize::try_from(id).unwrap_or_default()))
                    .role(gpui_kit::Role::Row)
                    .aria_label(p.name.clone())
                    .px_2()
                    .cursor_pointer()
                    .when(on, |d| d.bg(look.selected))
                    .hover(|d| d.bg(look.raised))
                    .child(div().flex_1().min_w_0().child(p.name.clone()))
                    .child(div().w(px(240.)).text_color(look.text2).child(format!(
                        "{} > {}",
                        p.source,
                        to.join(", ")
                    )))
                    .child(
                        div()
                            .w(px(130.))
                            .text_color(look.text3)
                            .child(moment(p.added)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_on_server(id, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        if let Some(opened) = &page.opened {
            self.project_there(opened, out, cx);
        }
    }

    fn project_there(&self, opened: &Opened, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let page = &self.on_server;
        let id = opened.about.id;
        out.push(self.heading(opened.about.name.clone()).into_any_element());
        if opened.about.manager {
            let sure = page.sure == Some(Sure::TakeAway(id));
            out.push(
                div()
                    .pb_2()
                    .flex()
                    .gap_2()
                    .children(opened.about.targets.first().cloned().map(|to| {
                        let name = opened.about.name.clone();
                        Button::new("server-build")
                            .small()
                            .primary()
                            .label(t("server.project.build"))
                            .disabled(page.busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let start = Start {
                                    home: true,
                                    ..Start::default()
                                };
                                this.open_there(id, &name, to.clone(), start, window, cx);
                            }))
                    }))
                    .child(
                        Button::new("server-copy")
                            .small()
                            .label(t("server.project.copy"))
                            .disabled(page.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.copy_from_server(window, cx);
                            })),
                    )
                    .child(
                        Button::new("server-remove")
                            .small()
                            .label(t(if sure {
                                "server.sure"
                            } else {
                                "server.project.remove"
                            }))
                            .disabled(page.busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.take_from_server(id, window, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        for (i, work) in opened.work.iter().enumerate() {
            out.push(self.work_there(i, work, cx));
        }
        if let Some(shown) = &page.shown {
            let (name, to, rows) = (&shown.name, &shown.language, &shown.rows);
            out.push(
                self.heading(tw(
                    "server.segments",
                    &[name, &language(to.code()), &rows.rows.len()],
                ))
                .into_any_element(),
            );
            out.push(self.hint(t("server.segments.help")).into_any_element());
            for r in &rows.rows {
                let id = r.id;
                out.push(
                    self.line()
                        .id(("server-segment", usize::try_from(id).unwrap_or_default()))
                        .cursor_pointer()
                        .hover(|d| d.bg(self.look.raised))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.matches_there(id, window, cx);
                        }))
                        .items_start()
                        .child(
                            div()
                                .w(px(40.))
                                .flex_none()
                                .text_color(self.look.text3)
                                .child(r.number.to_string()),
                        )
                        .child(div().flex_1().min_w_0().child(r.source.clone()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(r.target.clone().unwrap_or_default()),
                        )
                        .into_any_element(),
                );
                out.extend(self.matches_of(id));
            }
            if rows.next.is_some() {
                out.push(self.hint(t("server.segments.more")).into_any_element());
            }
        }
        self.uses_there(opened, out, cx);
        if let Some(team) = &page.team {
            self.team_there(opened, team, out, cx);
        }
    }

    /// A document in a language: how far it is, and whether the person can do something there.
    fn work_there(&self, i: usize, work: &Work, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let percent = |n: usize| n * 100 / work.segments.max(1);
        let parts: Vec<String> = work.parts.iter().map(|p| part_name(*p)).collect();
        let state = match &work.closed {
            Some(no) => omegaq_core::Error::from(no.clone()).to_string(),
            None => {
                let until = work.deadline.map(|at| tw("server.until", &[&moment(at)]));
                parts
                    .into_iter()
                    .chain(until)
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        };
        let slices = work.slices.join(", ");
        let name = if slices.is_empty() {
            work.name.clone()
        } else {
            tw("server.slices", &[&work.name, &slices])
        };
        let (document, shown) = (work.document, work.name.clone());
        let to: Option<omegaq_core::Language> = work.language.parse().ok();
        let about = self.on_server.opened.as_ref().map(|o| &o.about);
        let project = about.map(|a| (a.id, a.name.clone())).unwrap_or_default();
        let into = to.clone();
        self.line()
            .child(div().flex_1().min_w_0().child(name))
            .child(
                div()
                    .w(px(150.))
                    .flex_none()
                    .text_color(look.text2)
                    .child(language(&work.language)),
            )
            .child(
                div()
                    .w(px(215.))
                    .flex_none()
                    .text_color(look.text2)
                    .child(tw(
                        "server.progress",
                        &[
                            &percent(work.translated),
                            &percent(work.confirmed[0]),
                            &work.segments,
                        ],
                    )),
            )
            .child(
                div()
                    .w(px(150.))
                    .flex_none()
                    .text_color(look.text2)
                    .child(state),
            )
            .child(
                Button::new(("server-open", i))
                    .xsmall()
                    .primary()
                    .label(t("mine.open"))
                    .disabled(self.on_server.busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let start = Start {
                            document: Some(document),
                            ..Start::default()
                        };
                        if let Some(to) = into.clone() {
                            this.open_there(project.0, &project.1, to, start, window, cx);
                        }
                    })),
            )
            .child(
                Button::new(("server-look", i))
                    .xsmall()
                    .label(t("server.look"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(to) = to.clone() {
                            this.look_on_server(document, shown.clone(), to, window, cx);
                        }
                    })),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------------ who works in it

    fn team_there(
        &self,
        opened: &Opened,
        team: &Team,
        out: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let look = self.look;
        let page = &self.on_server;
        out.push(self.heading(t("server.team")).into_any_element());
        let managers: Vec<String> = team
            .managers
            .iter()
            .map(|id| page.person_name(*id))
            .collect();
        out.push(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(tw("server.team.managers", &[&managers.join(", ")]))
                .child(self.manager_menu(team, cx))
                .into_any_element(),
        );
        out.push(
            div()
                .py_2()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    Checkbox::new("server-in-turn")
                        .label(t("server.rule.turn"))
                        .checked(team.rules.in_turn)
                        .on_change(cx.listener(|this, on: &bool, window, cx| {
                            let on = *on;
                            this.set_server_rules(|r| r.in_turn = on, window, cx);
                        })),
                )
                .child(
                    Checkbox::new("server-cuts")
                        .label(t("server.rule.cuts"))
                        .checked(team.rules.all_cut)
                        .on_change(cx.listener(|this, on: &bool, window, cx| {
                            let on = *on;
                            this.set_server_rules(|r| r.all_cut = on, window, cx);
                        })),
                )
                .child(
                    Checkbox::new("server-terms")
                        .label(t("server.rule.terms"))
                        .checked(team.rules.terms_are_managers)
                        .on_change(cx.listener(|this, on: &bool, window, cx| {
                            let on = *on;
                            this.set_server_rules(|r| r.terms_are_managers = on, window, cx);
                        })),
                )
                .child(
                    Checkbox::new("server-ends")
                        .label(t("server.rule.ends"))
                        .checked(team.rules.ends_at_deadline)
                        .on_change(cx.listener(|this, on: &bool, window, cx| {
                            let on = *on;
                            this.set_server_rules(|r| r.ends_at_deadline = on, window, cx);
                        })),
                )
                .into_any_element(),
        );
        for (i, a) in team.assignments.iter().enumerate() {
            out.push(self.assignment_there(i, a, opened, cx));
        }
        if team.assignments.is_empty() {
            out.push(
                div()
                    .text_color(look.text2)
                    .child(t("server.team.none"))
                    .into_any_element(),
            );
        }
        out.push(self.giving_form(opened, cx));
    }

    /// Makes somebody a manager of the project, or no longer.
    fn manager_menu(&self, team: &Team, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity().downgrade();
        let fits = |p: &&Person| p.active && p.kind > Kind::Linguist;
        let all: Vec<(i64, String, bool)> = self
            .on_server
            .people
            .iter()
            .filter(fits)
            .map(|p| (p.id, p.name.clone(), team.managers.contains(&p.id)))
            .collect();
        Button::new("server-managers")
            .xsmall()
            .label(t("server.team.managers.change"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for (id, name, on) in &all {
                    let (this, id, on) = (this.clone(), *id, *on);
                    let item = PopupMenuItem::new(name.clone()).checked(on);
                    menu = menu.item(item.on_click(move |_, window, cx| {
                        let change = |team: &mut Team| {
                            team.managers.retain(|m| *m != id);
                            if !on {
                                team.managers.push(id);
                            }
                        };
                        this.update(cx, |this, cx| this.change_team(change, window, cx))
                            .ok();
                    }));
                }
                menu
            })
    }

    fn assignment_there(
        &self,
        i: usize,
        a: &Assignment,
        opened: &Opened,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let document = opened.work.iter().find(|w| Some(w.document) == a.document);
        let place = match (document, &a.slice) {
            (None, _) => t("server.every_document"),
            (Some(w), None) => w.name.clone(),
            (Some(w), Some(slice)) => tw("server.slices", &[&w.name, slice]),
        };
        let state = match (a.delivered, a.deadline) {
            (Some(at), _) => tw("server.delivered_at", &[&moment(at)]),
            (None, Some(at)) => tw("server.until", &[&moment(at)]),
            (None, None) => String::new(),
        };
        self.line()
            .child(
                div()
                    .w(px(150.))
                    .flex_none()
                    .child(self.on_server.person_name(a.person)),
            )
            .child(
                div()
                    .w(px(90.))
                    .flex_none()
                    .text_color(look.text2)
                    .child(part_name(a.part)),
            )
            .child(
                div()
                    .w(px(130.))
                    .flex_none()
                    .text_color(look.text2)
                    .child(language(a.language.code())),
            )
            .child(div().flex_1().min_w_0().child(place))
            .child(
                div()
                    .w(px(150.))
                    .flex_none()
                    .text_color(look.text2)
                    .child(state),
            )
            .when(a.delivered.is_some(), |d| {
                let id = a.id;
                d.child(
                    Button::new(("server-open-again", i))
                        .xsmall()
                        .label(t("mine.open_again"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_again(id, window, cx);
                        })),
                )
            })
            .child(
                Button::new(("server-assignment", i))
                    .xsmall()
                    .ghost()
                    .label(t("server.give.remove"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.change_team(
                            |team| {
                                team.assignments.remove(i);
                            },
                            window,
                            cx,
                        );
                    })),
            )
            .into_any_element()
    }

    fn giving_form(&self, opened: &Opened, cx: &mut Context<Self>) -> AnyElement {
        let page = &self.on_server;
        let Some(boxes) = &page.boxes else {
            return div().into_any_element();
        };
        let g: &Giving = &page.giving;
        let people = page.people.iter().enumerate().filter(|(_, p)| p.active);
        let people: Vec<Choice> = people
            .map(|(i, p)| {
                let set = |page: &mut OnServer, i: usize| {
                    page.giving.person = page.people.get(i).map(|p| p.id);
                };
                (
                    p.name.clone(),
                    g.person == Some(p.id),
                    set as fn(&mut _, _),
                    i,
                )
            })
            .collect();
        let parts: Vec<Choice> = Part::ALL
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let set =
                    |page: &mut OnServer, i: usize| page.giving.part = Part::ALL.get(i).copied();
                (part_name(p), g.part == Some(p), set as fn(&mut _, _), i)
            })
            .collect();
        let to: Vec<Choice> = opened
            .about
            .targets
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let set = |page: &mut OnServer, i: usize| {
                    let all = page.opened.as_ref().map(|o| &o.about.targets);
                    page.giving.language = all.and_then(|all| all.get(i).cloned());
                };
                (
                    language(l.code()),
                    g.language.as_ref() == Some(l),
                    set as fn(&mut _, _),
                    i,
                )
            })
            .collect();
        // every document, then each with its slices
        let every: fn(&mut OnServer, usize) =
            |page, _| (page.giving.document, page.giving.slice) = (None, None);
        let mut documents: Vec<Choice> =
            vec![(t("server.every_document"), g.document.is_none(), every, 0)];
        let name = |id: i64| {
            let found = opened.work.iter().find(|w| w.document == id);
            found.map(|w| w.name.clone()).unwrap_or_default()
        };
        for (i, (place, slice)) in places(opened).into_iter().enumerate() {
            let set: fn(&mut OnServer, usize) = |page, i| {
                let place = page
                    .opened
                    .as_ref()
                    .and_then(|o| places(o).into_iter().nth(i));
                if let Some((document, slice)) = place {
                    (page.giving.document, page.giving.slice) = (Some(document), slice);
                }
            };
            let on = g.document == Some(place) && g.slice == slice;
            let label = match slice {
                None => name(place),
                Some(slice) => tw("server.slices", &[&name(place), &slice]),
            };
            documents.push((label, on, set, i));
        }
        let chosen = |all: &[Choice], none: &str| {
            let on = all.iter().find(|(_, on, ..)| *on);
            on.map_or_else(|| t(none), |(name, ..)| name.clone())
        };
        let labels = [
            chosen(&people, "server.give.person"),
            chosen(&parts, "server.give.as"),
            chosen(&to, "server.give.language"),
            chosen(&documents, "server.every_document"),
        ];
        let [person, part, target, place] = labels;
        div()
            .pt_3()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(self.choose_one("server-give-person", person, people, cx))
            .child(self.choose_one("server-give-part", part, parts, cx))
            .child(self.choose_one("server-give-language", target, to, cx))
            .child(self.choose_one("server-give-document", place, documents, cx))
            .child(self.box_of(&boxes.deadline, "server.give.deadline", 215.))
            .child(
                Button::new("server-give")
                    .small()
                    .primary()
                    .label(t("server.give"))
                    .disabled(page.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.give_work(window, cx))),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------------ people

    fn people_there(&self, me: &Person, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let look = self.look;
        let page = &self.on_server;
        let Some(boxes) = &page.boxes else {
            return;
        };
        if let Some(given) = &page.given {
            out.push(
                div()
                    .mt_3()
                    .p_3()
                    .border_1()
                    .border_color(look.accent)
                    .child(tw(
                        "server.given",
                        &[&given.person.name, &given.person.user],
                    ))
                    .child(
                        div()
                            .py_1()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .font_family("Consolas")
                                    .text_size(px(16.))
                                    .child(given.password.clone()),
                            )
                            .child(
                                Button::new("server-copy-password")
                                    .xsmall()
                                    .label(t("server.given.copy"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(given) = &this.on_server.given {
                                            let text = given.password.clone();
                                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                                        }
                                    })),
                            ),
                    )
                    .child(self.hint(t("server.given.help")))
                    .into_any_element(),
            );
        }
        let [name, user, email] = &boxes.person;
        let kinds = Kind::ALL.into_iter().enumerate();
        // a project manager adds linguists
        let kinds: Vec<Choice> = kinds
            .filter(|(_, k)| me.kind == Kind::Admin || *k == Kind::Linguist)
            .map(|(i, k)| {
                let set = |page: &mut OnServer, i: usize| {
                    page.kind = Kind::ALL.get(i).copied().unwrap_or_default();
                };
                (kind_name(k), page.kind == k, set as fn(&mut _, _), i)
            })
            .collect();
        out.push(
            div()
                .pt_3()
                .pb_2()
                .flex()
                .items_center()
                .gap_2()
                .child(self.box_of(name, "server.person.name", 170.))
                .child(self.box_of(user, "server.user", 170.))
                .child(self.box_of(email, "server.person.email", 170.))
                .child(self.choose_one("server-kind", kind_name(page.kind), kinds, cx))
                .child(
                    Button::new("server-add-person")
                        .small()
                        .primary()
                        .label(t("server.person.add"))
                        .disabled(page.busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_to_server(window, cx);
                        })),
                )
                .into_any_element(),
        );
        for (i, p) in page.people.iter().enumerate() {
            out.push(self.person_there(i, p, me, cx));
            out.extend(self.forgetting_there(p.id, cx));
        }
    }

    fn person_there(
        &self,
        i: usize,
        p: &Person,
        me: &Person,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let mine = p.id == me.id;
        let may = !mine && !p.forgotten && (me.kind == Kind::Admin || p.kind == Kind::Linguist);
        let sure = self.on_server.sure == Some(Sure::NewPassword(p.id));
        let state = if p.forgotten {
            t("server.person.forgotten")
        } else if !p.active {
            t("server.person.out")
        } else if p.new_password {
            t("server.person.new")
        } else {
            String::new()
        };
        let (id, turned) = (
            p.id,
            Person {
                active: !p.active,
                ..p.clone()
            },
        );
        self.line()
            .when(!p.active, |d| d.text_color(look.text3))
            .child(div().w(px(170.)).flex_none().child(p.name.clone()))
            .child(div().w(px(120.)).flex_none().child(p.user.clone()))
            .child(div().w(px(110.)).flex_none().child(kind_name(p.kind)))
            .child(div().flex_1().min_w_0().text_color(look.text3).child(state))
            .when(may && me.kind == Kind::Admin, |d| {
                d.child(self.kind_menu(i, p, cx))
            })
            .when(may, |d| {
                d.child(
                    Button::new(("server-person-password", i))
                        .xsmall()
                        .label(t(if sure {
                            "server.sure"
                        } else {
                            "server.person.password"
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.give_password(id, window, cx);
                        })),
                )
                .child(
                    Button::new(("server-person-active", i))
                        .xsmall()
                        .label(t(if p.active {
                            "server.person.stop"
                        } else {
                            "server.person.use"
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.change_on_server(turned.clone(), window, cx);
                        })),
                )
                .child(
                    Button::new(("server-person-forget", i))
                        .xsmall()
                        .label(t("server.person.forget"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.begin_forgetting(id, window, cx);
                        })),
                )
            })
            .into_any_element()
    }

    fn kind_menu(&self, i: usize, p: &Person, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity().downgrade();
        let p = p.clone();
        Button::new(("server-person-kind", i))
            .xsmall()
            .label(t("server.person.kind"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for kind in Kind::ALL {
                    let (this, person) = (this.clone(), Person { kind, ..p.clone() });
                    let item = PopupMenuItem::new(kind_name(kind)).checked(p.kind == kind);
                    menu = menu.item(item.on_click(move |_, window, cx| {
                        let person = person.clone();
                        this.update(cx, |this, cx| this.change_on_server(person, window, cx))
                            .ok();
                    }));
                }
                menu
            })
    }

    // ------------------------------------------------------------------ the book

    fn book_there(&self, out: &mut Vec<AnyElement>) {
        let look = self.look;
        out.push(self.hint(t("server.book.help")).py_2().into_any_element());
        for l in &self.on_server.book {
            let who = l.person.map(|id| self.on_server.person_name(id));
            out.push(
                self.line()
                    .child(
                        div()
                            .w(px(130.))
                            .flex_none()
                            .text_color(look.text2)
                            .child(moment(l.at)),
                    )
                    .child(div().w(px(160.)).flex_none().child(who.unwrap_or_default()))
                    .child(
                        div()
                            .w(px(120.))
                            .flex_none()
                            .text_color(look.text3)
                            .child(l.address.clone()),
                    )
                    .child(div().flex_1().min_w_0().child(happened(&l.what, &l.about)))
                    .into_any_element(),
            );
        }
    }
}

/// A line of the server's book, in words.
fn happened(what: &str, about: &str) -> String {
    let key = match what {
        "signed_in" => "server.book.signed_in",
        "refused" => "server.book.refused",
        "own_password" => "server.book.own_password",
        "added_person" => "server.book.added_person",
        "changed_person" => "server.book.changed_person",
        "new_password" => "server.book.new_password",
        "made_admin" => "server.book.made_admin",
        "brought" => "server.book.brought",
        "took_away" => "server.book.took_away",
        "copied" => "server.book.copied",
        "team" => "server.book.team",
        "delivered" => "server.book.delivered",
        "resource_added" => "server.book.resource_added",
        "resource_changed" => "server.book.resource_changed",
        "resource_removed" => "server.book.resource_removed",
        "resource_brought" => "server.book.resource_brought",
        "resource_copied" => "server.book.resource_copied",
        "resource_restored" => "server.book.resource_restored",
        "resource_used" => "server.book.resource_used",
        "settings_changed" => "server.book.settings_changed",
        "backup" => "server.book.backup",
        "update" => "server.book.update",
        "no_update" => "server.book.no_update",
        "from_backup" => "server.book.from_backup",
        "restored" => "server.book.restored",
        "put_back" => "server.book.put_back",
        "deleted" => "server.book.deleted",
        "opened_again" => "server.book.opened_again",
        "forgot_person" => "server.book.forgot_person",
        "documents_added" => "server.book.documents_added",
        "documents_updated" => "server.book.documents_updated",
        "languages_added" => "server.book.languages_added",
        "document_renamed" => "server.book.document_renamed",
        "document_removed" => "server.book.document_removed",
        "document_put_back" => "server.book.document_put_back",
        "document_deleted" => "server.book.document_deleted",
        "version_deleted" => "server.book.version_deleted",
        "document_sliced" => "server.book.document_sliced",
        "tags_marked" => "server.book.tags_marked",
        "tags_taken_out" => "server.book.tags_taken_out",
        // of a newer server
        _ => return format!("{what}: {about}"),
    };
    tw(key, &[&about])
}

/// The documents that can be given to somebody, and their slices.
fn places(opened: &Opened) -> Vec<(i64, Option<String>)> {
    let mut out = Vec::new();
    for (document, slices) in &opened.slices {
        out.push((*document, None));
        out.extend(slices.iter().map(|s| (*document, Some(s.clone()))));
    }
    out
}
