// SPDX-License-Identifier: GPL-3.0-or-later
//! New versions of documents: what would change is shown first, with the choices of what happens to the work; and the
//! earlier versions of a document.

use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
        radio::{Radio, RadioGroup},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Error, Language, Result,
    actions::When,
    formats::{Options, read_file},
    message::text,
    project::{Choices, DocumentId, Fate, Sums, Takes, Update, Version},
};

use crate::{
    editor::{Editor, Page},
    pages::Coming,
    side::time,
    terms::file_name,
    texts::{language, t, tw},
    tmlist::moment,
};

/// A file that is a new version of a document.
struct Newer {
    path: PathBuf,
    /// What is in it, as it was when it was chosen.
    bytes: Result<Vec<u8>>,
    /// It is a version that the project keeps, and not a file on the disk.
    kept: bool,
    /// Of which one; nobody knows yet if it is `None`.
    document: Option<DocumentId>,
    /// How somebody said that it is read.
    how: Option<Options>,
    read: Option<Result<Update>>,
    /// What would become of the segments, by language; one line for all if it is the same for them.
    sums: Vec<(Option<Language>, Sums)>,
}

#[derive(Default)]
pub struct Updating {
    files: Vec<Newer>,
    choices: Choices,
    /// Makes a view of what is new and changed.
    view: bool,
    /// The versions that the translations can come from, when there is one file.
    versions: Vec<Version>,
}

/// The earlier versions of a document.
pub struct Versions {
    document: DocumentId,
    name: String,
    all: Vec<Version>,
    /// A second press deletes it.
    sure: Option<DocumentId>,
}

impl Updating {
    fn ready(&self) -> impl Iterator<Item = &Update> {
        let read = self
            .files
            .iter()
            .filter_map(|f| f.read.as_ref()?.as_ref().ok());
        read.filter(|u| u.is_ready())
    }
}

/// `120 (1,500)`: segments and words.
fn told(sums: &Sums, fate: Fate) -> String {
    let band = sums.of(fate);
    if band.segments == 0 {
        "–".to_owned()
    } else {
        tw("update.band", &[&band.segments, &band.words])
    }
}

impl Editor {
    /// Asks for the new versions of documents; `document` is the one that it is of, if that is known.
    pub fn ask_newer(
        &mut self,
        document: Option<DocumentId>,
        choices: Choices,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_files(
            t("update.ask"),
            document.is_none(),
            move |this, files, window, cx| {
                let read = |path: PathBuf| {
                    let bytes = read_file(&path);
                    (path, bytes)
                };
                let files = files.into_iter().map(read).collect();
                this.begin_updating(files, document, choices, window, cx);
            },
            window,
            cx,
        );
    }

    fn begin_updating(
        &mut self,
        files: Vec<(PathBuf, Result<Vec<u8>>)>,
        document: Option<DocumentId>,
        choices: Choices,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if files.is_empty() || self.open.is_none() {
            return;
        }
        let more = self.page == Page::Update && document.is_none();
        let mut there = if more { self.updating.take() } else { None }.unwrap_or_default();
        self.enter_page(Page::Update, window, cx);
        self.coming = None;
        let Some(o) = &self.open else {
            return;
        };
        if !more {
            there.choices = choices;
        }
        for (path, bytes) in files {
            if there.files.iter().any(|f| f.path == path) {
                continue;
            }
            let name = file_name(&path).to_lowercase();
            // the one of that name
            let of = document.or_else(|| {
                let all = o.work.documents();
                let same = all.iter().find(|d| d.name.to_lowercase() == name);
                same.map(|d| d.id)
            });
            there.files.push(Newer {
                // only a name
                kept: path.parent().is_none_or(|p| p.as_os_str().is_empty()),
                path,
                bytes,
                document: of,
                how: None,
                read: None,
                sums: Vec::new(),
            });
        }
        self.updating = Some(there);
        self.read_newer(cx);
    }

