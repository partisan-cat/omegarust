// SPDX-License-Identifier: GPL-3.0-or-later
//! The window of an entry of a term base: its terms in both languages, how each is found, and what is known about it.

use std::path::PathBuf;

use gpui_kit::{
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Error, Language,
    terms::{Base, By, Case, Entry, Matching, Status, Term, Way, matching::has_wildcards},
};

use crate::{
    editor::{Editor, Page},
    terms::{Browser, file_name, now},
    texts::{language, t, tw},
};

/// A term being written.
struct Row {
    text: Entity<InputState>,
    pattern: Entity<InputState>,
    /// What the window does not show stays as it was.
    term: Term,
}

/// The fields for the whole entry, in their order.
const FIELDS: [&str; 7] = [
    "note", "only_for", "source", "target", "domain", "subject", "client",
];

pub struct EntryForm {
    base: PathBuf,
    /// The languages of the term base.
    languages: [Language; 2],
    /// The entry as it is in the file; `None` for a new one.
    was: Option<Entry>,
    /// The terms of the source language and of the target language.
    sides: [Vec<Row>; 2],
    fields: [Entity<InputState>; FIELDS.len()],
    /// Entries of the same term base with one of these terms.
    like: Vec<Entry>,
    pub back: Page,
    subscriptions: Vec<Subscription>,
}

fn has_name(list: &str, name: &str) -> bool {
    let name = name.to_lowercase();
    list.split(',').any(|n| n.trim().to_lowercase() == name)
}

/// A list of names with commas, with or without this one.
fn with_name(list: &str, name: &str, with: bool) -> String {
    let all = list.split(',').map(str::trim);
    let mut out: Vec<&str> = all
        .filter(|n| !n.is_empty() && n.to_lowercase() != name.to_lowercase())
        .collect();
    if with {
        out.push(name);
    }
    out.join(", ")
}

fn input(value: &str, window: &mut Window, cx: &mut Context<Editor>) -> Entity<InputState> {
    let value = value.to_owned();
    cx.new(|cx| InputState::new(window, cx).default_value(value))
}

impl EntryForm {
    pub fn new(
        base: PathBuf,
        languages: [Language; 2],
        was: Option<Entry>,
        back: Page,
        window: &mut Window,
        cx: &mut Context<Editor>,
    ) -> Self {
        let entry = was.clone().unwrap_or_default();
        let fields = FIELDS.map(|f| {
            // the definitions are filled in below, when the languages are known
            let value = match f {
                "note" => entry.note.as_str(),
                "only_for" => &entry.only_for,
                "domain" => &entry.domain,
                "subject" => &entry.subject,
                "client" => &entry.client,
                _ => "",
            };
            input(value, window, cx)
        });
        let mut out = Self {
            base,
            languages,
            was,
            sides: [Vec::new(), Vec::new()],
            fields,
            like: Vec::new(),
            back,
            subscriptions: Vec::new(),
        };
        for (side, terms) in [entry.source, entry.target].into_iter().enumerate() {
            for term in terms {
                out.add(side, term, window, cx);
            }
            if out.sides[side].is_empty() {
                out.add(side, Term::typed(""), window, cx);
            }
        }
        if let Some(row) = out.sides[0].first() {
            row.text.update(cx, |s, cx| s.focus(window, cx));
        }
        out
    }

