// SPDX-License-Identifier: GPL-3.0-or-later
//! The library of OmegaQ's server: its TMs and term bases, and which of them a project uses.

use std::path::PathBuf;

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::InputState,
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Language,
    wire::{Brought, Linked, Look, Match, Opened, Pairs, Resource, Sort},
};
use omegaq_net::{Own, Server};

use crate::{
    editor::Editor,
    server::{OnServer, Sure},
    serverpage::Choice,
    texts::{language, t, tw},
    tmlist::moment,
};

/// The boxes for the library.
pub struct Boxes {
    /// Of a new one: its name and its two languages.
    new: [Entity<InputState>; 3],
    words: Entity<InputState>,
    /// Of the one that is shown: name, client, description.
    about: [Entity<InputState>; 3],
}

/// What the page shows of the library.
#[derive(Default)]
pub struct Shelves {
    pub boxes: Option<Boxes>,
    pub all: Vec<Resource>,
    pub sort: Sort,
    /// The one that is shown, some of its entries, and when it was another.
    pub shown: Option<i64>,
    pub pairs: Pairs,
    pub versions: Vec<i64>,
    /// What the project that is shown uses, by language.
    pub uses: Vec<(Language, Vec<Linked>)>,
    /// The matches of a segment that somebody has clicked.
    pub matches: Option<(i64, Vec<Match>)>,
    /// A project goes to the server without its TMs and term bases.
    pub without: bool,
}

fn sort_name(sort: Sort) -> String {
    t(match sort {
        Sort::Tm => "server.tm",
        Sort::Terms => "server.terms",
    })
}

fn path_of(id: i64, more: &str) -> String {
    format!("/library/{id}{more}")
}

/// What a project of the server uses for each of its languages.
pub fn uses_of(s: &Server, opened: &Opened) -> omegaq_core::Result<Vec<(Language, Vec<Linked>)>> {
    let of = |l: &Language| {
        let path = format!(
            "/projects/{}/languages/{}/library",
            opened.about.id,
            l.code()
        );
        Ok((l.clone(), s.get(&path)?))
    };
    opened.about.targets.iter().map(of).collect()
}

impl Shelves {
    fn one(&self) -> Option<&Resource> {
        self.all.iter().find(|r| Some(r.id) == self.shown)
    }
}

impl Boxes {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let mut plain = |key: &str| cx.new(|cx| InputState::new(window, cx).placeholder(t(key)));
        Self {
            new: [
                plain("server.library.name"),
                plain("server.library.from"),
                plain("server.library.to"),
            ],
            words: plain("server.library.words"),
            about: [
                plain("server.library.name"),
                plain("server.library.client"),
                plain("server.library.description"),
            ],
        }
    }

    pub fn words(&self) -> &Entity<InputState> {
        &self.words
    }
}

impl Editor {
    // ------------------------------------------------------------------ what is done

    pub fn read_library_there(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let then = |this: &mut Self, all, window: &mut Window, cx: &mut Context<Self>| {
            this.on_server.shelves.all = all;
            this.fill_about(window, cx);
            if this.on_server.shelves.one().is_some() {
                this.look_into(window, cx);
            }
        };
        let work = |s: &Server| s.get::<Vec<Resource>>("/library");
        self.with_server(work, then, window, cx);
    }

    /// The name and the languages that were typed for a new one; of what is not typed, what `own` says.
    fn typed_resource(
        &mut self,
        own: Option<&Own>,
        cx: &mut Context<Self>,
    ) -> Option<(String, [Language; 2])> {
        let boxes = self.on_server.shelves.boxes.as_ref()?;
        let [name, from, to] = boxes
            .new
            .each_ref()
            .map(|b| b.read(cx).value().trim().to_owned());
        let name = if name.is_empty() {
            own.map(Own::name).unwrap_or_default()
        } else {
            name
        };
        if name.is_empty() {
            self.say_bad(t("server.library.no_name"), cx);
            return None;
        }
        if from.is_empty() && to.is_empty() {
            let known = own.and_then(|o| o.languages.clone());
            if known.is_none() {
                self.say_bad(t("server.library.no_languages"), cx);
            }
            return Some((name, known?));
        }
        let from = self.tell(from.parse::<Language>(), cx)?;
        let to = self.tell(to.parse::<Language>(), cx)?;
        Some((name, [from, to]))
    }

