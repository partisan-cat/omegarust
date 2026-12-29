// SPDX-License-Identifier: GPL-3.0-or-later
//! The rules by which something in the texts becomes a tag: chosen, written, put in order, tried and kept in files;
//! for documents that come in and for those that are there.

use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
        radio::{Radio, RadioGroup},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Error, Text,
    files::write_whole,
    formats::{
        Mark, MarkKind,
        detect::{Doubt, Suggestion, detect},
        foreign::{Flavour, convert},
        marks::{Found, Group, READY, add_rule, count, read_rules, whole_pairs, write_rules},
        read_file,
    },
    project::{Document, TakenOut},
    tm::delta::Part,
    wire::{Build, Built},
};

use crate::{
    editor::Editor,
    matches::shown,
    texts::{t, tw},
};

/// So many texts of the document are shown with their tags.
const SEEN: usize = 6;

/// A rule in the list.
struct Line {
    mark: Mark,
    /// What it finds; if it is off, what it would find if all were on.
    found: Found,
    doubt: Option<Doubt>,
    /// Nobody asked for it: it is there because it would find something.
    suggested: bool,
}

/// The rules by which tags are marked, being chosen.
pub struct Marking {
    lines: Vec<Line>,
    /// Those of the documents.
    texts: Vec<Text>,
    /// The rule in the form.
    open: Option<usize>,
    name: Entity<InputState>,
    pattern: Entity<InputState>,
    /// What is wrong with the pattern in the form.
    wrong: Option<String>,
    /// The ready-made rules are shown.
    ready: bool,
    /// Rules that find one half of a pair only can be made too.
    halves: bool,
    /// An expression of another program: it, its flags and whose it is.
    foreign: Option<(Entity<InputState>, Entity<InputState>, Flavour)>,
    /// A text to try the rules on.
    sample: Entity<InputState>,
    /// The first texts of the documents that have tags now, and the text to try.
    seen: Vec<Text>,
    tried: Text,
    /// What would be taken out of the translations, and whether of all documents.
    taking: Option<(TakenOut, bool)>,
    _subscriptions: [Subscription; 3],
}

impl Marking {
    pub fn new(window: &mut Window, cx: &mut Context<Editor>) -> Self {
        let mut input = |key: &str| cx.new(|cx| InputState::new(window, cx).placeholder(t(key)));
        let (name, pattern) = (input("marks.name.example"), input("marks.own.example"));
        let sample = input("marks.try.example");
        let subscriptions = [&name, &pattern, &sample].map(|state| {
            cx.subscribe_in(state, window, |this, _, e: &InputEvent, _, cx| {
                if matches!(e, InputEvent::Change)
                    && let Some(m) = this.marking_now()
                {
                    m.typed(cx);
                    cx.notify();
                }
            })
        });
        Self {
            lines: Vec::new(),
            texts: Vec::new(),
            open: None,
            name,
            pattern,
            wrong: None,
            ready: false,
            halves: false,
            foreign: None,
            sample,
            seen: Vec::new(),
            tried: Text::default(),
            taking: None,
            _subscriptions: subscriptions,
        }
    }

    /// Makes the boxes again, for a window that they are shown in from now on.
    pub fn move_to(&mut self, window: &mut Window, cx: &mut Context<Editor>) {
        let sample = self.sample.read(cx).value();
        let new = Self::new(window, cx);
        (self.name, self.pattern, self.sample) = (new.name, new.pattern, new.sample);
        self._subscriptions = new._subscriptions;
        self.foreign = None;
        self.open = None;
        self.sample
            .update(cx, |s, cx| s.set_value(sample, window, cx));
    }

    /// How many tags the rules that are on make, and what these are called.
    pub fn summary(&self) -> (usize, Vec<String>) {
        let on = || self.lines.iter().filter(|l| l.mark.on);
        let name = |l: &Line| match name_of(&l.mark) {
            name if name.is_empty() => l.mark.pattern.clone(),
            name => name,
        };
        (on().map(|l| l.found.tags).sum(), on().map(name).collect())
    }