    fn add(&mut self, side: usize, term: Term, window: &mut Window, cx: &mut Context<Editor>) {
        let text = input(&term.text, window, cx);
        let pattern = input(&term.matching.pattern, window, cx);
        self.subscriptions.push(cx.subscribe_in(
            &text,
            window,
            |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::Change => this.find_like(cx),
                InputEvent::PressEnter { .. } => this.save_entry(window, cx),
                _ => {}
            },
        ));
        self.sides[side].push(Row {
            text,
            pattern,
            term,
        });
    }

    /// Puts in what was selected in the segment.
    pub fn fill(&mut self, texts: [&str; 2], window: &mut Window, cx: &mut Context<Editor>) {
        for (side, text) in self.sides.iter().zip(texts) {
            if let Some(row) = side.first() {
                let text = text.to_owned();
                row.text.update(cx, |s, cx| s.set_value(text, window, cx));
            }
        }
        // where something is missing
        let empty = texts.iter().position(|t| t.is_empty()).unwrap_or(0);
        if let Some(row) = self.sides[empty].first() {
            row.text.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    /// The entry as it is written now. Empty lines are left out.
    fn entry(&self, languages: [&str; 2], cx: &App) -> Entry {
        let terms = |rows: &[Row]| -> Vec<Term> {
            rows.iter()
                .filter_map(|r| {
                    let text = r.text.read(cx).value().trim().to_owned();
                    if text.is_empty() {
                        return None;
                    }
                    let mut term = r.term.clone();
                    if has_wildcards(&text) {
                        // typed with memoQ's signs: they are the pattern
                        let typed = Term::typed(&text);
                        term.matching.way = Way::Custom;
                        term.matching.pattern = typed.matching.pattern;
                        term.text = typed.text;
                        return Some(term);
                    }
                    term.matching.pattern = r.pattern.read(cx).value().trim().to_owned();
                    term.text = text;
                    Some(term)
                })
                .collect()
        };
        let mut out = self.was.clone().unwrap_or_default();
        out.source = terms(&self.sides[0]);
        out.target = terms(&self.sides[1]);
        for (name, state) in FIELDS.iter().zip(&self.fields) {
            let value = state.read(cx).value().trim().to_owned();
            match *name {
                "note" => out.note = value,
                "only_for" => out.only_for = value,
                "domain" => out.domain = value,
                "subject" => out.subject = value,
                "client" => out.client = value,
                side => {
                    let language = languages[usize::from(side == "target")].to_lowercase();
                    if value.is_empty() {
                        out.definitions.remove(&language);
                    } else {
                        out.definitions.insert(language, value);
                    }
                }
            }
        }
        out
    }
}

/// The names of the languages' definitions: as in the entry, by the whole code or only its first part.
fn definition<'a>(entry: &'a Entry, code: &str) -> Option<(&'a String, &'a String)> {
    let code = code.to_lowercase();
    let base = code.split('-').next().unwrap_or_default();
    entry
        .definitions
        .get_key_value(&code)
        .or_else(|| entry.definitions.get_key_value(base))
}

impl Editor {
    /// The codes under which the definitions of the entry are.
    fn definition_codes(&self) -> [String; 2] {
        let form = self.entry.as_ref();
        let codes = form.map_or_else(Default::default, |f| {
            f.languages.each_ref().map(|l| l.code().to_owned())
        });
        let was = self.entry.as_ref().and_then(|f| f.was.as_ref());
        codes.map(|c| {
            let known = was.and_then(|e| definition(e, &c)).map(|(k, _)| k.clone());
            known.unwrap_or(c)
        })
    }

