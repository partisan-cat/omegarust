// SPDX-License-Identifier: GPL-3.0-or-later
//! Pages over the whole window that belong to a project: documents to add, TMs, pre-translation and
//! analysis.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use gpui_kit::{
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        radio::{Radio, RadioGroup},
        switch::Switch,
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Error, Language,
    actions::{Action, What, When},
    formats::Options,
    library::{Pretranslation, Template},
    project::{Cutting, Document, Overwrite, TooLong},
    pseudo::{LONGEST, Pseudo},
    tm::{
        Fill, Filling, Memory, Shelf, Wanted,
        analysis::{Analysis, Band, Bands, csv, number},
        tmx,
    },
};

use crate::{
    cutting::{Cuts, worth_trying},
    editor::{Editor, Page},
    keys::KeysPage,
    marking::Marking,
    matches::{Stop, apply, lock},
    reading::{Reading, has_settings},
    texts::{language, t, tw},
    views::Listed,
    weights::band_name,
    work::{Facts, Incoming, facts},
};

/// Files on their way into a project, and the tags to mark in them.
pub struct Coming {
    pub files: Vec<(PathBuf, Option<Facts>)>,
    pub marking: Marking,
    /// The file whose settings are shown.
    pub reading: Option<Reading>,
    /// A segment for each paragraph, entry or cell, and not for each sentence.
    uncut: bool,
    breaks_as_tags: bool,
    /// A message with plural or gender forms is one segment.
    whole_messages: bool,
    /// Rules of one's own.
    pub cuts: Cuts,
    /// A template said which tags are marked: others are only suggested.
    decided: bool,
    /// A text of the documents, to try the rules on.
    pub sample: Option<String>,
}

impl Coming {
    pub fn new(window: &mut Window, cx: &mut Context<Editor>) -> Self {
        Self {
            files: Vec::new(),
            marking: Marking::new(window, cx),
            reading: None,
            uncut: false,
            breaks_as_tags: false,
            whole_messages: false,
            cuts: Cuts::new(window, cx),
            decided: false,
            sample: None,
        }
    }

    /// Adds a file, and the rules that surely find tags in it. What it says about itself; `None` if it is there.
    pub fn add(
        &mut self,
        file: PathBuf,
        source: &Language,
        targets: &[Language],
        cx: &App,
    ) -> Option<&Facts> {
        if self.files.iter().any(|(f, _)| *f == file) {
            return None;
        }
        let known = facts(&file, source, targets);
        let mut known = known;
        if let Some(f) = &mut known {
            let texts = std::mem::take(&mut f.texts);
            if self.sample.is_none() {
                self.sample = worth_trying(&texts);
            }
            self.marking.add_texts(texts, !self.decided, cx);
        }
        self.files.push((file, known));
        self.files.last()?.1.as_ref()
    }

    /// Reads and cuts the documents as a template says.
    pub fn take(&mut self, template: &Template, cx: &App) {
        self.uncut = template.whole;
        self.breaks_as_tags = template.breaks_as_tags;
        self.whole_messages = template.whole_messages;
        self.cuts.rules.clone_from(&template.cuts);
        self.decided = true;
        self.marking.set(template.marks.clone(), cx);
        // what else could be a tag is only suggested
        self.marking.add_texts([], false, cx);
    }

    /// Writes down in a template how the documents are read and cut.
    pub fn give(&self, template: &mut Template) {
        template.whole = self.uncut;
        template.breaks_as_tags = self.breaks_as_tags;
        template.whole_messages = self.whole_messages;
        template.cuts.clone_from(&self.cuts.rules);
        template.marks = self.marking.rules().unwrap_or_default();
    }

    /// Reads a file in another way from now on.
    pub fn set_options(&mut self, file: usize, options: Options) {
        if let Some((_, Some(facts))) = self.files.get_mut(file) {
            facts.options = options;
        }
    }

    /// The first table among the files from this one on: its columns are worth a look.
    pub fn first_table(&self, from: usize) -> Option<usize> {
        let tables = |f: &Facts| f.is_table;
        let mut files = self.files.iter().enumerate().skip(from);
        files
            .find(|(_, (_, f))| f.as_ref().is_some_and(tables))
            .map(|(i, _)| i)
    }

    pub fn ready(&self) -> Result<Vec<Incoming>, Error> {
        let marks = self.marking.rules()?;
        let files = self.files.iter().map(|(path, facts)| {
            let mut options = facts
                .as_ref()
                .map(|f| f.options.clone())
                .unwrap_or_default();
            options.marks.clone_from(&marks);
            options.breaks_as_tags = self.breaks_as_tags;
            options.forms = !self.whole_messages;
            Incoming {
                path: path.clone(),
                cutting: if self.uncut {
                    Cutting::Paragraphs
                } else {
                    Cutting::Own(self.cuts.rules.clone())
                },
                options,
            }
        });
        Ok(files.collect())
    }
}

/// How pseudo-translations are to be made, and what the last ones showed.
#[derive(Default)]
pub struct Making {
    how: Pseudo,
    /// All documents, and not only the one in sight.
    all: bool,
    /// All languages.
    languages: bool,
    /// Into the project, and not into files.
    here: bool,
    too_long: Vec<TooLong>,
}

/// How pre-translation is to be done.
pub struct Filler {
    lowest: u8,
    overwrite: Overwrite,
    /// 0: none.
    confirm_from: u8,
    lock: bool,
    all: bool,
    /// All of them in all languages.
    languages: bool,
}

impl Default for Filler {
    fn default() -> Self {
        Self {
            lowest: 100,
            overwrite: Overwrite::Nothing,
            confirm_from: 0,
            lock: false,
            all: false,
            languages: false,
        }
    }
}

/// Something that takes long: how far it is.
pub struct Busy {
    done: Arc<AtomicUsize>,
    all: usize,
    stop: Stop,
}

/// The lowest rates to choose from.
const RATES: [u8; 7] = [102, 101, 100, 95, 85, 75, 60];

/// The words of an analysis that is written in a file.
pub fn analysis_word(key: &str) -> String {
    t(&format!("analysis.{key}"))
}