    /// How many rules that would find something are not on.
    pub fn offered(&self) -> usize {
        let off = |l: &&Line| l.suggested && !l.mark.on && l.found.tags > 0;
        self.lines.iter().filter(off).count()
    }

    /// The rules to mark by. What was only suggested, and not taken, is none.
    pub fn rules(&self) -> Result<Vec<Mark>, Error> {
        let kept = self.lines.iter().filter(|l| l.mark.on || !l.suggested);
        // one that nobody has written yet is none either
        let kept = kept.filter(|l| !l.mark.pattern.is_empty());
        kept.map(|l| l.mark.compiled().map(|_| l.mark.clone()))
            .collect()
    }

    fn marks(&self) -> Vec<Mark> {
        self.lines.iter().map(|l| l.mark.clone()).collect()
    }

    /// The rules that a document has.
    pub fn set(&mut self, rules: Vec<Mark>, cx: &App) {
        self.lines = whole_pairs(rules).into_iter().map(Line::new).collect();
        self.renew(cx);
    }

    /// Looks for tags in more texts. With `take`, rules that surely find some are taken at once.
    pub fn add_texts(&mut self, texts: impl IntoIterator<Item = Text>, take: bool, cx: &App) {
        self.texts.extend(texts);
        for s in detect(&self.texts) {
            let there = self.lines.iter_mut();
            let mut there = there.filter(|l| l.mark.pattern == s.mark.pattern);
            if there.next().is_none() {
                self.suggest(s, take);
            }
        }
        self.renew(cx);
    }

    fn suggest(&mut self, s: Suggestion, take: bool) {
        let mut mark = s.mark;
        mark.on = take && s.sure;
        let line = Line {
            doubt: s.doubt,
            suggested: true,
            ..Line::new(mark)
        };
        // those of a ready-made kind where they belong, the document's own at the end
        if s.known {
            self.insert(line);
        } else {
            self.lines.push(line);
        }
    }

    fn insert(&mut self, line: Line) -> usize {
        let mut marks = self.marks();
        let at = add_rule(&mut marks, line.mark.clone());
        self.lines.push(line);
        // others may have had to go before it
        let mut old: Vec<Option<Line>> = self.lines.drain(..).map(Some).collect();
        for mark in &marks {
            let same = |l: &&mut Option<Line>| l.as_ref().is_some_and(|l| l.mark == *mark);
            self.lines
                .extend(old.iter_mut().find(same).and_then(Option::take));
        }
        at
    }

    /// Counts again, after a change of the rules or of the texts.
    fn renew(&mut self, cx: &App) {
        let marks = self.marks();
        let on = |m: &Mark| Mark {
            on: true,
            ..m.clone()
        };
        let all: Vec<Mark> = marks.iter().map(on).collect();
        let found = count(&marks, &self.texts).into_iter();
        let would = count(&all, &self.texts);
        for (line, (found, would)) in self.lines.iter_mut().zip(found.zip(would)) {
            line.found = if line.mark.on { found } else { would };
        }
        self.taking = None;
        let rules: Vec<_> = marks.iter().filter(|m| m.on).collect();
        let rules: Vec<_> = rules.iter().filter_map(|m| m.compiled().ok()).collect();
        let mark = |t: &Text| t.marked(&rules, &[]).0;
        let all = self.texts.iter().map(mark);
        let has = |t: &Text| {
            t.tags()
                .iter()
                .any(|t| t.kind == omegaq_core::TagKind::Marked)
        };
        self.seen = all.filter(has).take(SEEN).collect();
        self.tried = mark(&self.sample.read(cx).value().as_ref().into());
    }

    /// Takes over what is typed in the form.
    fn typed(&mut self, cx: &App) {
        if let Some(line) = self.open.and_then(|i| self.lines.get_mut(i)) {
            let name = self.name.read(cx).value();
            if line.mark.as_ready().is_none() {
                line.mark.name = name.trim().to_owned();
            }
            let pattern = self.pattern.read(cx).value();
            if line.mark.pattern != pattern.as_ref() {
                line.suggested = false;
                line.doubt = None;
                line.mark.pattern = pattern.to_string();
            }
            let wrong = line.mark.compiled().err();
            self.wrong = wrong.map(|e| e.to_string());
        }
        self.renew(cx);
    }