    /// Fills in the definitions, which need the languages.
    pub fn fill_definitions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let codes = self.definition_codes();
        let Some(form) = &self.entry else {
            return;
        };
        let Some(was) = &form.was else {
            return;
        };
        for (name, code) in ["source", "target"].iter().zip(codes) {
            let at = FIELDS.iter().position(|f| f == name);
            if let (Some(at), Some((_, text))) = (at, definition(was, &code)) {
                let text = text.clone();
                form.fields[at].update(cx, |s, cx| s.set_value(text, window, cx));
            }
        }
    }

    fn written_entry(&self, cx: &App) -> Option<Entry> {
        let codes = self.definition_codes();
        let form = self.entry.as_ref()?;
        Some(form.entry([&codes[0], &codes[1]], cx))
    }

    fn open_base(&self) -> Option<Result<Base, Error>> {
        let form = self.entry.as_ref()?;
        let [from, to] = &form.languages;
        Some(Base::open(&form.base, from, to))
    }

    /// Looks for entries that have one of the terms already.
    fn find_like(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.written_entry(cx) else {
            return;
        };
        let glossary = self
            .open
            .as_ref()
            .and_then(|o| o.terms.glossary.as_ref().map(std::sync::Arc::clone));
        let Some(form) = &mut self.entry else {
            return;
        };
        // the list that it was opened from has it, or else the open project
        let mut bases = self
            .browser
            .iter()
            .map(Browser::base)
            .chain(glossary.iter().flat_map(|g| g.bases().map(|(b, _)| b)));
        let base = bases.find(|b| b.path == form.base);
        form.like = base.map_or_else(Vec::new, |b| {
            let others = b.like(&entry).filter(|e| Some(*e) != form.was.as_ref());
            others.take(5).cloned().collect()
        });
        cx.notify();
    }

    pub fn save_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(entry), Some(base)) = (self.written_entry(cx), self.open_base()) else {
            return;
        };
        let was = self.entry.as_ref().and_then(|f| f.was.clone());
        let there = self.entry.as_ref().map(|f| f.base.clone());
        if there.is_some_and(|base| self.is_there(&base)) {
            if was.is_some() {
                return self.say_bad(t("away.entry"), cx);
            }
            let then = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.say(t("entry.saved"), cx);
                this.leave_entry(window, cx);
            };
            return self.add_term_there(&entry, then, window, cx);
        }
        let person = self.settings.person();
        let by = By {
            person: &person,
            at: &now(),
        };
        let done = base.and_then(|mut b| match &was {
            Some(was) => b.change(was, &entry, by),
            None => b.add(&entry, by),
        });
        if self.tell(done, cx).is_some() {
            self.base_changed(1);
            self.say(t("entry.saved"), cx);
            self.leave_entry(window, cx);
        }
    }

    fn delete_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.entry.as_ref().and_then(|f| f.was.clone());
        let (Some(was), Some(base)) = (was, self.open_base()) else {
            return;
        };
        let there = self.entry.as_ref().map(|f| f.base.clone());
        if there.is_some_and(|base| self.is_there(&base)) {
            return self.say_bad(t("away.entry"), cx);
        }
        let done = base.and_then(|mut b| b.remove(&was));
        if self.tell(done, cx).is_some() {
            self.base_changed(1);
            self.say(t("entry.deleted"), cx);
            self.leave_entry(window, cx);
        }
    }

    /// The platforms of the open project, to choose from instead of typing words.
    fn platforms_of_entry(
        &self,
        state: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let all = self.open.as_ref()?.work.platforms();
        if all.is_empty() {
            return None;
        }
        let now = state.read(cx).value().to_string();
        let boxes = all.iter().enumerate().map(|(i, p)| {
            let (name, state) = (p.name.clone(), state.clone());
            Checkbox::new(("only-platform", i))
                .label(name.clone())
                .checked(has_name(&now, &name))
                .on_change(cx.listener(move |_, on: &bool, window, cx| {
                    let new = with_name(&state.read(cx).value(), &name, *on);
                    state.update(cx, |s, cx| s.set_value(new, window, cx));
                    cx.notify();
                }))
        });
        let boxes: Vec<_> = boxes.collect();
        Some(
            div()
                .pl(px(228.))
                .pb_1()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_3()
                .gap_y_1()
                .child(
                    div()
                        .text_color(self.look.text2)
                        .child(t("entry.only_for.platforms")),
                )
                .children(boxes)
                .into_any_element(),
        )
    }

    /// Puts the terms written here into an entry that is there, and opens that one.
    fn merge_entry(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(new) = self.written_entry(cx) else {
            return;
        };
        let Some(form) = &mut self.entry else {
            return;
        };
        let Some(into) = form.like.get(at).cloned() else {
            return;
        };
        let mut both = EntryForm::new(
            form.base.clone(),
            form.languages.clone(),
            Some(into.clone()),
            form.back,
            window,
            cx,
        );
        for (side, (own, there)) in [(new.source, &into.source), (new.target, &into.target)]
            .into_iter()
            .enumerate()
        {
            for term in own {
                if !there
                    .iter()
                    .any(|t| omegaq_core::terms::same(&t.text, &term.text))
                {
                    both.add(side, term, window, cx);
                }
            }
        }
        self.entry = Some(both);
        self.fill_definitions(window, cx);
        cx.notify();
    }

    pub fn leave_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.entry.take() else {
            return;
        };
        self.load_terms(cx);
        if form.back == Page::Entries {
            self.browse_again(window, cx);
        } else {
            self.page = Page::Grid;
            self.back_to_target(window, cx);
        }
        cx.notify();
    }

    /// A button with a list to choose from.
    pub fn pick_one<T: Copy + PartialEq + 'static>(
        id: (&'static str, usize),
        tip: String,
        now: T,
        all: impl IntoIterator<Item = (T, String)>,
        set: impl Fn(&mut Self, T, &mut Context<Self>) + Copy + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let all: Vec<(T, String)> = all.into_iter().collect();
        let label = all
            .iter()
            .find(|(v, _)| *v == now)
            .map(|(_, l)| l.clone())
            .unwrap_or_default();
        let this = cx.entity().downgrade();
        Button::new(id)
            .small()
            .label(label.clone())
            .accessibility_label(format!("{tip}: {label}"))
            .tooltip(tip)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for (value, label) in all.clone() {
                    let this = this.clone();
                    menu = menu.item(PopupMenuItem::new(label).checked(value == now).on_click(
                        move |_, _, cx| {
                            this.update(cx, |this, cx| {
                                set(this, value, cx);
                                cx.notify();
                            })
                            .ok();
                        },
                    ));
                }
                menu
            })
            .into_any_element()
    }

    fn term_row(&self, side: usize, at: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let id = side * 1000 + at;
        let matching: &Matching = &row.term.matching;
        let with = move |this: &mut Self, change: &dyn Fn(&mut Matching)| {
            let row = this.entry.as_mut().and_then(|f| f.sides[side].get_mut(at));
            if let Some(row) = row {
                change(&mut row.term.matching);
            }
        };
        let way = Self::pick_one(
            ("way", id),
            t("entry.way"),
            matching.way,
            Way::ALL.map(|w| (w, t(&format!("entry.way.{}", w.name())))),
            move |this, w, _| with(this, &|m| m.way = w),
            cx,
        );
        let case = Self::pick_one(
            ("case", id),
            t("entry.case"),
            matching.case,
            Case::ALL.map(|c| (c, t(&format!("entry.case.{}", c.name())))),
            move |this, c, _| with(this, &|m| m.case = c),
            cx,
        );
        let status = Self::pick_one(
            ("status", id),
            t("entry.status"),
            matching.status,
            Status::ALL.map(|s| (s, t(&format!("entry.status.{}", s.name())))),
            move |this, s, _| with(this, &|m| m.status = s),
            cx,
        );
        div()
            .pb_2()
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(div().flex_1().min_w_0().child(
                        Input::new(&row.text).small().aria_label(t(if side == 0 {
                            "entry.source"
                        } else {
                            "entry.target"
                        })),
                    ))
                    .child(
                        Button::new(("term-remove", id))
                            .small()
                            .ghost()
                            .icon(Icon::empty().path("icons/x.svg"))
                            .accessibility_label(t("entry.remove"))
                            .tooltip(t("entry.remove"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(form) = &mut this.entry {
                                    form.sides[side].remove(at);
                                    if form.sides[side].is_empty() {
                                        form.add(side, Term::typed(""), window, cx);
                                    }
                                }
                                this.find_like(cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .pt_1()
                    .child(way)
                    .child(case)
                    // a source term that must not be used is no term to look for
                    .when(side == 1, |d| d.child(status)),
            )
            .when(matching.way == Way::Custom, |d| {
                d.child(
                    div()
                        .pt_1()
                        .child(
                            Input::new(&row.pattern)
                                .small()
                                .aria_label(t("entry.pattern")),
                        )
                        .child(self.hint(t("entry.pattern.help"))),
                )
            })
            .into_any_element()
    }

    pub fn entry_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let Some(form) = &self.entry else {
            return div().into_any_element();
        };
        let names = form.languages.each_ref().map(|l| language(l.code()));
        let mut sides = Vec::new();
        for (side, name) in names.iter().enumerate() {
            let rows: Vec<AnyElement> = form.sides[side]
                .iter()
                .enumerate()
                .map(|(i, row)| self.term_row(side, i, row, cx))
                .collect();
            sides.push(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.heading(name.clone()))
                    .children(rows)
                    .child(
                        Button::new(("term-add", side))
                            .small()
                            .ghost()
                            .icon(Icon::empty().path("icons/plus.svg"))
                            .label(t("entry.add"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(form) = &mut this.entry {
                                    form.add(side, Term::typed(""), window, cx);
                                    if let Some(row) = form.sides[side].last() {
                                        row.text.update(cx, |s, cx| s.focus(window, cx));
                                    }
                                }
                                cx.notify();
                            })),
                    ),
            );
        }
        let mut parts = vec![div().flex().gap(px(24.)).children(sides).into_any_element()];
        if !form.like.is_empty() {
            let like = form.like.iter().enumerate().map(|(i, e)| {
                let texts = |all: &[Term]| {
                    let all: Vec<&str> = all.iter().map(|t| t.text.as_str()).collect();
                    all.join(", ")
                };
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .child(div().flex_1().min_w_0().child(format!(
                        "{} = {}",
                        texts(&e.source),
                        texts(&e.target)
                    )))
                    .child(
                        Button::new(("merge", i))
                            .small()
                            .label(t("entry.merge"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.merge_entry(i, window, cx);
                            })),
                    )
            });
            parts.push(
                div()
                    .mt_3()
                    .p_2()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(look.warning)
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("entry.like")),
                    )
                    .children(like)
                    .into_any_element(),
            );
        }
        parts.push(self.heading(t("entry.about")).into_any_element());
        for (name, state) in FIELDS.iter().zip(&form.fields) {
            let label = match *name {
                "source" => tw("entry.definition", &[&names[0]]),
                "target" => tw("entry.definition", &[&names[1]]),
                name => t(&format!("entry.{name}")),
            };
            parts.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py(px(3.))
                    .child(
                        div()
                            .w(px(220.))
                            .flex_none()
                            .text_color(look.text2)
                            .child(label.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(state).small().aria_label(label)),
                    )
                    .into_any_element(),
            );
            if *name == "only_for" {
                parts.extend(self.platforms_of_entry(state, cx));
                parts.push(
                    self.hint(t("entry.only_for.help"))
                        .pl(px(228.))
                        .into_any_element(),
                );
            }
        }
        let was = form.was.as_ref();
        if let Some(e) = was.filter(|e| !e.made_by.is_empty() || !e.changed_by.is_empty()) {
            let mut said = Vec::new();
            for (key, by, on) in [
                ("entry.made", &e.made_by, &e.made_on),
                ("entry.changed", &e.changed_by, &e.changed_on),
            ] {
                if !by.is_empty() {
                    said.push(tw(key, &[by, on]));
                }
            }
            parts.push(self.hint(said.join(" ")).pt_2().into_any_element());
        }
        parts.push(
            div()
                .pt_4()
                .flex()
                .gap_2()
                .child(
                    Button::new("entry-save")
                        .primary()
                        .label(t("entry.save"))
                        .on_click(cx.listener(|this, _, window, cx| this.save_entry(window, cx))),
                )
                .child(
                    Button::new("entry-cancel")
                        .label(t("entry.cancel"))
                        .on_click(cx.listener(|this, _, window, cx| this.leave_entry(window, cx))),
                )
                .child(div().flex_1())
                .when(was.is_some(), |d| {
                    d.child(
                        Button::new("entry-delete")
                            .danger()
                            .outline()
                            .label(t("entry.delete"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.delete_entry(window, cx)),
                            ),
                    )
                })
                .into_any_element(),
        );
        let title = t(if was.is_some() {
            "entry.title"
        } else {
            "entry.title.new"
        });
        let help = tw("entry.in", &[&file_name(&form.base)]);
        self.framed_page(title, help, parts, cx).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{has_name, with_name};

    #[test]
    fn a_name_in_a_list() {
        assert_eq!(with_name("demo, playstation", "PlayStation", false), "demo");
        assert_eq!(with_name("demo", "Xbox", true), "demo, Xbox");
        assert_eq!(with_name("", "Xbox", true), "Xbox");
        assert!(has_name("demo,xbox", "Xbox") && !has_name("Xbox One", "Xbox"));
    }
}