    /// Shows a new one, and empties the boxes that it was made with.
    fn made_there(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(boxes) = &self.on_server.shelves.boxes {
            boxes.new[0].update(cx, |b, cx| b.set_value("", window, cx));
        }
        self.on_server.shelves.shown = Some(id);
        self.read_library_there(window, cx);
    }

    fn make_there(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((name, [source, target])) = self.typed_resource(None, cx) else {
            return;
        };
        let new = Resource {
            sort: self.on_server.shelves.sort,
            name,
            source: source.code().to_owned(),
            target: target.code().to_owned(),
            ..Resource::default()
        };
        let work = move |s: &Server| s.post::<Resource>("/library", &new);
        let then = |this: &mut Self, new: Resource, window: &mut Window, cx: &mut Context<Self>| {
            this.made_there(new.id, window, cx);
        };
        self.with_server(work, then, window, cx);
    }

    /// Makes one of the server out of a file of this computer.
    fn put_file_there(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let then =
            |this: &mut Self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>| {
                let Some(own) = files.first().map(|f| Own::of(f)) else {
                    return;
                };
                let Some(own) = this.tell(own, cx) else {
                    return;
                };
                let Some((name, languages)) = this.typed_resource(Some(&own), cx) else {
                    return;
                };
                let work = move |s: &Server| s.put_there(&own, &name, &languages);
                let then = |this: &mut Self,
                            (new, brought): (Resource, Brought),
                            window: &mut Window,
                            cx: &mut Context<Self>| {
                    this.say_brought(&brought, cx);
                    this.made_there(new.id, window, cx);
                };
                this.with_server(work, then, window, cx);
            };
        self.ask_files(t("server.library.file"), false, then, window, cx);
    }

    fn say_brought(&mut self, b: &Brought, cx: &mut Context<Self>) {
        let text = tw(
            "server.library.brought",
            &[&b.added, &b.replaced, &b.had, &b.left_out],
        );
        self.say(text, cx);
    }