    /// Opens a rule in the form, or closes it.
    fn edit(&mut self, at: Option<usize>, window: &mut Window, cx: &mut Context<Editor>) {
        self.open = at.filter(|i| *i < self.lines.len());
        let Some(line) = self.open.map(|i| &self.lines[i]) else {
            return cx.notify();
        };
        let mark = &line.mark;
        self.wrong = mark.compiled().err().map(|e| e.to_string());
        let (name, pattern) = (name_of(mark), mark.pattern.clone());
        // this does not tell of a change
        self.name.update(cx, |s, cx| s.set_value(name, window, cx));
        self.pattern
            .update(cx, |s, cx| s.set_value(pattern, window, cx));
        self.pattern.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }
}

impl Line {
    fn new(mark: Mark) -> Self {
        Self {
            mark,
            found: Found::default(),
            doubt: None,
            suggested: false,
        }
    }
}

/// What a rule is called: the name of a ready-made one is in this program's texts.
fn name_of(mark: &Mark) -> String {
    match mark.as_ready() {
        Some(ready) => t(&format!("marks.{}", ready.name)),
        None => mark.name.clone(),
    }
}

impl Editor {
    /// The rules in sight: those for documents that come in, or those of the open document.
    fn marking_now(&mut self) -> Option<&mut Marking> {
        let coming = self.coming.as_mut().map(|c| &mut c.marking);
        self.marking.as_mut().or(coming)
    }

