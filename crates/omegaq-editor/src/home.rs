// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of the project: how far each language and each document is, languages to add, and documents to rename,
//! take out and put back.

use std::collections::HashMap;

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Language,
    library::{Making, Template},
    project::{Choices, Details, DocumentId, Growth, Removed, Stand},
};

use crate::{
    commands::Command,
    dashboard::{growth_told, read_moment},
    editor::{Editor, Page},
    platforms::PlatformRows,
    side::time,
    start::{languages, names},
    texts::{language, t, tw},
    tmlist::moment,
    wizard::made_words,
};

/// A second press on a button that takes something away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sure {
    Remove(DocumentId),
    Delete(DocumentId),
}

pub struct HomePage {
    /// Whose documents are listed.
    language: Language,
    stands: Vec<(Language, HashMap<DocumentId, Stand>)>,
    removed: Vec<Removed>,
    /// Documents that have earlier versions.
    versions: Vec<DocumentId>,
    adding: Entity<InputState>,
    /// New languages get a TM and a term base each.
    with_resources: bool,
    /// Client, subject, domain and description.
    details: [Entity<InputState>; 4],
    deadline: Entity<InputState>,
    /// How many words there are and were, once the page asked.
    growth: Option<Growth>,
    pub platforms: PlatformRows,
    /// Goes up each time they change.
    pub platforms_kept: u64,
    _typed: Vec<Subscription>,
    renaming: Option<(DocumentId, Entity<InputState>, Subscription)>,
    sure: Option<Sure>,
}

/// How wide the columns with numbers are.
const COLUMN: Pixels = px(76.);