impl Busy {
    pub fn new(all: usize) -> Self {
        Self {
            done: Arc::default(),
            all,
            stop: Stop::default(),
        }
    }

    /// Where its steps are counted, and where it is asked to stop.
    pub fn handles(&self) -> (Arc<AtomicUsize>, Arc<std::sync::atomic::AtomicBool>) {
        (Arc::clone(&self.done), Arc::clone(&self.stop.0))
    }

    /// How far it is, if that is known.
    pub fn words(&self) -> String {
        if self.all == 0 {
            t("busy.working")
        } else {
            let done = self.done.load(Ordering::Relaxed);
            tw("busy.of", &[&done, &self.all])
        }
    }
}

impl Editor {
    /// A page with a title, and "Done" to go back to the segments.
    pub fn framed_page(
        &self,
        title: String,
        help: String,
        children: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let look = self.look;
        let back = t(match self.page {
            Page::Entries | Page::Entry | Page::TermList => "page.back.one",
            Page::Library | Page::Server | Page::TmReplace if self.open.is_none() => {
                "page.back.one"
            }
            _ => "page.back",
        });
        div()
            .size_full()
            .flex()
            .justify_center()
            .bg(look.editor)
            .child(
                div()
                    .id("page")
                    .overflow_y_scroll()
                    .w(px(820.))
                    .px_2()
                    .pt_4()
                    .pb(px(60.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(Button::new("back").small().label(back).on_click(
                                cx.listener(|this, _, window, cx| this.leave_page(window, cx)),
                            )),
                    )
                    .child(div().pb_2().text_color(look.text2).child(help))
                    .children(children),
            )
    }

    pub fn leave_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::Checks && !self.keep_checks(cx) {
            return;
        }
        if self.page == Page::Limits && !self.keep_limits(cx) {
            return;
        }
        if self.page == Page::Lqa && !self.keep_lqa_set_up(cx) {
            return;
        }
        match self.page {
            Page::Entry => return self.leave_entry(window, cx),
            Page::Entries => return self.leave_entries(window, cx),
            Page::TmEntries => return self.leave_tm(window, cx),
            Page::TmReplace => self.tm_replacer = None,
            Page::TermList => return self.leave_term_list(window, cx),
            _ => {}
        }
        self.busy = None;
        self.coming = None;
        self.marking = None;
        self.new_view = None;
        self.home = None;
        self.updating = None;
        self.versions = None;
        self.saving_template = None;
        self.keys = KeysPage::default();
        self.choosing_key = None;
        self.views = Listed::default();
        self.page = if self.open.is_some() {
            Page::Grid
        } else {
            Page::Start
        };
        if self.page == Page::Grid {
            self.rows_changed(None, window, cx);
        }
        cx.notify();
    }