    fn change_marking(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Marking)) {
        if let Some(m) = self.marking_now() {
            change(m);
            m.renew(cx);
        }
        cx.notify();
    }

    /// Shows the rules of the document in sight, and what else could be a tag in it.
    pub fn begin_marking(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut marking = Marking::new(window, cx);
        let known = self.open.as_ref().and_then(|o| {
            let rules = o.work.marks(o.work.document()?);
            Some((rules, o.work.texts()))
        });
        if let Some((rules, texts)) = known {
            let rules = self.tell(rules, cx).unwrap_or_default();
            marking.set(rules, cx);
            marking.add_texts(texts, false, cx);
        }
        self.marking = Some(marking);
    }

    /// The rules: the list, the form of one, those to add, and what they do. `beside`: the ready-made ones are shown
    /// beside it.
    pub fn marking_form(
        &self,
        marking: &Marking,
        beside: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let look = self.look;
        let mut out: Vec<AnyElement> = Vec::new();
        if marking.lines.is_empty() {
            out.push(self.hint(t("marks.none")).pt_1().into_any_element());
        }
        for (i, line) in marking.lines.iter().enumerate() {
            out.push(self.marking_line(marking, i, line, cx));
            if marking.open == Some(i) {
                out.push(self.marking_rule_form(marking, line, cx));
            }
        }
        out.push(
            div()
                .pt_2()
                .flex()
                .flex_wrap()
                .gap_2()
                .when(!beside, |d| {
                    d.child(
                        Button::new("rules-ready")
                            .small()
                            .label(t(if marking.ready {
                                "marks.ready.hide"
                            } else {
                                "marks.ready.show"
                            }))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change_marking(cx, |m| m.ready = !m.ready);
                            })),
                    )
                })
                .child(
                    Button::new("rules-new")
                        .small()
                        .label(t("marks.new"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(m) = this.marking_now() {
                                m.lines.push(Line::new(Mark {
                                    name: String::new(),
                                    pattern: String::new(),
                                    kind: MarkKind::Auto,
                                    on: true,
                                }));
                                let last = m.lines.len() - 1;
                                m.edit(Some(last), window, cx);
                                // nothing is wrong with what nobody has written yet
                                m.wrong = None;
                            }
                        })),
                )
                .child(
                    Button::new("rules-foreign")
                        .small()
                        .label(t("marks.foreign"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_foreign(window, cx)),
                        ),
                )
                .child(
                    Button::new("rules-open")
                        .small()
                        .label(t("marks.open"))
                        .on_click(cx.listener(|this, _, window, cx| this.open_rules(window, cx))),
                )
                .child(
                    Button::new("rules-save")
                        .small()
                        .label(t("marks.save"))
                        .disabled(!marking.lines.iter().any(|l| l.mark.on))
                        .on_click(cx.listener(|this, _, window, cx| this.save_rules(window, cx))),
                )
                .into_any_element(),
        );
        if let Some(foreign) = &marking.foreign {
            out.push(self.foreign_form(foreign, cx));
        }
        if marking.ready && !beside {
            out.extend(self.ready_rules(marking, cx));
        }
        out.push(
            div()
                .pt_3()
                .child(div().pb_1().text_color(look.text2).child(t("marks.try")))
                .child(
                    Input::new(&marking.sample)
                        .small()
                        .aria_label(t("marks.try")),
                )
                .when(!marking.tried.is_empty(), |d| {
                    d.child(self.marked_text(&marking.tried))
                })
                .into_any_element(),
        );
        if !marking.seen.is_empty() {
            out.push(
                div()
                    .pt_2()
                    .child(div().pb_1().text_color(look.text2).child(t("marks.seen")))
                    .children(marking.seen.iter().map(|text| self.marked_text(text)))
                    .into_any_element(),
            );
        }
        out
    }

    /// Opens the form for an expression of another program, or closes it.
    fn toggle_foreign(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut input = |key: &str| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(t(key)));
            cx.subscribe(&input, |_, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            input
        };
        let (pattern, flags) = (input("marks.foreign.example"), input("marks.foreign.flags"));
        if let Some(m) = self.marking_now() {
            m.foreign = match m.foreign {
                Some(_) => None,
                None => Some((pattern.clone(), flags, Flavour::default())),
            };
            if m.foreign.is_some() {
                pattern.update(cx, |s, cx| s.focus(window, cx));
            }
        }
        cx.notify();
    }

    fn foreign_form(
        &self,
        (pattern, flags, flavour): &(Entity<InputState>, Entity<InputState>, Flavour),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let value = |s: &Entity<InputState>| s.read(cx).value().trim().to_owned();
        let (typed, letters) = (value(pattern), value(flags));
        let page = typed
            .trim_start_matches("https://")
            .trim_start_matches("http://");
        let page = page.trim_start_matches("www.");
        let link = page.starts_with("regex101.com/").then(|| page.to_owned());
        let (said, colour, rule) = if typed.is_empty() {
            (t("marks.foreign.help"), look.text3, None)
        } else if link.is_some() {
            (t("marks.foreign.link"), look.warning, None)
        } else {
            match convert(&typed, &letters, *flavour) {
                Ok(java) => (tw("marks.foreign.here", &[&java]), look.text2, Some(java)),
                Err(e) => (e.to_string(), look.error_text, None),
            }
        };
        let this = cx.entity().downgrade();
        let now = *flavour;
        div()
            .mt_2()
            .p_2()
            .rounded(px(6.))
            .border_1()
            .border_color(look.outline)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("foreign-flavour")
                            .small()
                            .label(flavour.name())
                            .accessibility_label(tw("marks.foreign.from", &[&flavour.name()]))
                            .dropdown_caret(true)
                            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                                for flavour in Flavour::ALL {
                                    let this = this.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new(flavour.name())
                                            .checked(flavour == now)
                                            .on_click(move |_, _, cx| {
                                                this.update(cx, |this, cx| {
                                                    let m = this.marking_now();
                                                    let form = m.and_then(|m| m.foreign.as_mut());
                                                    if let Some(form) = form {
                                                        form.2 = flavour;
                                                    }
                                                    cx.notify();
                                                })
                                                .ok();
                                            }),
                                    );
                                }
                                menu
                            }),
                    )
                    .child(
                        div().flex_1().child(
                            Input::new(pattern)
                                .small()
                                .aria_label(t("marks.foreign.example")),
                        ),
                    )
                    .child(
                        div().w(px(110.)).child(
                            Input::new(flags)
                                .small()
                                .aria_label(t("marks.foreign.flags")),
                        ),
                    ),
            )
            .child(div().text_color(colour).child(said))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("foreign-add")
                            .small()
                            .primary()
                            .disabled(rule.is_none())
                            .label(t("marks.foreign.add"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let Some(pattern) = rule.clone() else {
                                    return;
                                };
                                this.change_marking(cx, |m| {
                                    m.foreign = None;
                                    m.open = None;
                                    m.lines.push(Line::new(Mark {
                                        name: String::new(),
                                        pattern,
                                        kind: MarkKind::Auto,
                                        on: true,
                                    }));
                                });
                            })),
                    )
                    .when_some(link, |d, link| {
                        d.child(
                            Button::new("foreign-link")
                                .small()
                                .label(t("marks.foreign.browser"))
                                .on_click(move |_, _, cx| {
                                    cx.open_url(&format!("https://{link}"));
                                }),
                        )
                    }),
            )
            .into_any_element()
    }

    fn marked_text(&self, text: &Text) -> Div {
        div()
            .mt_1()
            .px_2()
            .py(px(3.))
            .rounded(px(4.))
            .bg(self.look.panel)
            .child(shown([(Part::Same, text)], self.settings.show(), self.look))
    }

    fn marking_line(
        &self,
        marking: &Marking,
        i: usize,
        line: &Line,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let mark = &line.mark;
        let named = name_of(mark);
        let name = if named.is_empty() {
            mark.pattern.clone()
        } else {
            named
        };
        let examples = match mark.as_ready() {
            _ if !line.found.examples.is_empty() => {
                line.found.examples.join("  ").replace('\n', "\\n")
            }
            Some(ready) => ready.example.to_owned(),
            None => mark.pattern.clone(),
        };
        let valid = mark.compiled().is_ok();
        let this = cx.entity().downgrade();
        let n = marking.lines.len();
        let button = |id: &'static str, icon: &str, key: &str| {
            let tip = tw(key, &[&name]);
            Button::new((id, i))
                .ghost()
                .xsmall()
                .icon(Icon::empty().path(format!("icons/{icon}.svg")))
                .accessibility_label(tip.clone())
                .tooltip(tip)
        };
        let doubt = line.doubt.filter(|_| line.found.tags > 0);
        div()
            .id(("rule", i))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py(px(3.))
            .border_b_1()
            .border_color(look.border)
            .when(marking.open == Some(i), |d| d.bg(look.selected))
            .child(
                Checkbox::new(("rule-on", i))
                    .checked(mark.on)
                    .accessibility_label(name.clone())
                    .on_change(move |on, _, cx| {
                        let on = *on;
                        this.update(cx, |this, cx| {
                            this.change_marking(cx, |m| {
                                if let Some(line) = m.lines.get_mut(i) {
                                    line.mark.on = on;
                                }
                            });
                        })
                        .ok();
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(name.clone()))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(look.tag)
                            .child(examples),
                    )
                    .children(doubt.map(|d| {
                        self.hint(t(&format!("marks.doubt.{}", d.name())))
                            .text_color(look.warning)
                    }))
                    .when(!valid && !mark.pattern.is_empty(), |d| {
                        d.child(self.hint(t("marks.not_valid")).text_color(look.error_text))
                    }),
            )
            .child(
                div()
                    .w(px(44.))
                    .flex_none()
                    .text_right()
                    .text_color(if mark.on && line.found.tags > 0 {
                        look.text
                    } else {
                        look.text3
                    })
                    .child(line.found.tags.to_string()),
            )
            .child(
                button("rule-up", "chevron-up", "marks.up")
                    .disabled(i == 0)
                    .on_click(cx.listener(move |this, _, _, cx| this.move_rule(i, i - 1, cx))),
            )
            .child(
                button("rule-down", "chevron-down", "marks.down")
                    .disabled(i + 1 == n)
                    .on_click(cx.listener(move |this, _, _, cx| this.move_rule(i, i + 1, cx))),
            )
            .child(
                button("rule-edit", "pencil", "marks.edit").on_click(cx.listener(
                    move |this, _, window, cx| {
                        if let Some(m) = this.marking_now() {
                            let at = (m.open != Some(i)).then_some(i);
                            m.edit(at, window, cx);
                        }
                    },
                )),
            )
            .child(
                button("rule-remove", "x", "marks.remove").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.change_marking(cx, |m| {
                            m.lines.remove(i);
                            m.open = None;
                        });
                    },
                )),
            )
            .into_any_element()
    }

    fn move_rule(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        self.change_marking(cx, |m| {
            if from.max(to) < m.lines.len() {
                m.lines.swap(from, to);
                if m.open == Some(from) {
                    m.open = Some(to);
                } else if m.open == Some(to) {
                    m.open = Some(from);
                }
            }
        });
    }

    fn marking_rule_form(
        &self,
        marking: &Marking,
        line: &Line,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let this = cx.entity().downgrade();
        // a rule finds both halves of a pair by itself; one for one half is seldom needed
        let mut kinds = vec![MarkKind::Auto, MarkKind::Alone];
        let half = matches!(line.mark.kind, MarkKind::Opening | MarkKind::Closing);
        let halves = marking.halves || half;
        if halves {
            kinds.extend([MarkKind::Opening, MarkKind::Closing]);
        }
        let kind = kinds.iter().position(|k| *k == line.mark.kind);
        let radios = kinds.clone().into_iter().enumerate();
        let row = |key: &str, field: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(80.))
                        .flex_none()
                        .text_color(look.text2)
                        .child(t(key)),
                )
                .child(div().flex_1().child(field))
        };
        let field =
            |state: &Entity<InputState>, key: &str| Input::new(state).small().aria_label(t(key));
        let ready = line.mark.as_ready().is_some();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_2()
            .bg(look.selected)
            .border_b_1()
            .border_color(look.border)
            .child(row(
                "marks.name",
                field(&marking.name, "marks.name")
                    .disabled(ready)
                    .into_any_element(),
            ))
            .child(row(
                "marks.pattern",
                field(&marking.pattern, "marks.pattern").into_any_element(),
            ))
            .children(
                marking
                    .wrong
                    .clone()
                    .map(|w| div().text_color(look.error_text).child(w)),
            )
            .child(row(
                "marks.kind",
                RadioGroup::horizontal("rule-kind")
                    .children(radios.map(|(i, k)| {
                        Radio::new(("kind", i)).label(t(&format!("marks.kind.{}", k.name())))
                    }))
                    .selected_index(kind)
                    .on_change(move |i, _, cx| {
                        let kind = kinds.get(*i).copied().unwrap_or_default();
                        this.update(cx, |this, cx| {
                            this.change_marking(cx, |m| {
                                if let Some(line) = m.open.and_then(|i| m.lines.get_mut(i)) {
                                    line.mark.kind = kind;
                                }
                            });
                        })
                        .ok();
                    })
                    .into_any_element(),
            ))
            .child(self.hint(t("marks.kind.help")))
            .when(!halves, |d| {
                d.child(
                    div().flex().child(
                        Button::new("rule-halves")
                            .ghost()
                            .xsmall()
                            .label(t("marks.kind.halves"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(m) = this.marking_now() {
                                    m.halves = true;
                                }
                                cx.notify();
                            })),
                    ),
                )
            })
            .into_any_element()
    }

    /// The ready-made rules, each with what it finds.
    pub fn ready_rules(&self, marking: &Marking, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let mut out = Vec::new();
        for group in Group::ALL {
            out.push(
                div()
                    .pt_2()
                    .pb_1()
                    .text_color(look.text2)
                    .child(t(&format!("marks.group.{}", group.name())))
                    .into_any_element(),
            );
            let of = READY.iter().enumerate().filter(|(_, r)| r.group == group);
            let rules = of.map(|(i, r)| {
                let on = marking
                    .lines
                    .iter()
                    .any(|l| l.mark.pattern == r.pattern && l.mark.on);
                let label = t(&format!("marks.{}", r.name));
                div()
                    .id(("ready", i))
                    .role(gpui_kit::Role::Button)
                    .aria_label(tw("marks.add", &[&label]))
                    .w(px(260.))
                    .px_2()
                    .py(px(3.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(if on { look.accent } else { look.border })
                    .when(on, |d| d.bg(look.selected))
                    .cursor_pointer()
                    .hover(|d| d.bg(look.raised))
                    .child(div().truncate().child(label))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(look.tag)
                            .child(r.example),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_marking(cx, |m| {
                            let rule = Mark::from(&READY[i]);
                            let there = m.lines.iter_mut();
                            let mut there = there.filter(|l| l.mark.pattern == rule.pattern);
                            if let Some(line) = there.next() {
                                line.mark.on = true;
                                line.suggested = false;
                            } else {
                                m.open = None;
                                m.insert(Line::new(rule));
                            }
                        });
                    }))
            });
            let rules: Vec<_> = rules.collect();
            out.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(rules)
                    .into_any_element(),
            );
        }
        out
    }

    // ------------------------------------------------------------------ files

    fn open_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_files(
            t("marks.open"),
            false,
            |this, files, _, cx| {
                let Some(file) = files.first() else {
                    return;
                };
                let rules = read_file(file).and_then(|bytes| read_rules(&bytes));
                let Some(rules) = this.tell(rules, cx) else {
                    return;
                };
                let n = rules.len();
                this.change_marking(cx, |m| {
                    m.open = None;
                    // in the file's own order, before those that are only suggested
                    m.lines
                        .retain(|l| !rules.iter().any(|r| r.pattern == l.mark.pattern));
                    let at = m.lines.iter().position(|l| l.suggested && !l.mark.on);
                    let at = at.unwrap_or(m.lines.len());
                    m.lines
                        .splice(at..at, rules.into_iter().map(Line::new))
                        .for_each(drop);
                });
                this.say(tw("marks.opened", &[&n]), cx);
            },
            window,
            cx,
        );
    }

    fn save_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.open.as_ref().and_then(|o| o.work.path().parent());
        let folder = folder.unwrap_or(Path::new("")).to_owned();
        self.ask_new_file(
            &folder,
            &t("marks.file"),
            |this, path: PathBuf, _, cx| {
                let rules = this.marking_now().map(|m| m.rules());
                let Some(Some(mut rules)) = rules.map(|r| this.tell(r, cx)) else {
                    return;
                };
                for rule in &mut rules {
                    rule.name = name_of(rule);
                }
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                let done = write_whole(&path, write_rules(&name, &rules).as_bytes());
                if this.tell(done, cx).is_some() {
                    this.say_with_file(tw("export.done", &[&path.display()]), &path, cx);
                }
            },
            window,
            cx,
        );
    }

    // ------------------------------------------------------------------ the page of documents that are there

    pub fn marks_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(marking) = &self.marking else {
            return div().into_any_element();
        };
        let look = self.look;
        let mut parts = self.marking_form(marking, false, cx);
        parts.push(
            div()
                .pt_4()
                .flex()
                .gap_2()
                .child(
                    Button::new("mark-one")
                        .primary()
                        .label(t("marks.document"))
                        .on_click(cx.listener(|this, _, window, cx| this.mark(false, window, cx))),
                )
                .child(
                    Button::new("mark-all")
                        .label(t("marks.all"))
                        .on_click(cx.listener(|this, _, window, cx| this.mark(true, window, cx))),
                )
                .into_any_element(),
        );
        parts.push(self.hint(t("marks.undo")).pt_2().into_any_element());
        parts.push(self.heading(t("marks.out")).into_any_element());
        parts.push(self.hint(t("marks.out.help")).into_any_element());
        let ask = |id: &'static str, key: &str, all: bool| {
            Button::new(id).small().label(t(key)).on_click(cx.listener(
                move |this, _, window, cx| {
                    if this.is_copy() {
                        return this.take_out_there(all, true, window, cx);
                    }
                    let would = this.take_out(all, true, cx);
                    if let Some(m) = &mut this.marking {
                        m.taking = would.map(|w| (w, all));
                    }
                    cx.notify();
                },
            ))
        };
        parts.push(
            div()
                .pt_1()
                .flex()
                .gap_2()
                .child(ask("out-one", "marks.out.document", false))
                .child(ask("out-all", "marks.out.all", true))
                .into_any_element(),
        );
        if let Some((would, all)) = marking.taking {
            let mut said = tw("marks.out.would", &[&would.tags, &would.segments]);
            if would.locked > 0 {
                said = format!("{said} {}", tw("marks.out.locked", &[&would.locked]));
            }
            parts.push(
                div()
                    .mt_2()
                    .p_2()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(look.outline)
                    .bg(look.raised)
                    .child(said)
                    .child(
                        div()
                            .pt_2()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new("out-now")
                                    .small()
                                    .primary()
                                    .disabled(would.segments == 0)
                                    .label(t("marks.out.now"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if this.is_copy() {
                                            return this.take_out_there(all, false, window, cx);
                                        }
                                        if let Some(done) = this.take_out(all, false, cx) {
                                            this.after_marking(window, cx);
                                            let said =
                                                tw("marks.out.done", &[&done.tags, &done.segments]);
                                            this.say(said, cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new("out-not")
                                    .small()
                                    .label(t("marks.out.not"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(m) = &mut this.marking {
                                            m.taking = None;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .into_any_element(),
            );
        }
        self.framed_page(t("command.mark_tags"), t("marks.help"), parts, cx)
            .into_any_element()
    }

    fn documents_to_mark(&self, all: bool) -> Vec<Document> {
        let Some(o) = &self.open else {
            return Vec::new();
        };
        if all {
            o.work.documents().to_vec()
        } else {
            o.work.document().cloned().into_iter().collect()
        }
    }

    fn take_out(&mut self, all: bool, count: bool, cx: &mut Context<Self>) -> Option<TakenOut> {
        let documents = self.documents_to_mark(all);
        let done = self.open.as_mut()?.work.take_out_marks(&documents, count);
        self.tell(done, cx)
    }

    fn mark(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rules) = self.marking.as_ref().map(Marking::rules) else {
            return;
        };
        let Some(rules) = self.tell(rules, cx) else {
            return;
        };
        let documents = self.documents_to_mark(all);
        if self.is_copy() {
            let documents = documents.iter().map(|d| d.id).collect();
            return self.mark_there(Build::Marks { documents, rules }, window, cx);
        }
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.set_marks(&documents, &rules);
        if self.tell(done, cx).is_some() {
            self.after_marking(window, cx);
            self.say(t("done.marked"), cx);
        }
    }

    /// Has the tags marked on the server; the copy is fetched again afterwards.
    fn mark_there(&mut self, build: Build, window: &mut Window, cx: &mut Context<Self>) {
        let open = self
            .open
            .as_ref()
            .and_then(|o| o.work.document())
            .map(|d| d.id);
        let then =
            move |this: &mut Self, built: Built, window: &mut Window, cx: &mut Context<Self>| {
                this.marking = None;
                this.fetch_again(open, None, window, cx);
                let out = built.taken_out;
                let said = if out.tags > 0 {
                    tw("marks.out.done", &[&out.tags, &out.segments])
                } else {
                    t("done.marked")
                };
                this.say(said, cx);
            };
        self.build_there(move |_, _| Ok(build), then, window, cx);
    }

    /// The same for taking out what is marked; or only asks how much that would be.
    fn take_out_there(
        &mut self,
        all: bool,
        only_count: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_build(cx) {
            return;
        }
        let documents = self.documents_to_mark(all).iter().map(|d| d.id).collect();
        let build = Build::TakeOut {
            documents,
            only_count,
        };
        if !only_count {
            return self.mark_there(build, window, cx);
        }
        let work = move |s: &omegaq_net::Server, of: &omegaq_net::Of| s.build(of.project, &build);
        let then = move |this: &mut Self, built: Built, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(m) = &mut this.marking {
                m.taking = Some((built.taken_out, all));
            }
            cx.notify();
        };
        self.with_there(work, then, window, cx);
    }

    fn after_marking(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.open.as_ref().map(|o| o.active);
        self.leave_page(window, cx);
        self.rows_changed(row, window, cx);
        self.load_matches(cx);
    }
}