impl Editor {
    pub fn begin_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let language = o.work.language().clone();
        let adding =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("project.languages.type")));
        let platforms = o.work.platforms().to_vec();
        let o_deadline = o.work.deadline();
        let details = o.work.details();
        let d = self.tell(details, cx).unwrap_or_default();
        let details = [d.client, d.subject, d.domain, d.description]
            .map(|text| cx.new(|cx| InputState::new(window, cx).default_value(text)));
        let typed = cx.subscribe_in(&adding, window, |this, _, e: &InputEvent, window, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.add_languages(window, cx);
            }
            cx.notify();
        });
        let deadline = o_deadline.map(moment).unwrap_or_default();
        let deadline = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("details.deadline.example"))
                .default_value(deadline)
        });
        let mut all = vec![typed];
        all.push(cx.subscribe(&deadline, |this, state, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                let text = state.read(cx).value().trim().to_owned();
                let at = read_moment(&text);
                if (text.is_empty() || at.is_some())
                    && let Some(o) = &mut this.open
                {
                    let done = o.work.set_deadline(at);
                    this.tell(done, cx);
                }
                cx.notify();
            }
        }));
        for state in &details {
            all.push(cx.subscribe(state, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.keep_details(cx);
                }
            }));
        }
        let platforms = PlatformRows::new(&platforms, window, cx);
        self.home = Some(HomePage {
            platforms,
            platforms_kept: 0,
            deadline,
            growth: None,
            language,
            stands: Vec::new(),
            removed: Vec::new(),
            versions: Vec::new(),
            adding,
            with_resources: self.settings.new_tms.new || self.settings.new_terms.new,
            details,
            _typed: all,
            renaming: None,
            sure: None,
        });
        self.renew_home(cx);
    }

    fn keep_details(&mut self, cx: &mut Context<Self>) {
        let (Some(o), Some(home)) = (&mut self.open, &self.home) else {
            return;
        };
        let [client, subject, domain, description] = home
            .details
            .each_ref()
            .map(|s| s.read(cx).value().to_string());
        let done = o.work.set_details(&Details {
            client,
            subject,
            domain,
            description,
        });
        self.tell(done, cx);
    }

    /// Reads again how far everything is.
    fn renew_home(&mut self, cx: &mut Context<Self>) {
        let (Some(o), Some(home)) = (&mut self.open, &mut self.home) else {
            return;
        };
        let read = o
            .work
            .stands()
            .and_then(|stands| Ok((stands, o.work.removed()?)))
            .and_then(|read| o.work.count_words().map(|()| read));
        let growth = o.work.overview().ok().map(|o| o.growth);
        let documents = o.work.documents().iter().map(|d| d.id);
        let some = |d: &DocumentId| o.work.versions(*d).is_ok_and(|v| !v.is_empty());
        let versions = documents.filter(some).collect();
        home.sure = None;
        home.renaming = None;
        if let Some((stands, removed)) = self.tell(read, cx)
            && let Some(home) = &mut self.home
        {
            (home.stands, home.removed) = (stands, removed);
            home.versions = versions;
            home.growth = growth;
        }
        cx.notify();
    }

    /// The documents are other ones, or have other names: whatever has a list of segments makes it again.
    pub fn other_documents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.documents_changed(window, cx);
    }

    fn documents_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quality = None;
        self.analysis = None;
        if let Some(r) = &mut self.replacer {
            r.drop_list();
        }
        if let Some(o) = &mut self.open {
            o.active = 0;
            o.matches.other_rows();
        }
        self.rows_changed(Some(0), window, cx);
        self.load_matches(cx);
        self.renew_home(cx);
    }

    fn add_languages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(home)) = (&mut self.open, &self.home) else {
            return;
        };
        let state = home.adding.clone();
        let done = languages(&state.read(cx).value()).and_then(|all| o.work.add_languages(&all));
        let Some(added) = self.tell(done, cx) else {
            return;
        };
        let Some(first) = added.first() else {
            return self.say_bad(t("project.languages.none"), cx);
        };
        let of = |l: &omegaq_core::project::NewLanguage| {
            let name = language(l.language.code());
            match l.translations {
                0 => name,
                n => tw("project.languages.with", &[&name, &n]),
            }
        };
        let said: Vec<String> = added.iter().map(of).collect();
        let mut wrong = Vec::new();
        let mut said = vec![tw("project.languages.added", &[&said.join(", ")])];
        if self.home.as_ref().is_some_and(|h| h.with_resources) {
            let codes: Vec<Language> = added.iter().map(|l| l.language.clone()).collect();
            let library = self.library();
            let (tms, terms) = (
                self.settings.new_tms.clone(),
                self.settings.new_terms.clone(),
            );
            // both, when the last new project had neither
            let both = !tms.new && !terms.new;
            let new = |m: Making| Making {
                new: m.new || both,
                ..m
            };
            let done = self.open.as_mut().map(|o| {
                let template = Template {
                    details: o.work.details()?,
                    tms: new(tms),
                    terms: new(terms),
                    ..Template::default()
                };
                o.work.resources(&template, &library, &codes)
            });
            if let Some(done) = done.and_then(|d| self.tell(d, cx)) {
                said.extend(made_words(&done.made));
                wrong = done.wrong;
            }
        }
        if let Some(home) = &mut self.home {
            home.language = first.language.clone();
        }
        state.update(cx, |s, cx| s.set_value("", window, cx));
        self.renew_home(cx);
        self.say_all(said, &wrong, cx);
    }

    fn begin_renaming_document(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let documents = self.open.as_ref().map(|o| o.work.documents());
        let old = documents.and_then(|all| all.iter().find(|d| d.id == id));
        let (Some(old), Some(home)) = (old.map(|d| d.name.clone()), &mut self.home) else {
            return;
        };
        let state = cx.new(|cx| InputState::new(window, cx).default_value(old));
        state.update(cx, |s, cx| s.focus(window, cx));
        let subscription = cx.subscribe_in(
            &state,
            window,
            move |this, state, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } => {
                    let name = state.read(cx).value().to_string();
                    let Some(o) = &mut this.open else {
                        return;
                    };
                    let done = o.work.rename_document(id, &name);
                    if this.tell(done, cx).is_some() {
                        this.documents_changed(window, cx);
                    }
                }
                InputEvent::Blur => {
                    if let Some(home) = &mut this.home {
                        home.renaming = None;
                    }
                    cx.notify();
                }
                _ => {}
            },
        );
        home.sure = None;
        home.renaming = Some((id, state, subscription));
        cx.notify();
    }

    /// Does what the second press on a button asks for; the first one only asks.
    fn sure(&mut self, sure: Sure, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(home)) = (&mut self.open, &mut self.home) else {
            return;
        };
        if home.sure != Some(sure) {
            home.sure = Some(sure);
            return cx.notify();
        }
        home.sure = None;
        match sure {
            Sure::Remove(id) => {
                let done = o.work.remove_document(id);
                if self.tell(done, cx).is_some() {
                    self.documents_changed(window, cx);
                }
            }
            Sure::Delete(id) => {
                let done = o.work.delete_document(id);
                self.tell(done, cx);
                self.renew_home(cx);
            }
        }
    }

    fn put_back(&mut self, id: DocumentId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.put_back_document(id);
        if self.tell(done, cx).is_some() {
            self.documents_changed(window, cx);
        }
    }

    // ------------------------------------------------------------------ the page

    pub fn home_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let (Some(o), Some(home)) = (&self.open, &self.home) else {
            return div().into_any_element();
        };
        let source = language(o.work.source_language().code());
        let about = tw("project.about", &[&source, &o.work.path().display()]);
        let keys = ["client", "subject", "domain", "description"];
        let details = home.details.iter().zip(keys).map(|(state, key)| {
            let name = t(&format!("details.{key}"));
            div()
                .w(px(190.))
                .child(div().text_color(self.look.text2).child(name.clone()))
                .child(Input::new(state).small().aria_label(name))
        });
        let details: Vec<_> = details.collect();
        let mut parts = vec![
            div()
                .pt_2()
                .flex()
                .gap_3()
                .children(details)
                .into_any_element(),
            self.deadline_part(home, cx),
            self.heading(t("project.languages")).into_any_element(),
        ];
        parts.extend(self.languages_part(home, cx));
        let name = language(home.language.code());
        parts.push(
            self.heading(tw("project.documents", &[&name]))
                .into_any_element(),
        );
        parts.extend(self.documents_part(home, cx));
        parts.extend(self.removed_part(home, cx));
        parts.extend(self.growth_part(home, cx));
        parts.extend(self.platforms_part(&home.platforms, cx));
        parts.push(self.heading(t("roles.title")).into_any_element());
        parts.push(
            Checkbox::new("open-to-earlier")
                .label(t("roles.open"))
                .checked(o.work.open_to_earlier())
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    let done = this.open.as_mut().map(|o| o.work.set_open_to_earlier(*on));
                    if let Some(done) = done {
                        this.tell(done, cx);
                    }
                    cx.notify();
                }))
                .into_any_element(),
        );
        parts.push(self.hint(t("roles.open.help")).into_any_element());
        parts.push(
            Checkbox::new("lqa-corrects")
                .label(t("roles.lqa"))
                .checked(o.work.lqa().corrects)
                .on_change(cx.listener(|this, on: &bool, _, cx| this.let_lqa_correct(*on, cx)))
                .into_any_element(),
        );
        parts.push(self.hint(t("roles.lqa.help")).into_any_element());
        parts.push(self.heading(t("template.title")).into_any_element());
        parts.push(
            self.hint(t("project.template.help"))
                .pb_2()
                .into_any_element(),
        );
        parts.push(self.template_saver(cx).into_any_element());
        self.framed_page(o.work.name().to_owned(), about, parts, cx)
            .into_any_element()
    }

    fn deadline_part(&self, home: &HomePage, cx: &mut Context<Self>) -> AnyElement {
        let text = home.deadline.read(cx).value().trim().to_owned();
        let bad = !text.is_empty() && read_moment(&text).is_none();
        div()
            .pt_3()
            .w(px(190.))
            .child(
                div()
                    .text_color(self.look.text2)
                    .child(t("details.deadline")),
            )
            .child(
                Input::new(&home.deadline)
                    .small()
                    .aria_label(t("details.deadline")),
            )
            .when(bad, |d| {
                d.child(
                    self.hint(t("details.deadline.bad"))
                        .text_color(self.look.error_text),
                )
            })
            .into_any_element()
    }

    /// How many words the project has, and how that changed.
    fn growth_part(&self, home: &HomePage, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(growth) = &home.growth else {
            return Vec::new();
        };
        let mut out = vec![
            self.heading(t("growth.title")).into_any_element(),
            div().child(growth_told(growth)).into_any_element(),
            self.hint(t("growth.help")).into_any_element(),
        ];
        out.extend(self.changes_of_words(growth));
        out.push(
            div()
                .pt_2()
                .flex()
                .child(
                    Button::new("count-from-now")
                        .small()
                        .label(t("growth.from_now"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(o) = &mut this.open {
                                let done = o.work.count_from_now();
                                this.tell(done, cx);
                                this.renew_home(cx);
                            }
                        })),
                )
                .into_any_element(),
        );
        out
    }

    /// A line of numbers under each other, after a name.
    fn home_line(&self, first: AnyElement, cells: [String; 6]) -> Div {
        let cell = |text: String| {
            div()
                .w(COLUMN)
                .flex_none()
                .text_right()
                .text_color(self.look.text2)
                .child(text)
        };
        div()
            .py(px(5.))
            .border_b_1()
            .border_color(self.look.border)
            .flex()
            .items_center()
            .child(div().flex_1().min_w_0().pr_2().child(first))
            .children(cells.map(cell))
    }

    fn home_heads(&self, first: String) -> AnyElement {
        let heads = [
            "segments",
            "words",
            "translated",
            "translator",
            "reviewer1",
            "reviewer2",
        ];
        let first = div().text_color(self.look.text2).child(first);
        let heads = heads.map(|h| t(&format!("project.head.{h}")));
        self.home_line(first.into_any_element(), heads)
            .into_any_element()
    }

    fn languages_part(&self, home: &HomePage, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(o) = &self.open else {
            return Vec::new();
        };
        let look = self.look;
        let documents = o.work.documents();
        let mut out = vec![self.home_heads(String::new())];
        for (i, (l, stands)) in home.stands.iter().enumerate() {
            let mut all = Stand::default();
            let of = documents.iter().filter_map(|d| stands.get(&d.id));
            of.for_each(|s| all.add(s));
            let words = documents
                .iter()
                .map(|d| o.work.words_of(l, d.id))
                .sum::<usize>();
            let chosen = *l == home.language;
            let code = l.clone();
            let name = div()
                .id(("home-language", i))
                .role(gpui_kit::Role::Button)
                .aria_label(language(l.code()))
                .cursor_pointer()
                .when(chosen, |d| {
                    d.font_weight(FontWeight::SEMIBOLD).text_color(look.accent)
                })
                .hover(|d| d.text_color(look.accent))
                .child(language(l.code()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(home) = &mut this.home {
                        home.language = code.clone();
                    }
                    cx.notify();
                }));
            out.push(
                self.home_line(name.into_any_element(), cells(&all, words))
                    .into_any_element(),
            );
        }
        let typed = home.adding.read(cx).value();
        out.push(
            div()
                .pt_2()
                .flex()
                .gap_2()
                .items_center()
                .child(
                    div().w(px(300.)).child(
                        Input::new(&home.adding)
                            .small()
                            .aria_label(t("project.languages.type")),
                    ),
                )
                .child(Self::language_list("home-pick", &home.adding, true))
                .child(
                    Button::new("home-add")
                        .small()
                        .label(t("project.languages.add"))
                        .disabled(typed.trim().is_empty())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.add_languages(window, cx)),
                        ),
                )
                .into_any_element(),
        );
        out.push(
            self.hint(if typed.trim().is_empty() {
                t("project.languages.help")
            } else {
                names(&typed)
            })
            .pt_1()
            .into_any_element(),
        );
        out.push(
            div()
                .pt_1()
                .child(
                    Checkbox::new("with-resources")
                        .label(t("project.languages.resources"))
                        .checked(home.with_resources)
                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                            if let Some(home) = &mut this.home {
                                home.with_resources = *on;
                            }
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        out
    }

    fn documents_part(&self, home: &HomePage, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(o) = &self.open else {
            return Vec::new();
        };
        let look = self.look;
        let stands = home.stands.iter().find(|(l, _)| *l == home.language);
        let mut out = vec![self.home_heads(String::new())];
        for (i, d) in o.work.documents().iter().enumerate() {
            let id = d.id;
            let stand = stands.and_then(|(_, s)| s.get(&id)).copied();
            let naming = home.renaming.as_ref().filter(|(n, ..)| *n == id);
            let sure = home.sure == Some(Sure::Remove(id));
            let small = |name: &'static str, key: &str| {
                Button::new((name, i)).ghost().xsmall().label(t(key))
            };
            let name = match naming {
                Some((_, state, _)) => {
                    let field = Input::new(state).small().aria_label(t("project.name"));
                    div().child(field).into_any_element()
                }
                None => {
                    let to = home.language.clone();
                    div()
                        .id(("home-document", i))
                        .role(gpui_kit::Role::Button)
                        .aria_label(tw("project.open", &[&d.name]))
                        .cursor_pointer()
                        .hover(|d| d.text_color(look.accent))
                        .child(d.name.clone())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.page = Page::Grid;
                            this.home = None;
                            this.show_document(i, to.clone(), window, cx);
                        }))
                        .into_any_element()
                }
            };
            let first = div()
                .child(name)
                .when(naming.is_none(), |row| {
                    row.child(
                        div()
                            .flex()
                            .ml(px(-4.))
                            .child(small("home-rename", "project.rename").on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.begin_renaming_document(id, window, cx);
                                },
                            )))
                            .child(small("home-update", "project.update").on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.ask_newer(Some(id), Choices::default(), window, cx);
                                },
                            )))
                            .child(small("home-slices", "project.slices").on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.cut_document(Some(i), window, cx);
                                },
                            )))
                            .when(home.versions.contains(&id), |d| {
                                d.child(small("home-versions", "project.versions").on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        this.show_versions(id, window, cx);
                                    }),
                                ))
                            })
                            .child(
                                small(
                                    "home-remove",
                                    if sure {
                                        "project.remove.sure"
                                    } else {
                                        "project.remove"
                                    },
                                )
                                .when(sure, |b| b.danger())
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.sure(Sure::Remove(id), window, cx);
                                    },
                                )),
                            ),
                    )
                })
                .into_any_element();
            let cells = cells(
                &stand.unwrap_or_default(),
                o.work.words_of(&home.language, id),
            );
            out.push(self.home_line(first, cells).into_any_element());
        }
        out.push(
            div()
                .pt_2()
                .flex()
                .child(
                    Button::new("home-files")
                        .small()
                        .label(Command::AddDocuments.short())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.run(Command::AddDocuments, window, cx);
                        })),
                )
                .into_any_element(),
        );
        out
    }

    fn removed_part(&self, home: &HomePage, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if home.removed.is_empty() {
            return Vec::new();
        }
        let look = self.look;
        let mut out = vec![
            self.heading(t("project.removed")).into_any_element(),
            self.hint(t("project.removed.help")).into_any_element(),
        ];
        for (i, d) in home.removed.iter().enumerate() {
            let id = d.id;
            let sure = home.sure == Some(Sure::Delete(id));
            let key = if sure {
                "project.delete.sure"
            } else {
                "project.delete"
            };
            out.push(
                div()
                    .py(px(5.))
                    .border_b_1()
                    .border_color(look.border)
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(d.name.clone()))
                    .child(div().text_color(look.text3).child(time(d.at)))
                    .child(
                        Button::new(("home-back", i))
                            .small()
                            .label(t("project.put_back"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.put_back(id, window, cx);
                            })),
                    )
                    .child(
                        Button::new(("home-delete", i))
                            .small()
                            .label(t(key))
                            .when(sure, |b| b.danger())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.sure(Sure::Delete(id), window, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        out
    }
}

/// Segments, words, and how much is translated and confirmed at each step.
fn cells(stand: &Stand, words: usize) -> [String; 6] {
    let of = |n: usize| tw("project.percent", &[&(n * 100 / stand.segments.max(1))]);
    let [t, r1, r2] = stand.confirmed;
    [
        stand.segments.to_string(),
        words.to_string(),
        of(stand.translated),
        of(t),
        of(r1),
        of(r2),
    ]
}
