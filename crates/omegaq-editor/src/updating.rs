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
    wire::{Build, Built, Inventory, Looked},
};

use omegaq_net::{Of, Server};

use crate::{
    building::{Newest, updates},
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
    /// It is this version, which the project keeps, and not a file on the disk.
    kept: Option<DocumentId>,
    /// Its name on the server, where it waits.
    arrival: Option<String>,
    /// Of which one; nobody knows yet if it is `None`.
    document: Option<DocumentId>,
    /// How somebody said that it is read.
    how: Option<Options>,
    read: Option<Result<Looked>>,
    /// The same with all that is needed to take it, if the project is here.
    update: Option<Update>,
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
    /// The server is comparing them.
    pub waits: bool,
    /// How often it was asked: an answer to an earlier question does not count.
    asked: usize,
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
    fn ready(&self) -> impl Iterator<Item = &Newer> {
        let ready = |f: &&Newer| matches!(&f.read, Some(Ok(l)) if l.ready);
        self.files.iter().filter(ready)
    }

    /// What the server needs to know about the files that have a document.
    fn there(&self, only_ready: bool) -> Vec<Newest> {
        let ready = |f: &&Newer| !only_ready || matches!(&f.read, Some(Ok(l)) if l.ready);
        let all = self.files.iter().filter(ready).filter_map(|f| {
            Some(Newest {
                document: f.document?,
                path: f.path.clone(),
                arrival: f.arrival.clone(),
                version: f.kept,
                how: f.how.clone(),
            })
        });
        all.collect()
    }
}