    /// Goes to one of these pages.
    pub fn enter_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        self.finder = None;
        self.go_to = None;
        // what was open on the page before
        self.leave_base(cx);
        self.close_tm(cx);
        self.page = page;
        self.focus.focus(window, cx);
        match page {
            Page::Marks => self.begin_marking(window, cx),
            Page::Analysis => self.analyse(cx),
            Page::Home => self.begin_home(window, cx),
            Page::Library => self.begin_library(window, cx),
            Page::Server => self.begin_server(window, cx),
            Page::Dashboard => self.begin_dashboard(window, cx),
            Page::Queries => self.want_pictures_of_queries(cx),
            Page::TmReplace => self.begin_tm_replace(window, cx),
            Page::Checks => self.begin_checks(window, cx),
            Page::Limits => self.begin_limits(window, cx),
            Page::Terms => self.renew_terms(cx),
            Page::Kits => self.begin_kits(window, cx),
            Page::Corrections => self.begin_corrections(window, cx),
            Page::Lqa => self.begin_lqa(cx),
            Page::Extraction => self.begin_extraction(window, cx),
            Page::Alignment => self.begin_alignment(),
            Page::Comparison => self.begin_comparison(window, cx),
            Page::Progress => self.begin_progress(cx),
            Page::TwoVersions => self.begin_versions(cx),
            _ => {}
        }
        cx.notify();
    }

    pub fn heading(&self, text: String) -> Div {
        div()
            .pt(px(18.))
            .pb_1()
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.look.text)
            .child(text)
    }

    pub fn hint(&self, text: String) -> Div {
        div()
            .text_size(px(11.))
            .text_color(self.look.text3)
            .child(text)
    }

    // ------------------------------------------------------------------ documents to add

    pub fn begin_adding(
        &mut self,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // what the columns of a table are is guessed with all languages of the project
        let known = self.link.as_ref().is_none_or(|l| l.inventory.is_some());
        if self.page != Page::Add && !known {
            let then = |this: &mut Self, _, window: &mut Window, cx: &mut Context<Self>| {
                this.begin_adding(files, window, cx);
            };
            return self.with_inventory(then, window, cx);
        }
        if self.page != Page::Add {
            self.enter_page(Page::Add, window, cx);
            self.coming = Some(Coming::new(window, cx));
        }
        let (source, targets) = self.coming_languages(cx);
        if let Some(coming) = &mut self.coming {
            let before = coming.files.len();
            for file in files {
                coming.add(file, &source, &targets, cx);
            }
            if let Some(table) = coming.first_table(before) {
                self.look_at(table, cx);
            }
        }
        self.renew_sample(window, cx);
        cx.notify();
    }

    /// The languages of the project that files are coming into, or those that are typed for a new one.
    pub fn coming_languages(&self, cx: &App) -> (Language, Vec<Language>) {
        if let Some(o) = &self.open {
            let there = self.link.as_ref().and_then(|l| l.inventory.as_ref());
            let all = match there {
                Some(all) => all.languages.iter().map(|l| l.language.clone()).collect(),
                None => o.work.languages(),
            };
            return (o.work.source_language().clone(), all);
        }
        self.new_languages(cx)
    }

    fn add_coming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(coming) = &self.coming else {
            return;
        };
        let ready = coming.ready();
        let Some(files) = self.tell(ready, cx) else {
            return;
        };
        if self.link.is_some() {
            return self.add_there(files, window, cx);
        }
        let Some(o) = &mut self.open else {
            return;
        };
        let before: Vec<_> = o.work.documents().iter().map(|d| d.id).collect();
        let done = o.work.add_documents(&files);
        let new: Vec<_> = (o.work.documents().iter().map(|d| d.id))
            .filter(|d| !before.contains(d))
            .collect();
        let languages = o.work.languages();
        if self.tell(done, cx).is_some() {
            self.leave_page(window, cx);
            self.rows_changed(Some(0), window, cx);
            // the new documents may have translations
            self.load_matches(cx);
            self.happened(When::Import, &new, &languages, window, cx);
        }
    }

    pub fn add_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut parts = self.coming_form(cx);
        parts.push(
            div()
                .pt_4()
                .flex()
                .child(
                    Button::new("add")
                        .primary()
                        .label(t("add.now"))
                        .on_click(cx.listener(|this, _, window, cx| this.add_coming(window, cx))),
                )
                .into_any_element(),
        );
        self.framed_page(t("command.add_documents"), t("add.help"), parts, cx)
            .into_any_element()
    }

    /// The files and the tags to mark in them, on the page of a new project and that of documents to add.
    pub fn coming_form(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let Some(coming) = &self.coming else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (i, (path, facts)) in coming.files.iter().enumerate() {
            let settings = facts.as_ref().is_some_and(|f| has_settings(f.format));
            let shown = coming.reading.as_ref().filter(|r| r.file == i);
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            out.push(
                div()
                    .py(px(3.))
                    .border_b_1()
                    .border_color(look.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().flex_1().min_w_0().child(name.into_owned()))
                            .when(settings, |d| {
                                d.child(
                                    Button::new(("reading", i))
                                        .ghost()
                                        .xsmall()
                                        .label(t(if shown.is_some() {
                                            "read.hide"
                                        } else {
                                            "read.show"
                                        }))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.show_reading(i, cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new(("remove", i))
                                    .ghost()
                                    .xsmall()
                                    .label(t("new.files.remove"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(coming) = &mut this.coming {
                                            coming.files.remove(i);
                                            coming.reading = None;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .children(shown.map(|r| self.reading_form(r, cx)))
                    .into_any_element(),
            );
        }
        out.push(
            div()
                .pt_1()
                .flex()
                .child(
                    Button::new("add-files")
                        .small()
                        .label(t("start.files.add"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.ask_files(
                                t("start.files.add"),
                                true,
                                |this, files, window, cx| {
                                    if this.page == Page::Add {
                                        this.begin_adding(files, window, cx);
                                    } else {
                                        this.new_files(files, window, cx);
                                    }
                                },
                                window,
                                cx,
                            );
                        })),
                )
                .into_any_element(),
        );
        if !coming.files.is_empty() {
            out.extend(self.cutting_form(coming, cx));
            out.extend(self.marking_summary(cx));
        }
        out
    }

    /// How the texts are cut into segments.
    fn cutting_form(&self, coming: &Coming, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let this = cx.entity().downgrade();
        let choice = |id: &'static str, labels: [&str; 2], on: bool, set: fn(&mut Coming, bool)| {
            let this = this.clone();
            let radios = labels.into_iter().enumerate();
            RadioGroup::vertical(id)
                .children(radios.map(|(i, l)| Radio::new((id, i)).label(t(l))))
                .selected_index(Some(usize::from(on)))
                .on_change(move |i, _, cx| {
                    let on = *i == 1;
                    this.update(cx, |this, cx| {
                        if let Some(coming) = &mut this.coming {
                            set(coming, on);
                        }
                        cx.notify();
                    })
                    .ok();
                })
        };
        let part = |name: &str, choice: RadioGroup| {
            div()
                .flex_none()
                .child(div().pb_1().child(t(name)))
                .child(choice)
        };
        let segments = choice(
            "cut",
            ["cut.sentences", "cut.whole"],
            coming.uncut,
            |c, on| c.uncut = on,
        );
        let breaks = choice(
            "breaks",
            ["cut.breaks.text", "cut.breaks.tags"],
            coming.breaks_as_tags,
            |c, on| c.breaks_as_tags = on,
        );
        let forms = choice(
            "forms",
            ["cut.forms.apart", "cut.forms.whole"],
            coming.whole_messages,
            |c, on| c.whole_messages = on,
        );
        let mut out = vec![
            div()
                .pt_3()
                .text_color(self.look.text2)
                .child(t("cut.title"))
                .child(self.hint(t("cut.help")))
                .into_any_element(),
            div()
                .pt_1()
                .flex()
                .flex_wrap()
                .gap_x_6()
                .gap_y_3()
                .child(part("cut.segments", segments))
                .child(part("cut.breaks", breaks))
                .child(part("cut.forms", forms))
                .into_any_element(),
        ];
        if !coming.uncut {
            out.extend(self.cuts_form(coming, cx));
        }
        out
    }

    // ------------------------------------------------------------------ pseudo-translation

    pub fn pseudo_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let making = &self.making;
        let choice =
            |id: &'static str, labels: Vec<String>, on: bool, set: fn(&mut Making, bool)| {
                let this = this.clone();
                let radios = labels.into_iter().enumerate();
                let radios = RadioGroup::vertical(id)
                    .children(radios.map(|(i, l)| Radio::new((id, i)).label(l)))
                    .selected_index(Some(usize::from(on)))
                    .on_change(move |i, _, cx| {
                        let on = *i == 1;
                        this.update(cx, |this, cx| {
                            set(&mut this.making, on);
                            cx.notify();
                        })
                        .ok();
                    });
                radios.into_any_element()
            };
        let check = |id: &'static str, on: bool, set: fn(&mut Making, bool)| {
            let this = this.clone();
            Checkbox::new(id)
                .label(t(&format!("pseudo.{id}")))
                .checked(on)
                .on_change(move |on, _, cx| {
                    let on = *on;
                    this.update(cx, |this, cx| {
                        set(&mut this.making, on);
                        cx.notify();
                    })
                    .ok();
                })
                .into_any_element()
        };
        let step = |id: &'static str, label: &'static str, by: i32| {
            Button::new(id)
                .small()
                .label(label)
                .accessibility_label(t(&format!("pseudo.{id}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let longer = &mut this.making.how.longer;
                    *longer = longer.saturating_add_signed(by).min(LONGEST);
                    cx.notify();
                }))
        };
        let language = self
            .open
            .as_ref()
            .map(|o| language(o.work.language().code()));
        let mut parts = vec![
            self.heading(t("fill.where")).into_any_element(),
            choice(
                "pseudo-where",
                vec![t("fill.where.document"), t("fill.where.all")],
                making.all,
                |m, on| m.all = on,
            ),
            self.heading(t("pseudo.languages")).into_any_element(),
            choice(
                "pseudo-languages",
                vec![language.unwrap_or_default(), t("pseudo.languages.all")],
                making.languages,
                |m, on| m.languages = on,
            ),
            self.heading(t("pseudo.into")).into_any_element(),
            choice(
                "pseudo-into",
                vec![t("pseudo.into.files"), t("pseudo.into.here")],
                making.here,
                |m, on| m.here = on,
            ),
            self.heading(t("pseudo.how")).into_any_element(),
            check("accents", making.how.accents, |m, on| m.how.accents = on),
            check("brackets", making.how.brackets, |m, on| {
                m.how.brackets = on;
            }),
            div()
                .pt_1()
                .flex()
                .items_center()
                .gap_2()
                .child(t("pseudo.longer"))
                .child(step("less", "−", -10))
                .child(format!("{}%", making.how.longer))
                .child(step("more", "+", 10))
                .into_any_element(),
            div()
                .pt_4()
                .flex()
                .child(
                    Button::new("pseudo-now")
                        .primary()
                        .label(if making.here {
                            t("pseudo.now.here")
                        } else {
                            t("pseudo.now")
                        })
                        .on_click(cx.listener(|this, _, window, cx| this.make_pseudo(window, cx))),
                )
                .into_any_element(),
        ];
        if !making.too_long.is_empty() {
            let title = tw("pseudo.too_long", &[&making.too_long.len()]);
            parts.push(self.heading(title).into_any_element());
            let several = making.languages;
            for l in making.too_long.iter().take(200) {
                let mut place = format!("{} {}", l.document, l.number);
                if several {
                    place = format!("{place}, {}", l.language);
                }
                let length = format!("{}/{}", l.length, l.most);
                let source = l.source.written().replace('\n', " ");
                parts.push(
                    div()
                        .flex()
                        .gap_3()
                        .py(px(3.))
                        .border_b_1()
                        .border_color(self.look.border)
                        .child(div().w(px(250.)).flex_none().child(place))
                        .child(
                            div()
                                .w(px(70.))
                                .flex_none()
                                .text_color(self.look.error_text)
                                .child(length),
                        )
                        .child(div().flex_1().min_w_0().child(source))
                        .into_any_element(),
                );
            }
        }
        self.framed_page(t("command.pseudo"), t("pseudo.help"), parts, cx)
            .into_any_element()
    }

    fn make_pseudo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let documents: Vec<Document> = if self.making.all {
            o.work.documents().to_vec()
        } else {
            o.work.document().cloned().into_iter().collect()
        };
        let languages = if self.making.languages {
            o.work.languages()
        } else {
            vec![o.work.language().clone()]
        };
        if self.making.here {
            let done = o.work.pseudo_here(&documents, &languages, self.making.how);
            if let Some(n) = self.tell(done, cx) {
                self.leave_page(window, cx);
                self.rows_changed(None, window, cx);
                self.say(tw("pseudo.done.here", &[&n]), cx);
            }
            return;
        }
        let made = o.work.pseudo(&documents, &languages, self.making.how);
        let Some(made) = self.tell(made, cx) else {
            return;
        };
        let text = tw("pseudo.done", &[&made.files, &made.folder.display()]);
        self.making.too_long = made.too_long;
        self.say_with_file(text, &made.folder, cx);
    }

    // ------------------------------------------------------------------ TMs

    pub fn memories_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let Some(o) = &self.open else {
            return div().into_any_element();
        };
        let mut parts: Vec<AnyElement> = Vec::new();
        let used = o.work.memories().unwrap_or_default();
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        if used.is_empty() {
            let none = div().py_2().text_color(look.text3).child(t("tms.none"));
            parts.push(none.into_any_element());
        }
        let master = o.work.master(o.work.language()).unwrap_or_default();
        let has_master = master.is_some();
        for (i, a) in used.into_iter().enumerate() {
            let is_master = master.as_ref().is_some_and(|m| m.id == a.id);
            let path = folder.join(&a.path);
            let name = path
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let place = if path.is_file() {
                path.display().to_string()
            } else {
                tw("start.gone", &[&path.display()])
            };
            let this = cx.entity().downgrade();
            let (stored, id) = (a.path.clone(), a.id);
            let (that, for_master) = (cx.entity().downgrade(), a.clone());
            let (for_import, for_export) = (path.clone(), path.clone());
            let for_list = path.clone();
            parts.push(
                div()
                    .py_2()
                    .border_b_1()
                    .border_color(look.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                                    .child(self.hint(place)),
                            )
                            .child(
                                Button::new(("tm-entries-of", i))
                                    .small()
                                    .label(t("bases.open"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_tm(for_list.clone(), None, window, cx);
                                    })),
                            )
                            .child(
                                Button::new(("tmx-in", i))
                                    .small()
                                    .label(t("tms.import"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let to = for_import.clone();
                                        this.ask_files(
                                            t("tms.import"),
                                            true,
                                            move |this, files, _, cx| {
                                                this.import_tmx(&to, files, cx);
                                            },
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new(("tmx-out", i))
                                    .small()
                                    .label(t("tms.export"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.ask_tmx(&for_export, window, cx);
                                    })),
                            )
                            .child(
                                Button::new(("detach", i))
                                    .small()
                                    .ghost()
                                    .label(t("new.files.remove"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(o) = &mut this.open {
                                            let done = o.work.detach(id);
                                            this.tell(done, cx);
                                            this.load_matches(cx);
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .pt_1()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(
                                Switch::new(("writes", i))
                                    .checked(a.writes)
                                    .label(t("tms.writes"))
                                    .on_change(move |on, _, cx| {
                                        this.update(cx, |this, cx| {
                                            if let Some(o) = &mut this.open {
                                                let mut done = o.work.attach(&stored, *on);
                                                if *on && is_master {
                                                    // each segment that is confirmed is no finished work
                                                    done =
                                                        done.and_then(|()| o.work.set_master(None));
                                                }
                                                this.tell(done, cx);
                                                this.load_matches(cx);
                                            }
                                            cx.notify();
                                        })
                                        .ok();
                                    }),
                            )
                            .child(
                                Switch::new(("master", i))
                                    .checked(is_master)
                                    .label(t("tms.master"))
                                    .on_change(move |on, _, cx| {
                                        that.update(cx, |this, cx| {
                                            if let Some(o) = &mut this.open {
                                                let tm = on.then_some(&for_master);
                                                let done = o.work.set_master(tm);
                                                this.tell(done, cx);
                                                this.load_matches(cx);
                                            }
                                            cx.notify();
                                        })
                                        .ok();
                                    }),
                            ),
                    )
                    .into_any_element(),
            );
        }
        parts.push(
            div()
                .pt_4()
                .flex()
                .gap_2()
                .child(
                    Button::new("tm-new")
                        .primary()
                        .label(t("tms.new"))
                        .on_click(cx.listener(|this, _, window, cx| this.new_tm(window, cx))),
                )
                .child(
                    Button::new("tm-add")
                        .label(t("tms.add"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.ask_files(
                                t("tms.add"),
                                true,
                                |this, files, window, cx| this.take_tms(files, window, cx),
                                window,
                                cx,
                            );
                        })),
                )
                .into_any_element(),
        );
        parts.push(self.hint(t("tms.add.help")).pt_2().into_any_element());
        parts.push(self.hint(t("tms.master.help")).pt_1().into_any_element());
        if has_master {
            parts.push(
                div()
                    .pt_2()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("tm-to-master")
                            .small()
                            .label(t("tms.master.now"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                let action = Action {
                                    what: What::Master,
                                    ..Action::default()
                                };
                                let Some(o) = &this.open else {
                                    return;
                                };
                                let to = o.work.language().clone();
                                let all: Vec<_> = o.work.documents().iter().map(|d| d.id).collect();
                                this.do_actions(&[action], &all, &[to], window, cx);
                            })),
                    )
                    .child(
                        Button::new("tm-actions")
                            .small()
                            .ghost()
                            .label(t("tms.master.when"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.enter_page(Page::Actions, window, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        parts.extend(self.progress_bar(cx));
        let title = tw("tms.title", &[&language(o.work.language().code())]);
        self.framed_page(title, t("tms.help"), parts, cx)
            .into_any_element()
    }

    fn new_tm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_tm_then(window, cx, |_, _, _| {});
    }

    /// Asks where a new TM goes, makes it for the project, and does something with it.
    pub fn new_tm_then(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
    ) {
        let Some(o) = &self.open else {
            return;
        };
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        let name = format!(
            "{} {}-{}.omegatm",
            o.work.name(),
            o.work.source_language(),
            o.work.language()
        );
        self.ask_new_file(
            &folder,
            &name,
            |this, path, _, cx| {
                let path = path.with_extension("omegatm");
                if this.make_tm(&path, true, cx) {
                    then(this, path, cx);
                }
            },
            window,
            cx,
        );
    }

    /// Makes an empty TM for the open languages and uses it. Whether it is there.
    fn make_tm(&mut self, path: &Path, writes: bool, cx: &mut Context<Self>) -> bool {
        let Some(o) = &mut self.open else {
            return false;
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let (from, to) = (o.work.source_language().clone(), o.work.language().clone());
        let done =
            Memory::create(path, &name, &from, &to).and_then(|_| o.work.attach(path, writes));
        let done = self.tell(done, cx).is_some();
        if done {
            self.load_matches(cx);
        }
        cx.notify();
        done
    }

    /// Files dropped on the page of TMs or chosen there: TMs are used, and TMX files become TMs beside the project.
    pub fn take_tms(&mut self, files: Vec<PathBuf>, _: &mut Window, cx: &mut Context<Self>) {
        for file in files {
            let is = |e: &str| file.extension().is_some_and(|x| x.eq_ignore_ascii_case(e));
            if is("tmx") {
                let Some(o) = &self.open else {
                    return;
                };
                let folder = o.work.path().parent().unwrap_or(Path::new(""));
                let name = file.file_stem().unwrap_or_default().to_string_lossy();
                let code = o.work.language().code();
                let to = folder.join(format!("{name} {code}.omegatm"));
                let writes = o.work.needs_memory().unwrap_or_default();
                if to.exists() || self.make_tm(&to, writes, cx) {
                    self.import_tmx(&to, vec![file], cx);
                }
                continue;
            }
            let Some(o) = &mut self.open else {
                return;
            };
            let fits = Memory::open(&file)
                .and_then(|m| m.is_for(o.work.source_language(), o.work.language()));
            let done = fits.and_then(|()| {
                let writes = o.work.needs_memory()?;
                o.work.attach(&file, writes)
            });
            if self.tell(done, cx).is_some() {
                self.load_matches(cx);
            }
        }
        cx.notify();
    }

    fn import_tmx(&mut self, to: &Path, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.busy = Some(Busy::new(0));
        let to = to.to_owned();
        let done = cx.background_executor().spawn(async move {
            let mut memory = Memory::open(&to)?;
            let mut sum = tmx::Imported::default();
            for file in files {
                let from = std::fs::File::open(&file)
                    .map_err(|e| Error::new("file.not_read", &[&file.display(), &e]))?;
                let one = tmx::import(from, &mut memory)?;
                sum.entries += one.entries;
                sum.left_out += one.left_out;
            }
            Ok::<_, Error>(sum)
        });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |this, cx| {
                this.busy = None;
                if let Some(sum) = this.tell(done, cx) {
                    this.say(tw("tms.imported", &[&sum.entries, &sum.left_out]), cx);
                    this.load_matches(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn ask_tmx(&mut self, tm: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let folder = tm.parent().unwrap_or(Path::new("")).to_owned();
        let name = format!(
            "{}.tmx",
            tm.file_stem().unwrap_or_default().to_string_lossy()
        );
        let tm = tm.to_owned();
        self.ask_new_file(
            &folder,
            &name,
            move |_, to, _, cx| {
                let written = to.clone();
                let done = cx.background_executor().spawn(async move {
                    let memory = Memory::open(&tm)?;
                    let mut new = to.as_os_str().to_owned();
                    new.push(".new");
                    let wrong =
                        |e: std::io::Error| Error::new("file.not_written", &[&to.display(), &e]);
                    let count = tmx::export(&memory, std::fs::File::create(&new).map_err(wrong)?)?;
                    std::fs::rename(&new, &to).map_err(wrong)?;
                    Ok::<_, Error>(count)
                });
                cx.spawn(async move |this, cx| {
                    let done = done.await;
                    this.update(cx, |this, cx| {
                        if let Some(count) = this.tell(done, cx) {
                            let text = tw("tms.exported", &[&written.display(), &count]);
                            this.say_with_file(text, &written, cx);
                        }
                    })
                    .ok();
                })
                .detach();
            },
            window,
            cx,
        );
    }

    // ------------------------------------------------------------------ pre-translation

    pub fn fill_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let f = &self.filler;
        let this = cx.entity().downgrade();
        let row = |name: String, control: AnyElement| {
            div()
                .pt_3()
                .child(self.heading(name).pt_0())
                .child(control)
                .into_any_element()
        };
        let group =
            |id: &'static str, labels: Vec<String>, on: usize, set: fn(&mut Filler, usize)| {
                let this = this.clone();
                RadioGroup::vertical(id)
                    .children(
                        labels
                            .into_iter()
                            .enumerate()
                            .map(|(i, l)| Radio::new((id, i)).label(l)),
                    )
                    .selected_index(Some(on))
                    .on_change(move |i, _, cx| {
                        let i = *i;
                        this.update(cx, |this, cx| {
                            set(&mut this.filler, i);
                            cx.notify();
                        })
                        .ok();
                    })
                    .into_any_element()
            };
        let check = |id: &'static str, on: bool, set: fn(&mut Filler, bool)| {
            let this = this.clone();
            Checkbox::new(id)
                .label(t(&format!("fill.{id}")))
                .checked(on)
                .on_change(move |on, _, cx| {
                    let on = *on;
                    this.update(cx, |this, cx| {
                        set(&mut this.filler, on);
                        cx.notify();
                    })
                    .ok();
                })
        };
        let rate = |r: &u8| match r {
            102 => t("fill.rate.102"),
            101 => t("fill.rate.101"),
            100 => t("fill.rate.100"),
            r => tw("fill.rate.fuzzy", &[r]),
        };
        let lowest = RATES.iter().position(|r| *r == f.lowest).unwrap_or(2);
        let confirm = [0, 102, 101, 100];
        let confirm_now = confirm.iter().position(|r| *r == f.confirm_from);
        let mut confirm_labels = vec![t("fill.confirm.none")];
        confirm_labels.extend(confirm[1..].iter().map(rate));
        let overwrite = [
            Overwrite::Nothing,
            Overwrite::Filled,
            Overwrite::Unconfirmed,
        ];
        let overwrite_now = overwrite.iter().position(|w| *w == f.overwrite);
        let busy = self.busy.is_some();
        let manages = self.link.as_ref().is_none_or(|l| l.manager);
        let mut parts = vec![
            row(
                t("fill.where"),
                group(
                    "where",
                    if manages {
                        vec![
                            self.in_this(),
                            t("fill.where.all"),
                            t("fill.where.languages"),
                        ]
                    } else {
                        vec![self.in_this(), t("fill.where.all")]
                    },
                    if f.languages { 2 } else { usize::from(f.all) },
                    |f, i| (f.all, f.languages) = (i > 0, i == 2),
                ),
            ),
            row(
                t("fill.lowest"),
                group(
                    "lowest",
                    RATES.iter().map(rate).collect(),
                    lowest,
                    |f, i| {
                        f.lowest = RATES.get(i).copied().unwrap_or(100);
                    },
                ),
            ),
            row(
                t("fill.overwrite"),
                group(
                    "overwrite",
                    ["nothing", "filled", "unconfirmed"]
                        .iter()
                        .map(|w| t(&format!("fill.overwrite.{w}")))
                        .collect(),
                    overwrite_now.unwrap_or_default(),
                    |f, i| {
                        f.overwrite = match i {
                            0 => Overwrite::Nothing,
                            1 => Overwrite::Filled,
                            _ => Overwrite::Unconfirmed,
                        }
                    },
                ),
            ),
            row(
                t("fill.confirm"),
                group(
                    "confirm",
                    confirm_labels,
                    confirm_now.unwrap_or_default(),
                    |f, i| f.confirm_from = [0, 102, 101, 100].get(i).copied().unwrap_or(0),
                ),
            ),
            self.hint(t("fill.confirm.help")).into_any_element(),
            div()
                .pt_2()
                .child(
                    check("lock", f.lock && f.confirm_from > 0, |f, on| f.lock = on)
                        .disabled(f.confirm_from == 0 || !manages),
                )
                .into_any_element(),
            div()
                .pt_4()
                .flex()
                .child(
                    Button::new("fill-now")
                        .primary()
                        .disabled(busy)
                        .label(t("fill.now"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.pretranslate(window, cx);
                        })),
                )
                .into_any_element(),
        ];
        parts.extend(self.progress_bar(cx));
        self.framed_page(t("command.pretranslate"), t("fill.help"), parts, cx)
            .into_any_element()
    }

    fn pretranslate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let f = &self.filler;
        if self.link.is_some() {
            let how = Pretranslation {
                lowest: f.lowest,
                confirm_from: f.confirm_from,
                lock: f.lock && f.confirm_from > 0,
            };
            let (what, overwrite) = ((f.all, f.languages), f.overwrite);
            return self.pretranslate_there(what, how, overwrite, window, cx);
        }
        if f.languages {
            let how = Pretranslation {
                lowest: f.lowest,
                confirm_from: f.confirm_from,
                lock: f.lock && f.confirm_from > 0,
            };
            let overwrite = f.overwrite;
            let languages = self.open.as_ref().map(|o| o.work.languages());
            return self.fill_languages(
                languages.unwrap_or_default(),
                how,
                overwrite,
                Vec::new(),
                cx,
            );
        }
        let how = Filling {
            lowest: f.lowest,
            sure_from: if f.confirm_from == 0 {
                101
            } else {
                f.confirm_from
            },
            only_clear: true,
        };
        let confirm = f.confirm_from > 0;
        let lock_them = f.lock && confirm;
        let (overwrite, all) = (f.overwrite, f.all);
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(shelf) = o.matches.shelf.clone() else {
            return self.say(t("match.opening"), cx);
        };
        let wanted = o.work.to_fill(all, overwrite);
        let changes = o.work.take_changes();
        let Some(wanted) = self.tell(wanted, cx) else {
            return;
        };
        let count = wanted.len();
        let (done, stop) = self.begin_busy(count, cx);
        let fills = cx.background_executor().spawn(async move {
            apply(&mut lock(&shelf), changes)?;
            let mut out: Vec<Fill> = Vec::new();
            for w in wanted {
                if stop.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                out.extend(lock(&shelf).fill(&w, &how)?);
                done.fetch_add(1, Ordering::Relaxed);
            }
            Ok::<_, Error>(Some(out))
        });
        cx.spawn(async move |this, cx| {
            let fills = fills.await;
            this.update(cx, |this, cx| {
                this.busy = None;
                let Some(Some(fills)) = this.tell(fills, cx) else {
                    return cx.notify();
                };
                let Some(o) = &mut this.open else {
                    return;
                };
                let kept = o.work.fill(&fills, confirm, lock_them);
                if this.tell(kept, cx).is_none() {
                    return;
                }
                let sure = fills.iter().filter(|f| f.sure && confirm).count();
                let unclear = fills.iter().filter(|f| f.unclear && confirm).count();
                let mut text = tw("fill.done", &[&fills.len(), &(count - fills.len()), &sure]);
                if unclear > 0 {
                    text.push(' ');
                    text.push_str(&tw("fill.unclear", &[&unclear]));
                }
                if let Some(o) = &mut this.open {
                    o.progress = o.work.progress();
                }
                this.load_matches(cx);
                this.say(text, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Pre-translates all documents into these languages, one after the other. What came of it is said after `said`.
    pub fn fill_languages(
        &mut self,
        languages: Vec<Language>,
        how: Pretranslation,
        overwrite: Overwrite,
        mut said: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(o) = &self.open else {
            return;
        };
        let project = o.work.path().to_owned();
        let (done, stop) = self.begin_busy(0, cx);
        cx.spawn(async move |this, cx| {
            for to in languages {
                let begun = this.update(cx, |this, cx| {
                    let o = this.open.as_ref().filter(|o| o.work.path() == project)?;
                    let from = o.work.source_language().clone();
                    let read = o.work.for_fill(&to, overwrite);
                    let read = this.tell(read, cx)?;
                    if let Some(busy) = &mut this.busy {
                        busy.all += read.2.len();
                    }
                    Some((from, read))
                });
                let Ok(Some((from, (own, tms, wanted)))) = begun else {
                    break;
                };
                let (done, stop) = (Arc::clone(&done), Arc::clone(&stop));
                let (count, target) = (wanted.len(), to.clone());
                let fills = cx.background_executor().spawn(async move {
                    // a TM that is not there is said when the matches are loaded
                    let (mut shelf, _) = Shelf::open(&from, &target, &tms, own)?;
                    let mut out: Vec<Fill> = Vec::new();
                    for w in wanted {
                        if stop.load(Ordering::Relaxed) {
                            return Ok(None);
                        }
                        out.extend(shelf.fill(&w, &how.filling())?);
                        done.fetch_add(1, Ordering::Relaxed);
                    }
                    Ok::<_, Error>(Some(out))
                });
                let fills = fills.await;
                let kept = this.update(cx, |this, cx| {
                    let fills = this.tell(fills, cx)??;
                    let o = this.open.as_mut().filter(|o| o.work.path() == project)?;
                    let kept = o.work.fill_in(&to, &fills, how.confirms(), how.lock);
                    this.tell(kept, cx)?;
                    Some(tw(
                        "fill.language",
                        &[&language(to.code()), &fills.len(), &count],
                    ))
                });
                let Ok(Some(text)) = kept else {
                    break;
                };
                said.push(text);
            }
            this.update(cx, |this, cx| {
                this.busy = None;
                if let Some(o) = &mut this.open
                    && o.work.path() == project
                {
                    o.progress = o.work.progress();
                    this.load_matches(cx);
                    if !said.is_empty() {
                        this.say_all(said, &[], cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------------ long work

    pub fn begin_busy(
        &mut self,
        all: usize,
        cx: &mut Context<Self>,
    ) -> (Arc<AtomicUsize>, Arc<std::sync::atomic::AtomicBool>) {
        let busy = Busy::new(all);
        let out = busy.handles();
        self.busy = Some(busy);
        self.watch_busy(cx);
        cx.notify();
        out
    }

    /// The bars move by themselves.
    pub fn watch_busy(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let pause = cx.background_executor().timer(Duration::from_millis(150));
                pause.await;
                let on = this.update(cx, |this, cx| {
                    cx.notify();
                    this.busy.is_some() || this.automation.busy.is_some()
                });
                if !on.unwrap_or_default() {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn progress_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let stop = |this: &mut Self| this.busy = None;
        Some(self.bar_of(self.busy.as_ref()?, stop, cx))
    }

    /// How far something is, and a button to stop it.
    pub fn bar_of(&self, busy: &Busy, stop: fn(&mut Self), cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let done = busy.done.load(Ordering::Relaxed);
        #[allow(clippy::cast_precision_loss)]
        let part = if busy.all == 0 {
            1.
        } else {
            done as f32 / busy.all as f32
        };
        let words = busy.words();
        div()
            .pt_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(words)
                    .when(busy.all > 0, |d| {
                        d.child(Button::new("stop").small().label(t("busy.stop")).on_click(
                            cx.listener(move |this, _, _, cx| {
                                stop(this);
                                cx.notify();
                            }),
                        ))
                    }),
            )
            .child(
                div()
                    .mt_1()
                    .h(px(4.))
                    .rounded(px(2.))
                    .bg(look.border)
                    .child(
                        div()
                            .h_full()
                            .rounded(px(2.))
                            .w(relative(part))
                            .bg(look.accent),
                    ),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------------ analysis

    fn analyse(&mut self, cx: &mut Context<Self>) {
        self.analysis = None;
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(shelf) = o.matches.shelf.clone() else {
            return self.say(t("match.opening"), cx);
        };
        let documents = o.work.documents().to_vec();
        let wanted: Result<Vec<(String, Vec<Wanted>)>, Error> = documents
            .iter()
            .map(|d| Ok((d.name.clone(), o.work.wanted_in(d, |_| true)?)))
            .collect();
        let changes = o.work.take_changes();
        let Some(wanted) = self.tell(wanted, cx) else {
            return;
        };
        let count = wanted.iter().map(|(_, w)| w.len()).sum();
        let (done, stop) = self.begin_busy(count, cx);
        let counted = cx.background_executor().spawn(async move {
            apply(&mut lock(&shelf), changes)?;
            let mut analysis = Analysis::default();
            let mut out = Vec::new();
            for (name, wanted) in wanted {
                let mut bands = Bands::default();
                for w in &wanted {
                    if stop.load(Ordering::Relaxed) {
                        return Ok(None);
                    }
                    lock(&shelf).analyse(&mut analysis, &mut bands, w, &name)?;
                    done.fetch_add(1, Ordering::Relaxed);
                }
                out.push((name, bands));
            }
            Ok::<_, Error>(Some(out))
        });
        cx.spawn(async move |this, cx| {
            let counted = counted.await;
            this.update(cx, |this, cx| {
                this.busy = None;
                if let Some(Some(counted)) = this.tell(counted, cx) {
                    this.analysis = Some(counted);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn analysis_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut parts: Vec<AnyElement> = Vec::new();
        parts.extend(self.progress_bar(cx));
        if let Some(documents) = &self.analysis {
            parts.push(self.weights_form(cx));
            parts.push(
                div()
                    .pt_4()
                    .flex()
                    .child(
                        Button::new("csv")
                            .label(t("analysis.save"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_analysis(window, cx);
                            })),
                    )
                    .into_any_element(),
            );
            let mut total = Bands::default();
            documents.iter().for_each(|(_, b)| total.add(b));
            if documents.len() > 1 {
                parts.push(self.bands(t("analysis.total"), &total));
            }
            for (name, bands) in documents {
                parts.push(self.bands(name.clone(), bands));
            }
        }
        self.framed_page(t("command.analyse"), t("analysis.help"), parts, cx)
            .into_any_element()
    }

    fn bands(&self, name: String, bands: &Bands) -> AnyElement {
        let look = self.look;
        let cell = |text: String, colour: Rgba| {
            div()
                .w(px(82.))
                .flex_none()
                .text_right()
                .text_color(colour)
                .child(text)
        };
        let line = |name: String, cells: Vec<String>, colour: Rgba| {
            div()
                .flex()
                .py(px(2.))
                .border_b_1()
                .border_color(look.border)
                .child(div().w(px(130.)).flex_none().text_color(colour).child(name))
                .children(cells.into_iter().map(|c| cell(c, colour)))
        };
        let heads = [
            "segments",
            "words",
            "characters",
            "tags",
            "head.added",
            "head.edited",
            "head.deleted",
            "head.weighted",
        ];
        let head = heads.map(|h| t(&format!("analysis.{h}"))).to_vec();
        let weights = self.settings.weights;
        let of = |l: &omegaq_core::tm::analysis::Line, fuzzy: bool, counts: f64| {
            let s = l.size;
            let mut out: Vec<String> = [l.segments, s.words, s.characters, s.tags]
                .map(|n| n.to_string())
                .to_vec();
            if fuzzy {
                let (w, t) = (l.words, l.tags);
                let all = [
                    (w.added, t.added),
                    (w.replaced, t.replaced),
                    (w.deleted, t.deleted),
                ];
                out.extend(all.map(|(w, t)| number(weights.differing(w, t))));
            } else {
                out.extend([const { String::new() }; 3]);
            }
            out.push(number(counts));
            out
        };
        let rows = Band::ALL.into_iter().map(|b| {
            let l = bands.get(b);
            let colour = if l.segments > 0 {
                look.text
            } else {
                look.text3
            };
            line(
                band_name(b),
                of(l, b.is_fuzzy(), weights.in_band(bands, b)),
                colour,
            )
        });
        let rows: Vec<_> = rows.collect();
        let total = bands.total();
        div()
            .child(self.heading(name))
            .child(line(String::new(), head, look.text2))
            .children(rows)
            .child(
                line(
                    t("analysis.total"),
                    of(&total, true, weights.words(bands)),
                    look.text,
                )
                .font_weight(FontWeight::SEMIBOLD),
            )
            .into_any_element()
    }

    fn save_analysis(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(documents)) = (&self.open, &self.analysis) else {
            return;
        };
        let table = csv(documents, &self.settings.weights, &analysis_word);
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        let name = tw("analysis.file", &[&o.work.name(), o.work.language()]);
        self.ask_new_file(
            &folder,
            &name,
            move |this, to, _, cx| {
                let done = std::fs::write(&to, table.as_bytes())
                    .map_err(|e| Error::new("file.not_written", &[&to.display(), &e]));
                if this.tell(done, cx).is_some() {
                    this.say_with_file(tw("export.done", &[&to.display()]), &to, cx);
                }
            },
            window,
            cx,
        );
    }
}
