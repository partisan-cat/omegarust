// SPDX-License-Identifier: GPL-3.0-or-later
//! The terms of the open segment, and the pages of the project's term bases and of their entries.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::{
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState, TextDecoration},
        switch::Switch,
        tooltip::Tooltip,
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    project::SegmentId,
    terms::{Base, By, Entry, Glossary, Hit, Target, Term},
};

use crate::{
    editor::{Editor, Page, Side},
    entry::EntryForm,
    faces::View,
    look::Look,
    texts::{language, t, tw},
    work::Work,
};

/// So many entries of a term base are drawn; with more, the search needs another word.
const SHOWN: usize = 200;

/// The term bases of the open language, and what they say about the open segment.
#[derive(Debug, Default)]
pub struct Terms {
    /// `None` while they are read.
    pub glossary: Option<Arc<Glossary>>,
    /// Which reading it is: an older one that ends later is not wanted any more.
    number: u64,
    pub hits: Vec<Hit>,
    hits_for: Option<SegmentId>,
}

/// The entries of a term base, on their page.
pub struct Browser {
    path: PathBuf,
    base: Base,
    pub query: Entity<InputState>,
    _subscription: Subscription,
}

/// Today and now, as a term base has it.
pub fn now() -> String {
    jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Lines under the terms of the open source.
pub fn underlined(
    view: &View,
    text: &omegaq_core::Text,
    hits: &[Hit],
    look: Look,
) -> Vec<TextDecoration> {
    let style = HighlightStyle {
        underline: Some(UnderlineStyle {
            thickness: px(1.),
            color: Some(look.accent.into()),
            wavy: false,
        }),
        ..HighlightStyle::default()
    };
    let mut end = 0;
    let mut out = Vec::new();
    for r in hits.iter().flat_map(|h| &h.places) {
        let part = view.part(text, r);
        // the longest one, where one term is in another
        if part.start >= end && !part.is_empty() {
            end = part.end;
            out.push(TextDecoration::new(part, style));
        }
    }
    out
}

impl Work {
    /// A name for a term base beside the project.
    fn new_base(&self) -> String {
        format!(
            "{} {}-{}.tsv",
            self.name(),
            self.source_language(),
            self.language()
        )
    }
}

impl Editor {
    /// Reads the term bases of the open language, in the background.
    pub fn load_terms(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        o.terms.number += 1;
        let number = o.terms.number;
        let (from, to) = (o.work.source_language().clone(), o.work.language().clone());
        let files = o.work.term_files();
        let Some(files) = self.tell(files, cx) else {
            return;
        };
        let opened = cx
            .background_executor()
            .spawn(async move { Glossary::open(&from, &to, &files) });
        cx.spawn(async move |this, cx| {
            let (glossary, errors) = opened.await;
            this.update(cx, |this, cx| {
                let Some(o) = this.open.as_mut().filter(|o| o.terms.number == number) else {
                    return;
                };
                o.terms.glossary = Some(Arc::new(glossary));
                o.terms.hits_for = None;
                if let Some(e) = errors.first() {
                    this.say_bad(e.to_string(), cx);
                }
                this.find_terms(cx);
                this.load_spelling(false, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Reads them again if somebody changed one, in this program or in another.
    pub fn renew_terms(&mut self, cx: &mut Context<Self>) {
        let old = self.open.as_ref().is_some_and(|o| {
            let glossary = o.terms.glossary.as_ref();
            glossary.is_some_and(|g| g.is_old())
        });
        if old {
            self.load_terms(cx);
        }
    }

    /// The terms of the open segment, underlined in its source.
    pub fn find_terms(&mut self, cx: &mut Context<Self>) {
        let show = self.settings.show();
        let look = self.look;
        let Some(o) = &mut self.open else {
            return;
        };
        let Some(s) = o.work.get(o.active) else {
            return;
        };
        if o.terms.hits_for != Some(s.id) {
            o.terms.hits = match &o.terms.glossary {
                Some(g) if !s.header => g.of(s),
                _ => Vec::new(),
            };
            o.terms.hits_for = o.terms.glossary.as_ref().map(|_| s.id);
        }
        if !o.fixing {
            let seen = crate::faces::view(&s.source, &s.source, show);
            let mut all = seen.decorations(s.face);
            all.extend(underlined(&seen, &s.source, &o.terms.hits, look));
            self.source.update(cx, |s, cx| s.set_decorations(all, cx));
        }
        cx.notify();
    }

    /// The translations that can be put in with Ctrl and a number, after those of the TMs.
    fn numbered_terms(&self) -> Vec<&Target> {
        let hits = self.open.as_ref().map(|o| o.terms.hits.iter());
        hits.into_iter().flatten().flat_map(Hit::good).collect()
    }

    /// Puts the translation of a term where the caret is. Whether there is one with this number.
    pub fn insert_term(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(text) = self.numbered_terms().get(at).map(|t| t.text.clone()) else {
            return false;
        };
        let why = self.open.as_ref().and_then(|o| o.work.why_not(o.active));
        if let Some(why) = why {
            self.say_bad(why.to_string(), cx);
            return true;
        }
        self.target.update(cx, |s, cx| {
            s.focus(window, cx);
            s.replace(text, window, cx);
        });
        true
    }

    /// The terms of the open segment, for the pane.
    pub fn terms_found(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let Some(o) = &self.open else {
            return Vec::new();
        };
        let say = |key: &str| {
            let words = div().text_color(look.text3).child(t(key));
            vec![words.into_any_element()]
        };
        let Some(glossary) = &o.terms.glossary else {
            return say("terms.opening");
        };
        if o.terms.hits.is_empty() {
            return say(if glossary.is_empty() {
                "terms.no_base"
            } else {
                "terms.none"
            });
        }
        let mut number = o.matches.offers.len();
        let mut nth = 0;
        let mut out = Vec::new();
        for hit in &o.terms.hits {
            for target in &hit.targets {
                let Some((path, entry)) = glossary.entry(target.base, target.entry) else {
                    continue;
                };
                let mut about = vec![file_name(path)];
                let by = if entry.changed_by.is_empty() {
                    &entry.made_by
                } else {
                    &entry.changed_by
                };
                about.extend((!by.is_empty()).then(|| by.clone()));
                about.extend((!entry.domain.is_empty()).then(|| entry.domain.clone()));
                let good = !target.forbidden;
                let shown = good.then(|| {
                    number += 1;
                    nth += 1;
                    (number, nth - 1)
                });
                let label = shown.filter(|(n, _)| *n <= 9).map(|(n, _)| n.to_string());
                let tip = match &label {
                    Some(n) => tw("terms.insert", &[n]),
                    None if good => t("terms.insert.click"),
                    None => t("terms.forbidden"),
                };
                let (base, at) = (target.base, target.entry);
                let id = out.len();
                out.push(
                    div()
                        .id(("term", id))
                        .role(gpui_kit::Role::Button)
                        .aria_label(format!("{}: {}. {tip}", hit.term, target.text))
                        .flex()
                        .gap_2()
                        .py(px(4.))
                        .border_b_1()
                        .border_color(look.border)
                        .hover(|d| d.bg(look.raised))
                        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .when_some(shown, |d, (_, nth)| {
                            d.cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.insert_term(nth, window, cx);
                                }))
                        })
                        .child(
                            div()
                                .flex_none()
                                .w(px(14.))
                                .text_color(look.text3)
                                .text_size(px(11.))
                                .children(label),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_x_2()
                                        .text_size(px(13.))
                                        .child(div().text_color(look.text2).child(hit.term.clone()))
                                        .child(
                                            div()
                                                .when(!good, |d| {
                                                    d.text_color(look.error_text).line_through()
                                                })
                                                .when(good, |d| d.font_weight(FontWeight::SEMIBOLD))
                                                .child(target.text.clone()),
                                        ),
                                )
                                .when(!entry.note.is_empty(), |d| {
                                    d.child(div().text_color(look.text2).child(entry.note.clone()))
                                })
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(look.text3)
                                        .child(about.join(", ")),
                                ),
                        )
                        .child(
                            Button::new(("edit-term", id))
                                .ghost()
                                .xsmall()
                                .icon(Icon::empty().path("icons/pencil.svg"))
                                .accessibility_label(t("terms.edit"))
                                .tooltip(t("terms.edit"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.edit_hit(base, at, window, cx);
                                })),
                        )
                        .into_any_element(),
                );
            }
        }
        out
    }

    /// Opens the entry of a term of the pane.
    fn edit_hit(&mut self, base: usize, entry: usize, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.open.as_ref().and_then(|o| {
            let (path, entry) = o.terms.glossary.as_ref()?.entry(base, entry)?;
            Some((path.to_owned(), entry.clone()))
        });
        if let Some((path, entry)) = found {
            self.open_entry(path, Some(entry), window, cx);
        }
    }

    // ------------------------------------------------------------------ new terms

    /// What is selected in the source and in the translation.
    fn picked(&self, cx: &App) -> [String; 2] {
        [&self.source, &self.target].map(|state| {
            let state = state.read(cx);
            let text = state.selected_text().to_string();
            // no blocks of tags in a term
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        })
    }

    /// The term base for new terms; if the project has none, a new one beside it.
    pub fn terms_base(&mut self, cx: &mut Context<Self>) -> Option<PathBuf> {
        let o = self.open.as_mut()?;
        if let Some(path) = o.work.terms_to() {
            return Some(path);
        }
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        let name = PathBuf::from(o.work.new_base());
        let path = folder.join(&name);
        let done = if path.exists() {
            Ok(())
        } else {
            Base::create(&path)
        };
        let done = done.and_then(|()| o.work.attach_terms(&name, true));
        self.tell(done, cx)?;
        self.load_terms(cx);
        Some(path)
    }

    /// The window for a new entry, with what is selected on both sides.
    pub fn new_term(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [source, target] = self.picked(cx);
        self.save_typed(cx);
        let Some(base) = self.terms_base(cx) else {
            return;
        };
        self.open_entry(base, None, window, cx);
        if let Some(form) = &mut self.entry {
            form.fill([&source, &target], window, cx);
        }
    }

    /// Adds what is selected on both sides, without asking anything.
    pub fn quick_term(&mut self, cx: &mut Context<Self>) {
        let [source, target] = self.picked(cx);
        if source.is_empty() || target.is_empty() {
            return self.say(t("terms.pick"), cx);
        }
        let Some(path) = self.terms_base(cx) else {
            return;
        };
        let Some(o) = &self.open else {
            return;
        };
        let entry = Entry {
            source: vec![Term::typed(&source)],
            target: vec![Term::typed(&target)],
            ..Entry::default()
        };
        let person = self.settings.person();
        let by = By {
            person: &person,
            at: &now(),
        };
        let done =
            Base::open(&path, o.work.source_language(), o.work.language()).and_then(|mut b| {
                let known = b.has(&source, &target);
                if !known {
                    b.add(&entry, by)?;
                }
                Ok(known)
            });
        if let Some(known) = self.tell(done, cx) {
            let key = if known { "terms.known" } else { "terms.added" };
            self.say(tw(key, &[&source, &target, &file_name(&path)]), cx);
            self.load_terms(cx);
        }
    }

    // ------------------------------------------------------------------ the page of the term bases

    pub fn terms_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let Some(o) = &self.open else {
            return div().into_any_element();
        };
        let mut parts: Vec<AnyElement> = Vec::new();
        let used = o.work.term_bases().unwrap_or_default();
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        if used.is_empty() {
            let none = div().py_2().text_color(look.text3).child(t("bases.none"));
            parts.push(none.into_any_element());
        }
        for (i, a) in used.into_iter().enumerate() {
            let path = folder.join(&a.path);
            let place = if path.is_file() {
                path.display().to_string()
            } else {
                tw("start.gone", &[&path.display()])
            };
            let known = o.terms.glossary.as_ref().and_then(|g| {
                let (base, _) = g.bases().find(|(b, _)| b.path == path)?;
                Some(base.entries.len())
            });
            let count = known.map(|n| tw("bases.entries", &[&n]));
            let this = cx.entity().downgrade();
            let (stored, id, open) = (a.path.clone(), a.id, path.clone());
            parts.push(
                div()
                    .py_2()
                    .border_b_1()
                    .border_color(look.border)
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(file_name(&path)),
                                    )
                                    .children(count.map(|c| div().text_color(look.text2).child(c))),
                            )
                            .child(self.hint(place)),
                    )
                    .child(
                        Switch::new(("terms-writes", i))
                            .checked(a.writes)
                            .label(t("bases.writes"))
                            .on_change(move |on, _, cx| {
                                this.update(cx, |this, cx| {
                                    if let Some(o) = &mut this.open {
                                        let done = o.work.attach_terms(&stored, *on);
                                        this.tell(done, cx);
                                    }
                                    cx.notify();
                                })
                                .ok();
                            }),
                    )
                    .child(
                        Button::new(("entries", i))
                            .small()
                            .label(t("bases.open"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.browse(&open, window, cx);
                            })),
                    )
                    .child(
                        Button::new(("detach-terms", i))
                            .small()
                            .ghost()
                            .label(t("new.files.remove"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(o) = &mut this.open {
                                    let done = o.work.detach_terms(id);
                                    this.tell(done, cx);
                                    this.load_terms(cx);
                                }
                                cx.notify();
                            })),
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
                    Button::new("base-new")
                        .primary()
                        .label(t("bases.new"))
                        .on_click(cx.listener(|this, _, window, cx| this.new_base(window, cx))),
                )
                .child(
                    Button::new("base-add")
                        .label(t("bases.add"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.ask_files(
                                t("bases.add"),
                                true,
                                |this, files, _, cx| this.take_bases(files, cx),
                                window,
                                cx,
                            );
                        })),
                )
                .into_any_element(),
        );
        parts.push(self.hint(t("bases.add.help")).pt_2().into_any_element());
        let title = tw("bases.title", &[&language(o.work.language().code())]);
        self.framed_page(title, t("bases.help"), parts, cx)
            .into_any_element()
    }

    fn new_base(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        let name = o.work.new_base();
        self.ask_new_file(
            &folder,
            &name,
            |this, path, _, cx| {
                let path = if Base::is_one(&path) {
                    path
                } else {
                    path.with_extension("tsv")
                };
                let done = Base::create(&path);
                if this.tell(done, cx).is_some()
                    && let Some(o) = &mut this.open
                {
                    let done = o.work.attach_terms(&path, true);
                    this.tell(done, cx);
                    this.load_terms(cx);
                }
            },
            window,
            cx,
        );
    }

    /// Term bases dropped on their page or chosen there.
    pub fn take_bases(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        for file in files {
            let Some(o) = &mut self.open else {
                return;
            };
            let (from, to) = (o.work.source_language().clone(), o.work.language().clone());
            // a TBX is mostly somebody else's: new terms go into it when a person says so
            let tbx = file
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("tbx"));
            let writes = !tbx && o.work.terms_to().is_none();
            let done = Base::open(&file, &from, &to).and_then(|base| {
                o.work.attach_terms(&file, writes)?;
                Ok(base.entries.len())
            });
            if let Some(n) = self.tell(done, cx) {
                self.say(tw("bases.added", &[&file_name(&file), &n]), cx);
                self.load_terms(cx);
            }
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ the entries of one

    pub fn browse(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let base = Base::open(path, o.work.source_language(), o.work.language());
        let Some(base) = self.tell(base, cx) else {
            return;
        };
        let query = match &self.browser {
            Some(b) if b.path == path => b.query.clone(),
            _ => cx.new(|cx| InputState::new(window, cx).placeholder(t("entries.search"))),
        };
        let subscription = cx.subscribe_in(&query, window, |_, _, e: &InputEvent, _, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        });
        query.update(cx, |s, cx| s.focus(window, cx));
        self.browser = Some(Browser {
            path: path.to_owned(),
            base,
            query,
            _subscription: subscription,
        });
        self.page = Page::Entries;
        cx.notify();
    }

    pub fn entries_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let Some(b) = &self.browser else {
            return div().into_any_element();
        };
        let query = b.query.read(cx).value().trim().to_lowercase();
        let has = |e: &Entry| {
            let mut all = e.source.iter().chain(&e.target).map(|t| &t.text);
            query.is_empty()
                || all.any(|t| t.to_lowercase().contains(&query))
                || e.note.to_lowercase().contains(&query)
        };
        let found: Vec<&Entry> = b.base.entries.iter().filter(|e| has(e)).collect();
        let mut parts = vec![
            div()
                .flex()
                .gap_2()
                .pb_2()
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&b.query).small().aria_label(t("entries.search"))),
                )
                .child(
                    Button::new("entry-new")
                        .small()
                        .primary()
                        .label(t("entries.new"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(path) = this.browser.as_ref().map(|b| b.path.clone()) {
                                this.open_entry(path, None, window, cx);
                            }
                        })),
                )
                .child(
                    Button::new("entries-out")
                        .small()
                        .label(t("entries.save_as"))
                        .tooltip(t("entries.save_as.help"))
                        .on_click(cx.listener(|this, _, window, cx| this.save_base_as(window, cx))),
                )
                .into_any_element(),
        ];
        let shown = found.len().min(SHOWN);
        let count = if shown < found.len() {
            tw("entries.more", &[&shown, &found.len()])
        } else {
            tw("bases.entries", &[&shown])
        };
        parts.push(self.hint(count).into_any_element());
        let texts = |all: &[Term]| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_wrap()
                .gap_x_2()
                .children(all.iter().map(|t| {
                    let bad = t.matching.is_forbidden();
                    div()
                        .when(bad, |d| d.text_color(look.error_text).line_through())
                        .child(t.text.clone())
                }))
        };
        for (i, entry) in found.into_iter().take(SHOWN).enumerate() {
            let (path, own) = (b.path.clone(), entry.clone());
            parts.push(
                div()
                    .id(("entry", i))
                    .py(px(5.))
                    .px_1()
                    .border_b_1()
                    .border_color(look.border)
                    .flex()
                    .gap_4()
                    .child(texts(&entry.source))
                    .child(texts(&entry.target))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(look.text2)
                            .child(entry.note.clone()),
                    )
                    .role(gpui_kit::Role::Button)
                    .aria_label(t("terms.edit"))
                    .cursor_pointer()
                    .hover(|d| d.bg(look.raised))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_entry(path.clone(), Some(own.clone()), window, cx);
                    }))
                    .into_any_element(),
            );
        }
        let help = b.path.display().to_string();
        self.framed_page(file_name(&b.path), help, parts, cx)
            .into_any_element()
    }

    /// Writes the term base in sight to another file: TBX for other programs, or a table.
    fn save_base_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &self.browser else {
            return;
        };
        let folder = b.path.parent().unwrap_or(Path::new("")).to_owned();
        let is_tbx = b.path.extension().is_some_and(|e| e == "tbx");
        let new = b.path.with_extension(if is_tbx { "tsv" } else { "tbx" });
        self.ask_new_file(
            &folder,
            &file_name(&new),
            |this, path, _, cx| {
                let Some(b) = &this.browser else {
                    return;
                };
                let path = if Base::is_one(&path) {
                    path
                } else {
                    path.with_extension("tbx")
                };
                let done = b.base.save_as(&path);
                if this.tell(done, cx).is_some() {
                    this.say_with_file(tw("export.done", &[&path.display()]), &path, cx);
                }
            },
            window,
            cx,
        );
    }

    /// Opens an entry, or an empty one, in its window.
    fn open_entry(
        &mut self,
        base: PathBuf,
        entry: Option<Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_typed(cx);
        self.finder = None;
        let back = if self.page == Page::Entries {
            Page::Entries
        } else {
            Page::Grid
        };
        self.entry = Some(EntryForm::new(base, entry, back, window, cx));
        self.page = Page::Entry;
        self.fill_definitions(window, cx);
        cx.notify();
    }

    /// Where the caret goes when the window of an entry is left.
    pub fn back_to_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.open.as_ref().map(|o| o.active);
        if let Some(row) = row {
            self.open_row(row, Side::Target, None, window, cx);
        }
    }
}