impl Newer {
    /// One line for all languages if it is the same for them.
    fn sum_up(&mut self) {
        self.sums.clear();
        let Some(Ok(looked)) = &self.read else {
            return;
        };
        let all = looked
            .sums
            .iter()
            .map(|(l, s)| (Some(l.clone()), s.clone()));
        self.sums = all.collect();
        if self.sums.windows(2).all(|w| w[0].1 == w[1].1) {
            let several = self.sums.len() > 1;
            self.sums.truncate(1);
            if several {
                self.sums.iter_mut().for_each(|s| s.0 = None);
            }
        }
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
        if self.link.as_ref().is_some_and(|l| l.inventory.is_none()) {
            let then = move |this: &mut Self, _, window: &mut Window, cx: &mut Context<Self>| {
                this.ask_newer(document, choices, window, cx);
            };
            return self.with_inventory(then, window, cx);
        }
        self.ask_files(
            t("update.ask"),
            document.is_none(),
            move |this, files, window, cx| {
                let read = |path: PathBuf| {
                    let bytes = read_file(&path);
                    (path, bytes, None)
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
        files: Vec<(PathBuf, Result<Vec<u8>>, Option<DocumentId>)>,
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
        let documents = self.documents_here();
        if !more {
            there.choices = choices;
        }
        for (path, bytes, kept) in files {
            if there.files.iter().any(|f| f.path == path) {
                continue;
            }
            let name = file_name(&path).to_lowercase();
            // the one of that name
            let of = document.or_else(|| {
                let same = documents.iter().find(|(_, n)| n.to_lowercase() == name);
                same.map(|(id, _)| *id)
            });
            there.files.push(Newer {
                kept,
                arrival: None,
                update: None,
                path,
                bytes,
                document: of,
                how: None,
                read: None,
                sums: Vec::new(),
            });
        }
        self.updating = Some(there);
        self.read_newer(window, cx);
    }

    /// Reads and compares the files again.
    fn read_newer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.link.is_some() {
            return self.read_newer_there(window, cx);
        }
        let (Some(o), Some(u)) = (&mut self.open, &mut self.updating) else {
            return;
        };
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
                let read = (o.work).read_update(d, &name, bytes, file.how.as_ref(), &u.choices)?;
                let looked = read.looked();
                file.update = Some(read);
                Ok(looked)
            });
            file.sum_up();
        }
        cx.notify();
    }

    /// The same by the server.
    fn read_newer_there(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(link), Some(u)) = (&self.link, &mut self.updating) else {
            return;
        };
        let of = |d: DocumentId| {
            let all = link.inventory.as_ref().map_or(&[][..], |i| &i.versions);
            let own = all.iter().find(|(id, _)| *id == d);
            own.map(|(_, v)| v.clone()).unwrap_or_default()
        };
        u.versions = match u.files.as_slice() {
            [one] => one.document.map(of).unwrap_or_default(),
            _ => Vec::new(),
        };
        if !u.versions.iter().any(|v| Some(v.id) == u.choices.from) {
            u.choices.from = None;
        }
        u.asked += 1;
        let (asked, choices) = (u.asked, u.choices.clone());
        for f in &mut u.files {
            f.read = None;
            f.sums.clear();
        }
        let mut all = u.there(false);
        u.waits = !all.is_empty();
        cx.notify();
        if all.is_empty() {
            return;
        }
        let work = move |s: &Server, of: &Of| {
            for one in &mut all {
                if one.version.is_none() && one.arrival.is_none() {
                    one.arrival = Some(s.arrive(of.project, &one.path)?);
                }
            }
            let looked = s.look_at_updates(of.project, &updates(&all, &choices))?;
            Ok(all.into_iter().zip(looked).collect::<Vec<_>>())
        };
        let then = move |this: &mut Self,
                         all: Vec<(Newest, Result<Looked>)>,
                         _: &mut Window,
                         cx: &mut Context<Self>| {
            let Some(u) = this.updating.as_mut() else {
                return;
            };
            for (newest, looked) in all {
                let Some(f) = u.files.iter_mut().find(|f| f.path == newest.path) else {
                    continue;
                };
                f.arrival = newest.arrival;
                if u.asked == asked {
                    f.read = Some(looked);
                    f.sum_up();
                }
            }
            u.waits &= u.asked != asked;
            cx.notify();
        };
        self.with_there(work, then, window, cx);
    }

    fn change_updating(
        &mut self,
        change: impl FnOnce(&mut Updating),
        again: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(u) = &mut self.updating {
            change(u);
        }
        if again {
            self.read_newer(window, cx);
        }
        cx.notify();
    }

    fn take_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.link.is_some() {
            return self.take_updates_there(window, cx);
        }
        let (Some(o), Some(u)) = (&mut self.open, &self.updating) else {
            return;
        };
        let view = u.view.then(|| {
            let day = moment(omegaq_core::project::Project::time());
            tw("update.view.name", &[&day])
        });
        let ready: Vec<&Update> = u.ready().filter_map(|f| f.update.as_ref()).collect();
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

    fn take_updates_there(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(u)) = (&self.open, &self.updating) else {
            return;
        };
        let to = o.work.language().clone();
        let view = u.view.then(|| {
            let day = moment(omegaq_core::project::Project::time());
            tw("update.view.name", &[&day])
        });
        let ready = u.there(true);
        let n = ready.len();
        let build = Build::Update(updates(&ready, &u.choices));
        let then = move |this: &mut Self,
                         built: Built,
                         filled: Vec<String>,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            this.updating = None;
            let new = built.to_do.into_iter().find(|(l, _)| *l == to);
            let list = view.zip(new.map(|(_, all)| all));
            this.fetch_again(built.documents.first().copied(), list, window, cx);
            let mut said = vec![tw("update.done", &[&n])];
            if built.delivered > 0 {
                said.push(tw("building.delivered", &[&built.delivered]));
            }
            said.extend(filled);
            this.say(said.join("\n"), cx);
        };
        self.arrive_there(When::Update, move |_, _| Ok(build), then, window, cx);
    }

    fn save_update_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(u)) = (&self.open, &self.updating) else {
            return;
        };
        if self.link.is_some() {
            let asked = updates(&u.there(true), &u.choices);
            let work = move |s: &Server, of: &Of| s.report_on_updates(of.project, &asked);
            let then = |this: &mut Self, report, window: &mut Window, cx: &mut Context<Self>| {
                this.write_update_report(report, window, cx);
            };
            return self.with_there(work, then, window, cx);
        }
        let ready: Vec<&Update> = u.ready().filter_map(|f| f.update.as_ref()).collect();
        let report = o.work.update_report(&ready);
        if let Some(report) = self.tell(report, cx) {
            self.write_update_report(report, window, cx);
        }
    }

    fn write_update_report(&mut self, report: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let folder = self.folder_to_write(o);
        let name = tw("update.report.file", &[&o.work.name()]);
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

    /// Beside the project, or among the person's own documents if it is a copy.
    fn folder_to_write(&self, o: &crate::editor::Open) -> PathBuf {
        if self.link.is_some() {
            return dirs::document_dir().unwrap_or_default();
        }
        o.work.path().parent().unwrap_or(Path::new("")).to_owned()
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
        let waits = self.updating.as_ref().is_some_and(|u| u.waits);
        match &file.read {
            None if file.document.is_some() && waits => {
                parts.push(self.hint(t("building.compares")).into_any_element());
            }
            None if file.document.is_some() => {}
            None => parts.push(bad(t("update.which"))),
            Some(Err(e)) => parts.push(bad(e.to_string())),
            Some(Ok(read)) => {
                for f in &read.findings {
                    let said = f.said.clone();
                    parts.push(if f.stops { bad(said) } else { warn(said) });
                }
                if !read.ready {
                    parts.push(self.hint(t("update.columns.help")).into_any_element());
                } else {
                    parts.push(self.sums_table(&file.sums));
                    if file.sums.iter().any(|(_, s)| s.is_another()) {
                        parts.push(warn(t("update.another")));
                    }
                    if read.same {
                        parts.push(self.hint(t("update.same")).into_any_element());
                    }
                    let cut: usize = file.sums.iter().map(|(_, s)| s.cut_again).sum();
                    if cut > 0 {
                        parts.push(warn(tw("update.cut_again", &[&cut])));
                    }
                }
            }
        }
        let table =
            file.kept.is_none() && matches!(&file.read, Some(Ok(r)) if r.options.table.is_some());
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
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.coming = None;
                                this.change_updating(|u| drop(u.files.remove(i)), true, window, cx);
                            })),
                    ),
            )
            .children(choosing.map(|r| self.reading_form(r, cx)))
            .children(parts)
            .into_any_element()
    }

    fn which_document(&self, i: usize, file: &Newer, cx: &mut Context<Self>) -> impl IntoElement {
        let all = self.documents_here();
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
                        .on_click(move |_, window, cx| {
                            this.update(cx, |this, cx| {
                                this.change_updating(
                                    |u| {
                                        if let Some(f) = u.files.get_mut(i) {
                                            f.document = Some(id);
                                            f.how = None;
                                        }
                                    },
                                    true,
                                    window,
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
                window,
                cx,
            );
        }
        let Some(Ok(read)) = &file.read else {
            return;
        };
        let options = read.options.clone();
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
                    .on_change(move |i, window, cx| {
                        let i = *i;
                        this.update(cx, |this, cx| {
                            this.change_updating(|u| set(&mut u.choices, i), false, window, cx);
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
                    .on_change(move |on, window, cx| {
                        let on = *on;
                        this.update(cx, |this, cx| {
                            this.change_updating(|u| set(u, on), again, window, cx);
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
                                    .on_click(move |_, window, cx| {
                                        this.update(cx, |this, cx| {
                                            this.change_updating(
                                                |u| u.choices.from = id,
                                                true,
                                                window,
                                                cx,
                                            );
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
        if self.link.is_some() {
            let then = move |this: &mut Self,
                             all: Inventory,
                             window: &mut Window,
                             cx: &mut Context<Self>| {
                let own = all.versions.into_iter().find(|(d, _)| *d == document);
                this.these_versions(document, own.map(|v| v.1).unwrap_or_default(), window, cx);
            };
            return self.with_inventory(then, window, cx);
        }
        let Some(o) = &self.open else {
            return;
        };
        let all = o.work.versions(document);
        if let Some(all) = self.tell(all, cx) {
            self.these_versions(document, all, window, cx);
        }
    }

    fn these_versions(
        &mut self,
        document: DocumentId,
        all: Vec<Version>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut documents = self.documents_here().into_iter();
        let name = documents.find(|(id, _)| *id == document).map(|(_, n)| n);
        let name = name.unwrap_or_default();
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
                                    move |this, _, window, cx| {
                                        this.delete_version(document, id, window, cx);
                                    },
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
        // the server has it
        let bytes = match self.link {
            Some(_) => Ok(Vec::new()),
            None => o.work.version_file(document, version),
        };
        let name = self.versions.as_ref().map(|v| v.name.clone());
        let file = (
            PathBuf::from(name.unwrap_or_default()),
            bytes,
            Some(version),
        );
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
        let folder = self.folder_to_write(o);
        let name = v.name.clone();
        if self.link.is_some() {
            let then =
                move |this: &mut Self, to: PathBuf, window: &mut Window, cx: &mut Context<Self>| {
                    let file = to.clone();
                    let work =
                        move |s: &Server, of: &Of| s.version(of.project, document, version, &file);
                    let then =
                        move |this: &mut Self, (), _: &mut Window, cx: &mut Context<Self>| {
                            this.say_with_file(tw("export.done", &[&to.display()]), &to, cx);
                        };
                    this.with_there(work, then, window, cx);
                };
            return self.ask_new_file(&folder, &name, then, window, cx);
        }
        let bytes = o.work.version_file(document, version);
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(o), Some(v)) = (&mut self.open, &mut self.versions) else {
            return;
        };
        if v.sure == Some(version) && self.link.is_some() {
            v.sure = None;
            let build = Build::DeleteVersion { document, version };
            let then = move |this: &mut Self, _, _: &mut Window, _: &mut Context<Self>| {
                if let Some(v) = &mut this.versions {
                    v.all.retain(|v| v.id != version);
                }
            };
            self.build_there(move |_, _| Ok(build), then, window, cx);
        } else if v.sure == Some(version) {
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