    /// Puts the entries of a file in the one that is shown.
    fn bring_there(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, sort)) = self.on_server.shelves.one().map(|r| (r.id, r.sort)) else {
            return;
        };
        let then = move |this: &mut Self,
                         files: Vec<PathBuf>,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            let Some(own) = files.first().map(|f| Own::of(f)) else {
                return;
            };
            let Some(own) = this.tell(own, cx) else {
                return;
            };
            if own.sort != sort {
                return this.say_bad(tw("server.library.other_sort", &[&sort_name(sort)]), cx);
            }
            let work = move |s: &Server| s.bring(&own, id);
            let then =
                |this: &mut Self, b: Brought, window: &mut Window, cx: &mut Context<Self>| {
                    this.say_brought(&b, cx);
                    this.read_library_there(window, cx);
                };
            this.with_server(work, then, window, cx);
        };
        self.ask_files(t("server.library.file"), false, then, window, cx);
    }

    fn save_from_there(
        &mut self,
        format: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(r) = self.on_server.shelves.one().cloned() else {
            return;
        };
        let name = format!("{}.{format}", omegaq_core::files::file_name(&r.name));
        let folder = self.settings.recent.first();
        let folder = folder.and_then(|p| p.parent().map(std::path::Path::to_path_buf));
        let then =
            move |this: &mut Self, to: PathBuf, window: &mut Window, cx: &mut Context<Self>| {
                let (path, file) = (path_of(r.id, &format!("/file/{format}")), to.clone());
                let then = move |this: &mut Self, (), _: &mut Window, cx: &mut Context<Self>| {
                    this.say(tw("server.project.copied", &[&to.display()]), cx);
                };
                this.with_server(move |s| s.fetch_file(&path, &file), then, window, cx);
            };
        self.ask_new_file(&folder.unwrap_or_default(), &name, then, window, cx);
    }

    /// Reads some entries of the one that is shown, those with the words of the box.
    pub fn look_into(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shelves = &self.on_server.shelves;
        let (Some(id), Some(boxes)) = (shelves.shown, &shelves.boxes) else {
            return;
        };
        let look = Look {
            words: boxes.words.read(cx).value().to_string(),
            from: 0,
        };
        let work = move |s: &Server| {
            let pairs: Pairs = s.post(&path_of(id, "/look"), &look)?;
            Ok((pairs, s.get::<Vec<i64>>(&path_of(id, "/versions"))?))
        };
        let then = |this: &mut Self, (pairs, versions), _: &mut Window, _: &mut Context<Self>| {
            let shelves = &mut this.on_server.shelves;
            (shelves.pairs, shelves.versions) = (pairs, versions);
        };
        self.with_server(work, then, window, cx);
    }

    fn show_resource(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let shelves = &mut self.on_server.shelves;
        shelves.shown = (shelves.shown != Some(id)).then_some(id);
        shelves.pairs = Pairs::default();
        if let (Some(_), Some(boxes)) = (shelves.shown, &shelves.boxes) {
            boxes.words.update(cx, |b, cx| b.set_value("", window, cx));
            self.fill_about(window, cx);
            self.look_into(window, cx);
        }
        cx.notify();
    }

    /// Puts what is said about the one that is shown in its boxes.
    fn fill_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shelves = &self.on_server.shelves;
        let (Some(r), Some(boxes)) = (shelves.one(), &shelves.boxes) else {
            return;
        };
        let texts = [&r.name, &r.client, &r.description].map(Clone::clone);
        for (b, text) in boxes.about.iter().zip(texts) {
            b.update(cx, |b, cx| b.set_value(text, window, cx));
        }
    }

    fn change_resource(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shelves = &self.on_server.shelves;
        let (Some(r), Some(boxes)) = (shelves.one(), &shelves.boxes) else {
            return;
        };
        let [name, client, description] = boxes
            .about
            .each_ref()
            .map(|b| b.read(cx).value().to_string());
        let new = Resource {
            name,
            client,
            description,
            ..r.clone()
        };
        let work = move |s: &Server| s.put::<Resource>(&path_of(new.id, ""), &new);
        let then = |this: &mut Self, _, window: &mut Window, cx: &mut Context<Self>| {
            this.say(t("server.library.kept"), cx);
            this.read_library_there(window, cx);
        };
        self.with_server(work, then, window, cx);
    }

    fn take_from_library(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_sure(Sure::Resource(id), cx) {
            return;
        }
        let then = |this: &mut Self, (), window: &mut Window, cx: &mut Context<Self>| {
            this.on_server.shelves.shown = None;
            this.read_library_there(window, cx);
        };
        self.with_server(move |s| s.delete(&path_of(id, "")), then, window, cx);
    }

    fn restore_there(&mut self, at: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.on_server.shelves.shown else {
            return;
        };
        let work = move |s: &Server| {
            s.post::<serde_json::Value>(&path_of(id, &format!("/versions/{at}")), &())
        };
        let then = move |this: &mut Self, _, window: &mut Window, cx: &mut Context<Self>| {
            this.say(tw("server.library.restored", &[&moment(at)]), cx);
            this.read_library_there(window, cx);
        };
        self.with_server(work, then, window, cx);
    }

    /// Says what the project uses for a language: `None` takes it out.
    fn link_there(
        &mut self,
        to: Language,
        id: i64,
        writes: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.on_server.opened.as_ref().map(|o| o.about.id) else {
            return;
        };
        let language = to.clone();
        let work = move |s: &Server| {
            if let Some(writes) = writes {
                return s.link(project, &language, id, writes);
            }
            let place = format!("/projects/{project}/languages/{}/library", language.code());
            s.delete(&format!("{place}/{id}"))?;
            s.get(&place)
        };
        let then = move |this: &mut Self, all, _: &mut Window, _: &mut Context<Self>| {
            let mut uses = this.on_server.shelves.uses.iter_mut();
            if let Some((_, uses)) = uses.find(|(l, _)| *l == to) {
                *uses = all;
            }
            this.on_server.shelves.matches = None;
        };
        self.with_server(work, then, window, cx);
    }

    /// Shows what the project and its TMs have for a segment.
    pub fn matches_there(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let page = &mut self.on_server;
        if page
            .shelves
            .matches
            .as_ref()
            .is_some_and(|(of, _)| *of == id)
        {
            page.shelves.matches = None;
            return cx.notify();
        }
        let (Some(opened), Some(shown)) = (&page.opened, &page.shown) else {
            return;
        };
        let path = format!(
            "/projects/{}/documents/{}/{}/{id}/matches",
            opened.about.id,
            shown.document,
            shown.language.code()
        );
        let then = move |this: &mut Self, all, _: &mut Window, _: &mut Context<Self>| {
            this.on_server.shelves.matches = Some((id, all));
        };
        self.with_server(move |s| s.get::<Vec<Match>>(&path), then, window, cx);
    }

    // ------------------------------------------------------------------ how it looks

    pub fn library_there(&self, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let look = self.look;
        let (page, shelves) = (&self.on_server, &self.on_server.shelves);
        let Some(boxes) = &shelves.boxes else {
            return;
        };
        let sorts = [Sort::Tm, Sort::Terms].into_iter().enumerate();
        let sorts: Vec<Choice> = sorts
            .map(|(i, s)| {
                let set = |page: &mut OnServer, i: usize| {
                    page.shelves.sort = if i == 0 { Sort::Tm } else { Sort::Terms };
                };
                (sort_name(s), shelves.sort == s, set as fn(&mut _, _), i)
            })
            .collect();
        let [name, from, to] = &boxes.new;
        out.push(
            self.hint(t("server.library.help"))
                .pt_2()
                .into_any_element(),
        );
        out.push(
            div()
                .pt_2()
                .pb_2()
                .flex()
                .items_center()
                .gap_2()
                .child(self.choose_one("server-sort", sort_name(shelves.sort), sorts, cx))
                .child(self.box_of(name, "server.library.name", 200.))
                .child(self.box_of(from, "server.library.from", 90.))
                .child(self.box_of(to, "server.library.to", 90.))
                .child(
                    Button::new("server-make")
                        .small()
                        .primary()
                        .label(t("server.library.make"))
                        .disabled(page.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.make_there(window, cx))),
                )
                .child(
                    Button::new("server-put-file")
                        .small()
                        .label(t("server.library.put"))
                        .disabled(page.busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.put_file_there(window, cx);
                        })),
                )
                .into_any_element(),
        );
        if shelves.all.is_empty() && !page.busy {
            let none = div().text_color(look.text2).child(t("server.library.none"));
            out.push(none.into_any_element());
        }
        for r in &shelves.all {
            let (id, on) = (r.id, shelves.shown == Some(r.id));
            let cell = |wide: f32, text: String| {
                div()
                    .w(px(wide))
                    .flex_none()
                    .text_color(look.text2)
                    .child(text)
            };
            out.push(
                self.line()
                    .id(("server-resource", usize::try_from(id).unwrap_or_default()))
                    .role(gpui_kit::Role::Row)
                    .aria_label(r.name.clone())
                    .px_2()
                    .cursor_pointer()
                    .when(on, |d| d.bg(look.selected))
                    .hover(|d| d.bg(look.raised))
                    .child(div().flex_1().min_w_0().child(r.name.clone()))
                    .child(cell(80., sort_name(r.sort)))
                    .child(cell(120., format!("{} > {}", r.source, r.target)))
                    .child(cell(120., tw("server.library.entries", &[&r.entries])))
                    .child(cell(130., tw("server.library.used", &[&r.used])))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_resource(id, window, cx);
                    }))
                    .into_any_element(),
            );
            if on {
                self.resource_there(r, boxes, out, cx);
            }
        }
    }

    /// The one that is shown: what is said about it, what can be done, and some of its entries.
    fn resource_there(
        &self,
        r: &Resource,
        boxes: &Boxes,
        out: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let look = self.look;
        let (page, shelves) = (&self.on_server, &self.on_server.shelves);
        let id = r.id;
        let sure = page.sure == Some(Sure::Resource(id));
        let [name, client, description] = &boxes.about;
        out.push(
            div()
                .pt_2()
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .child(self.box_of(name, "server.library.name", 200.))
                .child(self.box_of(client, "server.library.client", 130.))
                .child(self.box_of(description, "server.library.description", 270.))
                .child(
                    Button::new("server-resource-keep")
                        .small()
                        .label(t("server.library.keep"))
                        .disabled(page.busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.change_resource(window, cx);
                        })),
                )
                .into_any_element(),
        );
        out.push(
            div()
                .py_2()
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("server-bring")
                        .small()
                        .label(t("server.library.bring"))
                        .disabled(page.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.bring_there(window, cx))),
                )
                .child(self.formats_menu(r, cx))
                .when(!shelves.versions.is_empty(), |d| {
                    d.child(self.versions_menu(cx))
                })
                .child(
                    Button::new("server-take-resource")
                        .small()
                        .label(t(if sure {
                            "server.sure"
                        } else {
                            "server.library.remove"
                        }))
                        .disabled(page.busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.take_from_library(id, window, cx);
                        })),
                )
                .child(div().flex_1())
                .child(self.hint(tw("server.library.by", &[&r.added_by, &moment(r.added)])))
                .into_any_element(),
        );
        let shown = shelves.pairs.rows.len();
        out.push(
            div()
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .child(self.box_of(&boxes.words, "server.library.words", 300.))
                .child(self.hint(tw("server.library.shown", &[&shown, &shelves.pairs.all])))
                .into_any_element(),
        );
        for p in &shelves.pairs.rows {
            let about = [&p.by, &p.at, &p.note].map(String::as_str);
            let about: Vec<&str> = about.into_iter().filter(|s| !s.is_empty()).collect();
            out.push(
                self.line()
                    .items_start()
                    .mx_2()
                    .child(div().flex_1().min_w_0().child(p.source.clone()))
                    .child(div().flex_1().min_w_0().child(p.target.clone()))
                    .child(
                        div()
                            .w(px(180.))
                            .flex_none()
                            .text_size(px(11.))
                            .text_color(look.text3)
                            .child(about.join(", ")),
                    )
                    .into_any_element(),
            );
        }
        out.push(div().pb_3().into_any_element());
    }

    fn formats_menu(&self, r: &Resource, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (this, formats) = (cx.entity().downgrade(), r.sort.formats());
        Button::new("server-save-resource")
            .small()
            .label(t("server.library.save"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for format in formats {
                    let this = this.clone();
                    let item = PopupMenuItem::new(format!(".{format}"));
                    menu = menu.item(item.on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| this.save_from_there(format, window, cx))
                            .ok();
                    }));
                }
                menu
            })
    }

    fn versions_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (this, all) = (
            cx.entity().downgrade(),
            self.on_server.shelves.versions.clone(),
        );
        Button::new("server-versions")
            .small()
            .label(t("server.library.versions"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for at in &all {
                    let (this, at) = (this.clone(), *at);
                    let item = PopupMenuItem::new(tw("server.library.back_to", &[&moment(at)]));
                    menu = menu.item(item.on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| this.restore_there(at, window, cx))
                            .ok();
                    }));
                }
                menu
            })
    }

    /// The TMs and term bases of the project that is shown.
    pub fn uses_there(&self, opened: &Opened, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let look = self.look;
        let manager = opened.about.manager;
        let shelves = &self.on_server.shelves;
        if !manager && shelves.uses.iter().all(|(_, l)| l.is_empty()) {
            return;
        }
        out.push(self.heading(t("server.uses")).into_any_element());
        for (n, (to, all)) in shelves.uses.iter().enumerate() {
            for (i, l) in all.iter().enumerate() {
                let key = n * 1000 + i;
                let (id, on, sort) = (l.id, l.writes, l.sort);
                let writes = t(match sort {
                    Sort::Tm => "server.uses.confirmed",
                    Sort::Terms => "server.uses.new_terms",
                });
                let (for_box, for_button) = (to.clone(), to.clone());
                out.push(
                    self.line()
                        .child(div().w(px(150.)).flex_none().child(language(to.code())))
                        .child(div().flex_1().min_w_0().child(l.name.clone()))
                        .child(
                            div()
                                .w(px(80.))
                                .flex_none()
                                .text_color(look.text2)
                                .child(sort_name(sort)),
                        )
                        .when(!manager && on, |d| {
                            d.child(div().text_color(look.text2).child(writes.clone()))
                        })
                        .when(manager, |d| {
                            d.child(
                                div().w(px(230.)).flex_none().child(
                                    Checkbox::new(("server-writes", key))
                                        .label(writes)
                                        .checked(on)
                                        .on_change(cx.listener(
                                            move |this, on: &bool, window, cx| {
                                                let to = for_box.clone();
                                                this.link_there(to, id, Some(*on), window, cx);
                                            },
                                        )),
                                ),
                            )
                            .child(
                                Button::new(("server-unlink", key))
                                    .xsmall()
                                    .ghost()
                                    .label(t("server.give.remove"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.link_there(for_button.clone(), id, None, window, cx);
                                    })),
                            )
                        })
                        .into_any_element(),
                );
            }
        }
        if manager {
            let menus: Vec<_> = shelves
                .uses
                .iter()
                .enumerate()
                .map(|(n, (to, all))| self.use_menu(n, &opened.about.source, to, all, cx))
                .collect();
            out.push(
                div()
                    .py_2()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(menus)
                    .into_any_element(),
            );
        }
    }

    /// What the library has for a language and the project does not use yet.
    fn use_menu(
        &self,
        n: usize,
        source: &str,
        to: &Language,
        used: &[Linked],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.entity().downgrade();
        let is = |code: &str, l: &Language| code.parse::<Language>().is_ok_and(|c| c.same_base(l));
        let from: Option<Language> = source.parse().ok();
        let all = self.on_server.shelves.all.iter().filter(|r| {
            is(&r.target, to)
                && from.as_ref().is_some_and(|f| is(&r.source, f))
                && !used.iter().any(|l| l.id == r.id)
        });
        let all: Vec<(i64, String)> = all
            .map(|r| (r.id, format!("{} ({})", r.name, sort_name(r.sort))))
            .collect();
        let to = to.clone();
        Button::new(("server-use", n))
            .small()
            .label(tw("server.uses.add", &[&language(to.code())]))
            .disabled(all.is_empty())
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for (id, name) in &all {
                    let (this, id, to) = (this.clone(), *id, to.clone());
                    let item = PopupMenuItem::new(name.clone());
                    menu = menu.item(item.on_click(move |_, window, cx| {
                        let to = to.clone();
                        this.update(cx, |this, cx| {
                            this.link_there(to, id, Some(false), window, cx)
                        })
                        .ok();
                    }));
                }
                menu.scrollable(true).max_h(px(400.))
            })
    }

    /// The matches of a segment, below it.
    pub fn matches_of(&self, id: i64) -> Vec<AnyElement> {
        let look = self.look;
        let all = self.on_server.shelves.matches.as_ref();
        let Some((_, all)) = all.filter(|(of, _)| *of == id) else {
            return Vec::new();
        };
        if all.is_empty() {
            return vec![
                self.hint(t("server.matches.none"))
                    .pl(px(48.))
                    .into_any_element(),
            ];
        }
        let own = t("server.matches.project");
        all.iter()
            .map(|m| {
                let from = if m.from.is_empty() { &own } else { &m.from };
                div()
                    .pl(px(48.))
                    .py_1()
                    .flex()
                    .items_start()
                    .gap_2()
                    .text_size(px(12.))
                    .text_color(look.text2)
                    .child(div().w(px(40.)).flex_none().child(format!("{}%", m.rate)))
                    .child(div().flex_1().min_w_0().child(m.source.clone()))
                    .child(div().flex_1().min_w_0().child(m.target.clone()))
                    .child(
                        div()
                            .w(px(150.))
                            .flex_none()
                            .text_color(look.text3)
                            .child(from.clone()),
                    )
                    .into_any_element()
            })
            .collect()
    }
}