    /// Reads and compares the files again.
    fn read_newer(&mut self, cx: &mut Context<Self>) {
        let (Some(o), Some(u)) = (&mut self.open, &mut self.updating) else {
            return;
        };
        let languages = o.work.languages();
        u.versions = match u.files.as_slice() {
            [one] => one
                .document
                .and_then(|d| o.work.versions(d).ok())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        if !u.versions.iter().any(|v| Some(v.id) == u.choices.from) {
            u.choices.from = None;
        }
        let mut taken = Vec::new();
        for file in &mut u.files {
            file.read = file.document.map(|d| {
                if taken.contains(&d) {
                    return Err(Error::new("update.twice", &[]));
                }
                taken.push(d);
                let bytes = file.bytes.as_ref().map_err(Clone::clone)?;
                let name = file_name(&file.path);
                o.work
                    .read_update(d, &name, bytes, file.how.as_ref(), &u.choices)
            });
            file.sums.clear();
            if let Some(Ok(read)) = &file.read {
                let all = languages.iter().map(|l| (Some(l.clone()), read.sums(l)));
                file.sums = all.collect();
                if file.sums.windows(2).all(|w| w[0].1 == w[1].1) {
                    file.sums.truncate(1);
                    if languages.len() > 1 {
                        file.sums.iter_mut().for_each(|s| s.0 = None);
                    }
                }
            }
        }
        cx.notify();
    }

    fn change_updating(
        &mut self,
        change: impl FnOnce(&mut Updating),
        again: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(u) = &mut self.updating {
            change(u);
        }
        if again {
            self.read_newer(cx);
        }
        cx.notify();
    }

    fn take_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(u)) = (&mut self.open, &self.updating) else {
            return;
        };
        let view = u.view.then(|| {
            let day = moment(omegaq_core::project::Project::time());
            tw("update.view.name", &[&day])
        });
        let ready: Vec<&Update> = u.ready().collect();
        let n = ready.len();
        let ids: Vec<_> = ready.iter().map(|u| u.document).collect();
        let done = o.work.update_documents(&ready, &u.choices, view.as_deref());
        let Some(seen) = self.tell(done, cx) else {
            return;
        };
        self.updating = None;
        self.leave_page(window, cx);
        self.other_documents(window, cx);
        let mut said = vec![tw("update.done", &[&n])];
        if seen > 0 {
            said.push(tw("update.view.made", &[&seen]));
        }
        self.say(said.join(" "), cx);
        let languages = self.open.as_ref().map(|o| o.work.languages());
        let languages = languages.unwrap_or_default();
        self.happened(When::Update, &ids, &languages, window, cx);
    }

    fn save_update_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(u)) = (&self.open, &self.updating) else {
            return;
        };
        let ready: Vec<&Update> = u.ready().collect();
        let report = o.work.update_report(&ready);
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        let name = tw("update.report.file", &[&o.work.name()]);
        let Some(report) = self.tell(report, cx) else {
            return;
        };
        self.ask_new_file(
            &folder,
            &name,
            move |this, to, _, cx| {
                let done = std::fs::write(&to, report.as_bytes())
                    .map_err(|e| Error::new("file.not_written", &[&to.display(), &e]));
                if this.tell(done, cx).is_some() {
                    this.say_with_file(tw("export.done", &[&to.display()]), &to, cx);
                }
            },
            window,
            cx,
        );
    }

    // ------------------------------------------------------------------ the page

    pub fn update_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(u) = &self.updating else {
            return div().into_any_element();
        };
        let mut parts: Vec<AnyElement> = Vec::new();
        for (i, file) in u.files.iter().enumerate() {
            parts.push(self.newer_part(i, file, cx));
        }
        parts.push(
            div()
                .pt_2()
                .flex()
                .child(
                    Button::new("newer-more")
                        .small()
                        .label(t("update.more"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.ask_newer(None, Choices::default(), window, cx);
                        })),
                )
                .into_any_element(),
        );
        parts.extend(self.update_choices(u, cx));
        let ready = u.ready().count();
        let label = if ready < 2 {
            t("update.now.one")
        } else {
            tw("update.now", &[&ready])
        };
        parts.push(
            div()
                .pt_4()
                .flex()
                .gap_2()
                .child(
                    Button::new("update-now")
                        .primary()
                        .label(label)
                        .disabled(ready == 0)
                        .on_click(cx.listener(|this, _, window, cx| this.take_updates(window, cx))),
                )
                .child(
                    Button::new("update-report")
                        .label(t("update.report"))
                        .disabled(ready == 0)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_update_report(window, cx);
                        })),
                )
                .into_any_element(),
        );
        parts.push(self.hint(t("update.kept")).pt_1().into_any_element());
        self.framed_page(t("command.update"), t("update.help"), parts, cx)
            .into_any_element()
    }

    /// One file: of which document it is, and what would change.
    fn newer_part(&self, i: usize, file: &Newer, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let warn = |said: String| {
            div()
                .text_color(look.warning)
                .child(said)
                .into_any_element()
        };
        let bad = |said: String| div().text_color(look.error).child(said).into_any_element();
        let mut parts: Vec<AnyElement> = Vec::new();
        match &file.read {
            None => parts.push(bad(t("update.which"))),
            Some(Err(e)) => parts.push(bad(e.to_string())),
            Some(Ok(read)) => {
                for f in &read.findings {
                    let said = f.said.clone();
                    parts.push(if f.stops { bad(said) } else { warn(said) });
                }
                if !read.is_ready() {
                    parts.push(self.hint(t("update.columns.help")).into_any_element());
                } else {
                    parts.push(self.sums_table(&file.sums));
                    if file.sums.iter().any(|(_, s)| s.is_another()) {
                        parts.push(warn(t("update.another")));
                    }
                    if read.is_same() {
                        parts.push(self.hint(t("update.same")).into_any_element());
                    }
                    let cut: usize = file.sums.iter().map(|(_, s)| s.cut_again).sum();
                    if cut > 0 {
                        parts.push(warn(tw("update.cut_again", &[&cut])));
                    }
                }
            }
        }
        let table = !file.kept && matches!(&file.read, Some(Ok(r)) if r.options().table.is_some());
        let choosing = self.coming.as_ref().and_then(|c| {
            let same = c.files.first().is_some_and(|(p, _)| *p == file.path);
            c.reading.as_ref().filter(|_| same)
        });
        let columns = table.then(|| {
            let key = if choosing.is_some() {
                "update.columns.done"
            } else {
                "update.columns"
            };
            Button::new(("newer-columns", i))
                .when(choosing.is_none(), ButtonVariants::ghost)
                .xsmall()
                .label(t(key))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.columns_of_newer(i, window, cx);
                }))
        });
        div()
            .py_2()
            .border_b_1()
            .border_color(look.border)
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_color(look.text).child(file_name(&file.path)))
                    .child(div().text_color(look.text3).child(t("update.is")))
                    .child(self.which_document(i, file, cx))
                    .child(div().flex_1())
                    .children(columns)
                    .child(
                        Button::new(("newer-remove", i))
                            .ghost()
                            .xsmall()
                            .label(t("new.files.remove"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.coming = None;
                                this.change_updating(|u| drop(u.files.remove(i)), true, cx);
                            })),
                    ),
            )
            .children(choosing.map(|r| self.reading_form(r, cx)))
            .children(parts)
            .into_any_element()
    }

    fn which_document(&self, i: usize, file: &Newer, cx: &mut Context<Self>) -> impl IntoElement {
        let all = self
            .open
            .as_ref()
            .map(|o| o.work.documents())
            .unwrap_or_default();
        let all: Vec<(DocumentId, String)> = all.iter().map(|d| (d.id, d.name.clone())).collect();
        let now = all.iter().find(|(id, _)| Some(*id) == file.document);
        let label = now.map_or_else(|| t("update.choose"), |(_, name)| name.clone());
        let (this, chosen) = (cx.entity().downgrade(), file.document);
        Button::new(("newer-of", i))
            .xsmall()
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for (id, name) in &all {
                    let (this, id) = (this.clone(), *id);
                    let item = PopupMenuItem::new(name.clone())
                        .checked(Some(id) == chosen)
                        .on_click(move |_, _, cx| {
                            this.update(cx, |this, cx| {
                                this.change_updating(
                                    |u| {
                                        if let Some(f) = u.files.get_mut(i) {
                                            f.document = Some(id);
                                            f.how = None;
                                        }
                                    },
                                    true,
                                    cx,
                                );
                            })
                            .ok();
                        });
                    menu = menu.item(item);
                }
                menu.scrollable(true).max_h(px(380.))
            })
    }

    /// Shows what the columns of a new file are, to say it better; or takes what was said.
    fn columns_of_newer(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.updating.as_ref().and_then(|u| u.files.get(i)) else {
            return;
        };
        let path = file.path.clone();
        if let Some(coming) = self.coming.take()
            && let Some((there, Some(facts))) = coming.files.into_iter().next()
            && there == path
        {
            let how = facts.options;
            return self.change_updating(
                |u| {
                    if let Some(f) = u.files.get_mut(i) {
                        f.how = Some(how);
                    }
                },
                true,
                cx,
            );
        }
        let Some(Ok(read)) = &file.read else {
            return;
        };
        let options = read.options().clone();
        let (source, targets) = self.coming_languages(cx);
        let mut coming = Coming::new(window, cx);
        coming.add(path, &source, &targets, cx);
        coming.set_options(0, options);
        self.coming = Some(coming);
        self.look_at(0, cx);
    }

    fn sums_table(&self, sums: &[(Option<Language>, Sums)]) -> AnyElement {
        let look = self.look;
        let row = |first: String, cells: Vec<String>, quiet: bool| {
            div()
                .flex()
                .text_color(if quiet { look.text2 } else { look.text })
                .when(quiet, |d| d.text_size(px(11.)))
                .child(div().w(px(150.)).flex_none().truncate().child(first))
                .children(
                    cells
                        .into_iter()
                        .map(|c| div().flex_1().text_right().child(c)),
                )
        };
        let heads = Fate::ALL.iter().map(|f| text(f.key(), &[])).collect();
        let lines = sums.iter().map(|(l, s)| {
            let name = match l {
                Some(l) => language(l.code()),
                None => t("update.all_languages"),
            };
            row(name, Fate::ALL.iter().map(|f| told(s, *f)).collect(), false)
        });
        div()
            .py_1()
            .flex()
            .flex_col()
            .gap_1()
            .child(row(t("update.words"), heads, true))
            .children(lines)
            .into_any_element()
    }

    fn update_choices(&self, u: &Updating, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let this = cx.entity().downgrade();
        let c = &u.choices;
        let radios =
            |id: &'static str, labels: Vec<String>, now: usize, set: fn(&mut Choices, usize)| {
                let this = this.clone();
                let radios = labels.into_iter().enumerate();
                RadioGroup::vertical(id)
                    .children(radios.map(|(i, l)| Radio::new((id, i)).label(l)))
                    .selected_index(Some(now))
                    .on_change(move |i, _, cx| {
                        let i = *i;
                        this.update(cx, |this, cx| {
                            this.change_updating(|u| set(&mut u.choices, i), false, cx);
                        })
                        .ok();
                    })
            };
        let tick =
            |id: &'static str, key: &str, on: bool, set: fn(&mut Updating, bool), again: bool| {
                let this = this.clone();
                Checkbox::new(id)
                    .label(t(key))
                    .checked(on)
                    .on_change(move |on, _, cx| {
                        let on = *on;
                        this.update(cx, |this, cx| {
                            this.change_updating(|u| set(u, on), again, cx);
                        })
                        .ok();
                    })
            };
        let mut out = vec![
            self.heading(t("update.work")).into_any_element(),
            radios(
                "update-kind",
                vec![t("update.goes_on"), t("update.revision")],
                usize::from(c.revision),
                |c, i| c.revision = i == 1,
            )
            .into_any_element(),
        ];
        if c.revision {
            const TAKES: [Takes; 3] = [Takes::Confirmed, Takes::Reviewer2, Takes::All];
            let part = |name: &str, choice: RadioGroup| {
                div()
                    .flex_none()
                    .child(div().pb_1().text_color(self.look.text2).child(t(name)))
                    .child(choice)
            };
            let takes = radios(
                "update-takes",
                [
                    "update.takes.confirmed",
                    "update.takes.reviewer2",
                    "update.takes.all",
                ]
                .map(t)
                .to_vec(),
                TAKES.iter().position(|t| *t == c.takes).unwrap_or(0),
                |c, i| c.takes = TAKES[i],
            );
            let level = radios(
                "update-level",
                [
                    "update.level.keep",
                    "update.level.1",
                    "update.level.2",
                    "update.level.3",
                ]
                .map(t)
                .to_vec(),
                usize::from(c.level),
                |c, i| c.level = u8::try_from(i).unwrap_or(0),
            );
            out.push(
                div()
                    .pl(px(24.))
                    .pt_1()
                    .flex()
                    .flex_wrap()
                    .gap_x_6()
                    .gap_y_3()
                    .child(part("update.takes", takes))
                    .child(part("update.level", level))
                    .into_any_element(),
            );
            out.push(
                div()
                    .pl(px(24.))
                    .pt_1()
                    .child(tick(
                        "update-lock",
                        "update.lock",
                        c.lock,
                        |u, on| u.choices.lock = on,
                        false,
                    ))
                    .into_any_element(),
            );
        }
        out.push(
            div()
                .pt_3()
                .flex()
                .flex_col()
                .gap_1()
                .child(tick(
                    "update-names",
                    "update.by_names",
                    c.by_names,
                    |u, on| u.choices.by_names = on,
                    true,
                ))
                .child(tick(
                    "update-old",
                    "update.keep_old",
                    c.keep_old,
                    |u, on| u.choices.keep_old = on,
                    false,
                ))
                .child(tick(
                    "update-view",
                    "update.view",
                    u.view,
                    |u, on| u.view = on,
                    false,
                ))
                .into_any_element(),
        );
        if !u.versions.is_empty() {
            out.push(self.version_to_take_from(u, cx));
        }
        out
    }

    /// Which version the translations come from.
    fn version_to_take_from(&self, u: &Updating, cx: &mut Context<Self>) -> AnyElement {
        let name = |v: &Version| tw("update.from.version", &[&moment(v.until), &v.segments]);
        let mut all: Vec<(Option<DocumentId>, String)> = vec![(None, t("update.from.now"))];
        all.extend(u.versions.iter().map(|v| (Some(v.id), name(v))));
        let from = u.choices.from;
        let now = all.iter().find(|(id, _)| *id == from);
        let label = now.map(|(_, name)| name.clone()).unwrap_or_default();
        let this = cx.entity().downgrade();
        div()
            .pt_2()
            .flex()
            .items_center()
            .gap_2()
            .child(t("update.from"))
            .child(
                Button::new("update-from")
                    .small()
                    .label(label)
                    .dropdown_caret(true)
                    .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                        for (id, name) in &all {
                            let (this, id) = (this.clone(), *id);
                            menu = menu.item(
                                PopupMenuItem::new(name.clone())
                                    .checked(id == from)
                                    .on_click(move |_, _, cx| {
                                        this.update(cx, |this, cx| {
                                            this.change_updating(|u| u.choices.from = id, true, cx);
                                        })
                                        .ok();
                                    }),
                            );
                        }
                        menu.scrollable(true).max_h(px(380.))
                    }),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------------ earlier versions

    pub fn show_versions(
        &mut self,
        document: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(o) = &self.open else {
            return;
        };
        let documents = o.work.documents();
        let name = documents.iter().find(|d| d.id == document);
        let name = name.map(|d| d.name.clone()).unwrap_or_default();
        let all = o.work.versions(document);
        let Some(all) = self.tell(all, cx) else {
            return;
        };
        self.enter_page(Page::Versions, window, cx);
        self.versions = Some(Versions {
            document,
            name,
            all,
            sure: None,
        });
    }

    pub fn versions_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(v) = &self.versions else {
            return div().into_any_element();
        };
        let look = self.look;
        let document = v.document;
        let mut parts: Vec<AnyElement> = Vec::new();
        if v.all.is_empty() {
            parts.push(self.hint(t("versions.none")).into_any_element());
        }
        for (i, version) in v.all.iter().enumerate() {
            let id = version.id;
            let sure = v.sure == Some(id);
            let small = |name: &'static str, key: &str| {
                Button::new((name, i)).ghost().xsmall().label(t(key))
            };
            let from = move |choices: &mut Choices| choices.from = Some(id);
            let what = version.sums.first().map(|(_, s)| {
                let shown = Fate::ALL.iter().filter(|f| s.of(**f).segments > 0);
                let shown = shown.map(|f| format!("{}: {}", text(f.key(), &[]), told(s, *f)));
                shown.collect::<Vec<_>>().join(" · ")
            });
            parts.push(
                div()
                    .py_2()
                    .border_b_1()
                    .border_color(look.border)
                    .child(div().text_color(look.text).child(tw(
                        "versions.until",
                        &[&moment(version.until), &time(version.until), &version.by],
                    )))
                    .child(
                        div()
                            .text_color(look.text2)
                            .child(tw("versions.size", &[&version.segments, &version.words])),
                    )
                    .children(what.map(|w| self.hint(format!("{} {w}", t("versions.then")))))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .ml(px(-4.))
                            .child(small("version-back", "versions.back").on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.version_again(document, id, window, cx);
                                },
                            )))
                            .child(small("version-new", "versions.new").on_click(cx.listener(
                                move |this, _, window, cx| {
                                    let mut choices = Choices::default();
                                    from(&mut choices);
                                    this.ask_newer(Some(document), choices, window, cx);
                                },
                            )))
                            .child(small("version-save", "versions.save").on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.save_version(document, id, window, cx);
                                },
                            )))
                            .child(
                                small(
                                    "version-delete",
                                    if sure {
                                        "project.delete.sure"
                                    } else {
                                        "project.delete"
                                    },
                                )
                                .when(sure, |b| b.danger())
                                .on_click(cx.listener(
                                    move |this, _, _, cx| this.delete_version(document, id, cx),
                                )),
                            ),
                    )
                    .into_any_element(),
            );
        }
        let title = tw("versions.title", &[&v.name]);
        self.framed_page(title, t("versions.help"), parts, cx)
            .into_any_element()
    }

    /// The file of an earlier version comes again, with the translations that it had: what would change is shown.
    fn version_again(
        &mut self,
        document: DocumentId,
        version: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(o) = &self.open else {
            return;
        };
        let bytes = o.work.version_file(document, version);
        let name = self.versions.as_ref().map(|v| v.name.clone());
        let file = (PathBuf::from(name.unwrap_or_default()), bytes);
        let choices = Choices {
            from: Some(version),
            ..Choices::default()
        };
        self.begin_updating(vec![file], Some(document), choices, window, cx);
    }

    fn save_version(
        &mut self,
        document: DocumentId,
        version: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(o), Some(v)) = (&self.open, &self.versions) else {
            return;
        };
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        let bytes = o.work.version_file(document, version);
        let name = v.name.clone();
        let Some(bytes) = self.tell(bytes, cx) else {
            return;
        };
        self.ask_new_file(
            &folder,
            &name,
            move |this, to, _, cx| {
                let done = std::fs::write(&to, &bytes)
                    .map_err(|e| Error::new("file.not_written", &[&to.display(), &e]));
                if this.tell(done, cx).is_some() {
                    this.say_with_file(tw("export.done", &[&to.display()]), &to, cx);
                }
            },
            window,
            cx,
        );
    }

    fn delete_version(
        &mut self,
        document: DocumentId,
        version: DocumentId,
        cx: &mut Context<Self>,
    ) {
        let (Some(o), Some(v)) = (&mut self.open, &mut self.versions) else {
            return;
        };
        if v.sure == Some(version) {
            let done = o.work.delete_version(document, version);
            v.sure = None;
            v.all.retain(|v| v.id != version || done.is_err());
            self.tell(done, cx);
        } else {
            v.sure = Some(version);
        }
        cx.notify();
    }
}
