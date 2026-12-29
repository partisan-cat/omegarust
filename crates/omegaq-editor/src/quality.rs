// SPDX-License-Identifier: GPL-3.0-or-later
//! QA: the list of what was found, under the segments, and the page that says what is looked for.

use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::{
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputState},
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
        radio::{Radio, RadioGroup},
        switch::Switch,
        tooltip::Tooltip,
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Text,
    files::write_whole,
    project::{Ignored, SegmentId},
    qa::{Check, Checker, Finding, Gate, Group, Item, Profile, Rule, Severity, report},
};

use crate::{
    editor::{Editor, Page},
    grammar::Progress,
    texts::{language, t, tw},
};

/// How high a line of the list is.
const LINE: f32 = 26.;

/// Which findings the list shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Which {
    #[default]
    All,
    Severity(Severity),
    /// One kind, by its label.
    Kind(String),
}

/// What QA found when it was last asked.
#[derive(Default)]
pub struct Quality {
    findings: Vec<Finding>,
    items: Vec<Item>,
    names: Vec<String>,
    /// All documents, not only the open one.
    all: bool,
    which: Which,
    show_ignored: bool,
    /// The number of the run that is going on.
    running: Option<u64>,
    /// How far LanguageTool is.
    grammar: Progress,
    /// The finding that was gone to last.
    at: Option<usize>,
    // what follows is worked out by `arrange`
    /// The places of the findings in the list, and whether each is ignored.
    lines: Arc<Vec<(usize, bool)>>,
    /// How many errors and warnings nobody ignored.
    count: [usize; 2],
    kinds: Vec<(String, usize)>,
}

/// What the open project says about QA, kept at hand.
#[derive(Debug, Default)]
pub struct Rules {
    pub profile: Arc<Profile>,
    pub ignored: Ignored,
    /// What was found in segments, to be seen beside them, and the translation in which it was.
    pub marks: HashMap<SegmentId, (Option<Text>, Vec<Finding>)>,
    runs: u64,
}

impl Quality {
    fn target(&self, finding: &Finding) -> Option<&Text> {
        let at = |i: &Item| (i.document, i.row);
        let wanted = (finding.document, finding.row);
        let found = self.items.binary_search_by_key(&wanted, at).ok()?;
        self.items[found].target.as_ref()
    }

    /// Takes what LanguageTool found in these segments, instead of what it found before.
    pub fn add_grammar(&mut self, looked: &[SegmentId], new: Vec<Finding>, ignored: &Ignored) {
        // those of the list are the ones that were checked with it
        let there = |id: SegmentId| self.items.iter().any(|i| i.segment == id);
        let new: Vec<Finding> = new.into_iter().filter(|f| there(f.segment)).collect();
        let before = self.findings.len();
        self.findings
            .retain(|f| f.check != Check::Grammar || !looked.contains(&f.segment));
        if self.findings.len() == before && new.is_empty() {
            return;
        }
        self.findings.extend(new);
        self.findings.sort_by_key(|f| (f.document, f.row));
        self.at = None;
        self.arrange(ignored);
    }

    /// Works out what the list shows and says, after anything changed.
    fn arrange(&mut self, ignored: &Ignored) {
        let mut kinds: HashMap<String, usize> = HashMap::new();
        self.kinds.clear();
        self.count = [0; 2];
        let mut lines = Vec::new();
        for (i, f) in self.findings.iter().enumerate() {
            let is_ignored = ignored.has(f, self.target(f));
            if !is_ignored {
                self.count[usize::from(f.severity == Severity::Warning)] += 1;
            }
            let label = f.label();
            let shown = match &self.which {
                Which::All => true,
                Which::Severity(s) => f.severity == *s,
                Which::Kind(k) => label == *k,
            };
            if shown && (!is_ignored || self.show_ignored) {
                lines.push((i, is_ignored));
            }
            if let Some(&at) = kinds.get(&label) {
                self.kinds[at].1 += 1;
            } else {
                kinds.insert(label.clone(), self.kinds.len());
                self.kinds.push((label, 1));
            }
        }
        self.lines = Arc::new(lines);
    }
}

fn severity_icon(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "icons/circle-x.svg",
        Severity::Warning => "icons/triangle-alert.svg",
    }
}

impl Editor {
    fn arrange_quality(&mut self) {
        if let (Some(q), Some(o)) = (&mut self.quality, &self.open) {
            q.arrange(&o.rules.ignored);
        }
    }

    /// Reads what the project says about QA, when it is opened or that changes.
    pub fn load_rules(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let read = o.work.profiles().and_then(|p| Ok((p, o.work.ignored()?)));
        let Some((profiles, ignored)) = self.tell(read, cx) else {
            return;
        };
        if let Some(o) = &mut self.open {
            o.rules = Rules {
                profile: Arc::new(profiles.of(o.work.language()).clone()),
                ignored,
                marks: HashMap::new(),
                runs: o.rules.runs,
            };
            let measurer = o.load_measurer();
            self.tell(measurer, cx);
        }
    }

    /// Checks one segment that was just confirmed; what is wrong with it, without what somebody ignored.
    pub fn check_row(&mut self, row: usize, cx: &mut Context<Self>) -> Vec<Finding> {
        let Some(o) = &mut self.open else {
            return Vec::new();
        };
        let (Some(mut item), Some(glossary)) = (o.work.item(row), &o.terms.glossary) else {
            return Vec::new();
        };
        item.open_query = o
            .queries
            .open_question(item.segment, o.work.language())
            .map(str::to_owned);
        if !o.rules.profile.check_on_confirm {
            return Vec::new();
        }
        let found = Checker::new(&o.rules.profile, o.work.language())
            .with_speller(o.spelling.speller.as_deref())
            .with_measurer(o.measurer.as_deref())
            .one(&item, glossary);
        let target = item.target.as_ref();
        let open: Vec<Finding> = found
            .iter()
            .filter(|f| !o.rules.ignored.has(f, target))
            .cloned()
            .collect();
        let mark = (item.target.clone(), found.clone());
        o.rules.marks.insert(item.segment, mark);
        // the list, if it is there, says what is so now
        if let Some(q) = &mut self.quality {
            let here = |f: &Finding| f.segment == item.segment;
            let between = |f: &Finding| f.check.group() == Group::Consistency;
            if q.findings.iter().any(|f| here(f) && !between(f)) || !found.is_empty() {
                let known = q.items.iter_mut().find(|i| i.segment == item.segment);
                if let Some(known) = known {
                    *known = item.clone();
                    q.findings.retain(|f| !here(f) || between(f));
                    q.findings.extend(found);
                    q.findings.sort_by_key(|f| (f.document, f.row));
                    q.arrange(&o.rules.ignored);
                }
            }
        }
        self.check_grammar(item, cx);
        open
    }

    /// Opens the list and looks through the document; when it is open already, closes it.
    pub fn toggle_quality(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quality.is_some() {
            self.quality = None;
            cx.notify();
            return;
        }
        self.replacer = None;
        self.quality = Some(Quality::default());
        self.run_quality(cx);
        let _ = window;
    }

    /// Looks through the texts, in the background.
    pub fn run_quality(&mut self, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let (Some(o), Some(q)) = (&mut self.open, &mut self.quality) else {
            return;
        };
        let Some(glossary) = o.terms.glossary.clone() else {
            q.running = None;
            return self.say(t("terms.opening"), cx);
        };
        let items = o.work.to_check(q.all);
        let Some((mut items, names)) = self.tell(items, cx) else {
            return;
        };
        let (Some(o), Some(q)) = (&mut self.open, &mut self.quality) else {
            return;
        };
        for item in &mut items {
            item.open_query = o
                .queries
                .open_question(item.segment, o.work.language())
                .map(str::to_owned);
        }
        o.rules.runs += 1;
        let run = o.rules.runs;
        q.running = Some(run);
        q.grammar = Progress::Off;
        let (profile, to) = (Arc::clone(&o.rules.profile), o.work.language().clone());
        let (speller, measurer) = (o.spelling.speller.clone(), o.measurer.clone());
        let done = cx.background_executor().spawn(async move {
            let checker = Checker::new(&profile, &to)
                .with_speller(speller.as_deref())
                .with_measurer(measurer.as_deref());
            let found = checker.all(&items, &glossary, |_| true);
            (found.unwrap_or_default(), items)
        });
        cx.spawn(async move |this, cx| {
            let (findings, items) = done.await;
            this.update(cx, |this, cx| {
                let Some(q) = this.quality.as_mut().filter(|q| q.running == Some(run)) else {
                    return;
                };
                q.running = None;
                q.at = None;
                q.findings = findings;
                q.items = items;
                q.names = names;
                if let Some(o) = &mut this.open {
                    o.rules.marks.clear();
                    for f in &q.findings {
                        let target = || (q.target(f).cloned(), Vec::new());
                        let mark = o.rules.marks.entry(f.segment).or_insert_with(target);
                        mark.1.push(f.clone());
                    }
                }
                this.arrange_quality();
                let items = this.quality.as_ref().map(|q| q.items.clone());
                this.run_grammar(run, &items.unwrap_or_default(), cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Whether this is still the last run of QA, and its list is open.
    pub fn is_run(&self, run: u64) -> bool {
        self.quality.is_some() && self.open.as_ref().is_some_and(|o| o.rules.runs == run)
    }

    pub fn grammar_is(&mut self, progress: Progress, cx: &mut Context<Self>) {
        if let Some(q) = &mut self.quality {
            q.grammar = progress;
        }
        cx.notify();
    }

    /// What an export has to know: the errors and warnings of the open document that nobody ignored. With errors that
    /// stop it, the list is opened.
    pub fn quality_gate(&mut self, cx: &mut Context<Self>) -> Option<([usize; 2], bool)> {
        let o = self.open.as_ref()?;
        let glossary = o.terms.glossary.clone()?;
        let profile = Arc::clone(&o.rules.profile);
        let (items, names) = o.work.to_check(false).ok()?;
        let findings = Checker::new(&profile, o.work.language())
            .with_speller(o.spelling.speller.as_deref())
            .with_measurer(o.measurer.as_deref())
            .all(&items, &glossary, |_| true)?;
        let mut q = Quality {
            findings,
            items,
            names,
            which: Which::Severity(Severity::Error),
            ..Quality::default()
        };
        q.arrange(&o.rules.ignored);
        let count = q.count;
        let stop = profile.gate == Gate::Block && count[0] > 0;
        if stop {
            self.quality = Some(q);
            cx.notify();
        }
        Some((count, stop))
    }

    /// Goes to the segment of a finding; the list stays open.
    fn go_to_finding(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = &mut self.quality else {
            return;
        };
        let Some(f) = q.findings.get(at) else {
            return;
        };
        q.at = Some(at);
        let (document, segment) = (f.document, f.segment);
        self.go_to_segment(document, segment, window, cx);
    }

    /// Says of a finding that it is right as it is, or takes that back; or the same of all of its kind.
    fn ignore(&mut self, finding: &Finding, kind: bool, ignored: bool, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let target = self
            .quality
            .as_ref()
            .and_then(|q| q.target(finding).cloned())
            .or_else(|| {
                let row = o.work.row_of(finding.segment)?;
                o.work.get(row)?.target().cloned()
            });
        let done = if !kind {
            o.work.ignore(&[(finding, target.as_ref())], ignored)
        } else if finding.severity == Severity::Warning || finding.check == Check::Spelling {
            o.work.ignore_kind(&finding.kind(), ignored)
        } else {
            // errors of a kind are ignored one by one: a new one is told
            let label = finding.label();
            let q = self.quality.as_ref();
            let all: Vec<_> = q
                .into_iter()
                .flat_map(|q| q.findings.iter().map(move |f| (f, q.target(f))))
                .filter(|(f, _)| f.label() == label)
                .collect();
            o.work.ignore(&all, ignored)
        };
        self.after_ignoring(done, cx);
    }

    /// Reads again what is ignored, after a change.
    pub fn after_ignoring(&mut self, done: omegaq_core::Result<()>, cx: &mut Context<Self>) {
        let Some(o) = &mut self.open else {
            return;
        };
        let now = done.and_then(|()| o.work.ignored());
        if let Some(now) = self.tell(now, cx)
            && let Some(o) = &mut self.open
        {
            o.rules.ignored = now;
        }
        self.arrange_quality();
        self.renew_spelling(cx);
    }

    /// What was found in the translation that a segment has now, and nobody ignored.
    fn marks_of(&self, segment: SegmentId, target: Option<&Text>) -> Vec<&Finding> {
        let Some(rules) = self.open.as_ref().map(|o| &o.rules) else {
            return Vec::new();
        };
        let found = rules.marks.get(&segment);
        let found = found.filter(|(was, _)| was.as_ref() == target);
        found
            .into_iter()
            .flat_map(|(_, all)| all)
            .filter(|f| !rules.ignored.has(f, target))
            .collect()
    }

    /// The most serious of it, and all of it in words.
    pub fn mark_of(&self, segment: SegmentId, target: Option<&Text>) -> Option<(Severity, String)> {
        let open = self.marks_of(segment, target);
        let worst = open.iter().map(|f| f.severity).min()?;
        let said: Vec<&str> = open.iter().map(|f| f.message.as_str()).collect();
        Some((worst, said.join("\n")))
    }

    /// What was found in the open segment, for the pane.
    pub fn findings_here(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let Some(o) = &self.open else {
            return Vec::new();
        };
        let Some(s) = o.work.get(o.active) else {
            return Vec::new();
        };
        let open = self.marks_of(s.id, s.target()).into_iter();
        open.enumerate()
            .map(|(i, f)| {
                let own = f.clone();
                div()
                    .flex()
                    .gap_2()
                    .py_1()
                    .border_b_1()
                    .border_color(look.border)
                    .child(
                        Icon::empty()
                            .path(severity_icon(f.severity))
                            .size(px(13.))
                            .mt(px(2.))
                            .flex_none()
                            .text_color(match f.severity {
                                Severity::Error => look.error,
                                Severity::Warning => look.warning,
                            }),
                    )
                    .child(div().flex_1().min_w_0().child(f.message.clone()))
                    .child(
                        Button::new(("ignore-here", i))
                            .ghost()
                            .xsmall()
                            .label(t("qa.ignore"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ignore(&own, false, true, cx);
                            })),
                    )
                    .into_any_element()
            })
            .collect()
    }

    // ------------------------------------------------------------------ the list

    pub fn quality_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = self.look;
        let (q, o) = (self.quality.as_ref()?, self.open.as_ref()?);
        let [errors, warnings] = q.count;
        let shown = Arc::clone(&q.lines);
        let summary = if q.running.is_some() {
            t("qa.running")
        } else {
            let said = tw("qa.summary", &[&errors, &warnings]);
            match &q.grammar {
                Progress::Of(..) => {
                    let note = self.grammar_note(&q.grammar).unwrap_or_default();
                    format!("{said}. {note}")
                }
                _ => said,
            }
        };
        // what was not checked, and why: may be long, so below
        let missing = o.spelling.missing && o.rules.profile.is_on(Check::Spelling);
        let missing = missing.then(|| {
            let language = crate::texts::language(o.work.language().code());
            tw("spelling.missing", &[&language])
        });
        let grammar =
            (!matches!(q.grammar, Progress::Of(..))).then(|| self.grammar_note(&q.grammar));
        let notes: Vec<_> = missing.into_iter().chain(grammar.flatten()).collect();
        let this = cx.entity().downgrade();
        let kinds = q.kinds.clone();
        let which = q.which.clone();
        let name = match &which {
            Which::All => t("qa.show.all"),
            Which::Severity(Severity::Error) => t("qa.show.errors"),
            Which::Severity(Severity::Warning) => t("qa.show.warnings"),
            Which::Kind(k) => k.clone(),
        };
        let filter = Button::new("qa-which")
            .small()
            .label(name.clone())
            .accessibility_label(format!("{}: {name}", t("qa.show")))
            .dropdown_caret(true)
            .dropdown_menu({
                let this = this.clone();
                move |mut menu: PopupMenu, _, _| {
                    let add = |menu: PopupMenu, label: String, value: Which| {
                        let (this, on) = (this.clone(), value == which);
                        menu.item(PopupMenuItem::new(label).checked(on).on_click(
                            move |_, _, cx| {
                                this.update(cx, |this, cx| {
                                    if let Some(q) = &mut this.quality {
                                        q.which = value.clone();
                                    }
                                    this.arrange_quality();
                                    cx.notify();
                                })
                                .ok();
                            },
                        ))
                    };
                    menu = add(menu, t("qa.show.all"), Which::All);
                    let errors = Which::Severity(Severity::Error);
                    menu = add(menu, t("qa.show.errors"), errors);
                    let warnings = Which::Severity(Severity::Warning);
                    menu = add(menu, t("qa.show.warnings"), warnings).separator();
                    for (kind, n) in &kinds {
                        menu = add(menu, format!("{kind} ({n})"), Which::Kind(kind.clone()));
                    }
                    menu.scrollable(true).max_h(px(420.))
                }
            });
        let choice = |id: &'static str, on: bool, set: fn(&mut Quality, bool), again: bool| {
            let this = this.clone();
            Checkbox::new(id)
                .label(t(&format!("qa.{id}")))
                .checked(on)
                .on_change(move |on, _, cx| {
                    let on = *on;
                    this.update(cx, |this, cx| {
                        if let Some(q) = &mut this.quality {
                            set(q, on);
                        }
                        this.arrange_quality();
                        if again {
                            this.run_quality(cx);
                        }
                        cx.notify();
                    })
                    .ok();
                })
        };
        let several = o.work.documents().len() > 1;
        let count = shown.len();
        let lines = uniform_list(
            "findings",
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .filter_map(|i| shown.get(i).copied())
                    .filter_map(|(at, ignored)| this.finding_line(at, ignored, cx))
                    .collect::<Vec<_>>()
            }),
        );
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_2()
            .py(px(4.))
            .bg(look.panel)
            .border_b_1()
            .border_color(look.border)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(t("qa.title")))
            .child(
                div()
                    .id("qa-summary")
                    .role(gpui_kit::Role::Status)
                    .aria_label(summary.clone())
                    .min_w_0()
                    .truncate()
                    .text_color(look.text2)
                    .child(summary),
            )
            .child(filter)
            .when(several, |d| {
                d.child(choice("everywhere", q.all, |q, on| q.all = on, true))
            })
            .child(choice(
                "ignored",
                q.show_ignored,
                |q, on| q.show_ignored = on,
                false,
            ))
            .child(div().flex_1())
            .child(
                Button::new("qa-again")
                    .small()
                    .label(t("qa.again"))
                    .on_click(cx.listener(|this, _, _, cx| this.run_quality(cx))),
            )
            .child(
                Button::new("qa-save")
                    .small()
                    .label(t("qa.report"))
                    .on_click(cx.listener(|this, _, window, cx| this.save_report(window, cx))),
            )
            .child(
                Button::new("qa-checks")
                    .small()
                    .label(t("qa.settings"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.enter_page(Page::Checks, window, cx);
                    })),
            )
            .child(
                Button::new("qa-close")
                    .small()
                    .ghost()
                    .icon(Icon::empty().path("icons/x.svg"))
                    .accessibility_label(t("qa.close"))
                    .tooltip(t("qa.close"))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_quality(window, cx))),
            );
        let nothing = (count == 0 && q.running.is_none()).then(|| {
            let key = if q.findings.is_empty() {
                "qa.none"
            } else {
                "qa.none.shown"
            };
            div().p_3().text_color(look.text3).child(t(key))
        });
        Some(
            div()
                .id("quality")
                .key_context("Quality")
                .flex_none()
                .h(px(250.))
                .flex()
                .flex_col()
                .border_t_1()
                .border_color(look.outline)
                .bg(look.editor)
                .child(head)
                .children(notes.into_iter().map(|note| {
                    let icon = Icon::empty().path("icons/triangle-alert.svg");
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py(px(3.))
                        .bg(look.panel)
                        .border_b_1()
                        .border_color(look.border)
                        .text_color(look.text2)
                        .child(icon.size(px(13.)).flex_none().text_color(look.warning))
                        .child(div().flex_1().min_w_0().child(note))
                }))
                .children(nothing)
                .child(lines.flex_1().min_h_0())
                .into_any_element(),
        )
    }

    fn finding_line(&self, at: usize, ignored: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = self.look;
        let q = self.quality.as_ref()?;
        let rules = &self.open.as_ref()?.rules;
        let f = q.findings.get(at)?;
        let mut place = (f.row + 1).to_string();
        if q.all {
            let name = q.names.get(f.document).map_or("", String::as_str);
            place = format!("{name} {place}");
        }
        // one that is ignored with its whole kind comes back only with it
        let by_kind = ignored && !rules.ignored.has_one(f, q.target(f));
        let (one, kind) = (f.clone(), f.clone());
        let message = f.message.replace('\n', " ");
        let tip = message.clone();
        Some(
            div()
                .id(("finding", at))
                .role(gpui_kit::Role::Button)
                .aria_label(format!("{place}: {}. {message}", f.label()))
                .h(px(LINE))
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .border_b_1()
                .border_color(look.border)
                .cursor_pointer()
                .when(q.at == Some(at), |d| d.bg(look.selected))
                .hover(|d| d.bg(look.raised))
                .when(ignored, |d| d.text_color(look.text3))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go_to_finding(at, window, cx);
                }))
                .child(
                    Icon::empty()
                        .path(severity_icon(f.severity))
                        .size(px(13.))
                        .flex_none()
                        .text_color(if ignored {
                            look.text3
                        } else {
                            match f.severity {
                                Severity::Error => look.error,
                                Severity::Warning => look.warning,
                            }
                        }),
                )
                .child(
                    div()
                        .w(px(if q.all { 190. } else { 44. }))
                        .flex_none()
                        .truncate()
                        .text_color(look.text3)
                        .child(place),
                )
                .child(
                    div()
                        .w(px(230.))
                        .flex_none()
                        .truncate()
                        .text_color(look.text2)
                        .child(f.label()),
                )
                .child(div().flex_1().min_w_0().truncate().child(message))
                .when(!by_kind, |d| {
                    d.child(
                        Button::new(("ignore", at))
                            .ghost()
                            .xsmall()
                            .label(t(if ignored { "qa.unignore" } else { "qa.ignore" }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.ignore(&one, false, !ignored, cx);
                            })),
                    )
                })
                .when(!ignored || by_kind, |d| {
                    d.child(
                        Button::new(("ignore-kind", at))
                            .ghost()
                            .xsmall()
                            .label(t(if ignored {
                                "qa.unignore.kind"
                            } else {
                                "qa.ignore.kind"
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.ignore(&kind, true, !ignored, cx);
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    fn save_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        let name = tw("qa.report.name", &[&o.work.name(), o.work.language()]);
        self.ask_new_file(
            &folder,
            &name,
            |this, path: PathBuf, _, cx| {
                let (Some(o), Some(q)) = (&this.open, &this.quality) else {
                    return;
                };
                let all: Vec<(&Finding, bool)> = q
                    .findings
                    .iter()
                    .map(|f| (f, o.rules.ignored.has(f, q.target(f))))
                    .collect();
                let table = report(&all, &q.items, &q.names);
                let done = write_whole(&path, table.as_bytes());
                if this.tell(done, cx).is_some() {
                    this.say_with_file(tw("export.done", &[&path.display()]), &path, cx);
                }
            },
            window,
            cx,
        );
    }
}

// ---------------------------------------------------------------------- what is looked for

/// A check of one's own, being written.
struct RuleForm {
    name: Entity<InputState>,
    source: Entity<InputState>,
    target: Entity<InputState>,
    must: bool,
    severity: Severity,
}

/// The page that says what is looked for.
pub struct Checks {
    profile: Profile,
    /// Only for the open language.
    own: bool,
    characters: Entity<InputState>,
    words: Entity<InputState>,
    ratio: [Entity<InputState>; 3],
    rules: Vec<RuleForm>,
}

impl Checks {
    pub fn new(profile: Profile, own: bool, window: &mut Window, cx: &mut Context<Editor>) -> Self {
        let mut input =
            |value: String| cx.new(|cx| InputState::new(window, cx).default_value(value));
        Self {
            characters: input(profile.forbidden_characters.clone()),
            words: input(profile.forbidden_words.join(", ")),
            ratio: [
                input(profile.length_ratio_min.to_string()),
                input(profile.length_ratio_max.to_string()),
                input(profile.length_ratio_from.to_string()),
            ],
            rules: profile
                .custom_rules
                .iter()
                .map(|r| RuleForm {
                    name: input(r.name.clone()),
                    source: input(r.source.clone()),
                    target: input(r.target.clone()),
                    must: r.must_match,
                    severity: r.severity,
                })
                .collect(),
            profile,
            own,
        }
    }

    /// The profile as it is written now.
    fn written(&self, cx: &App) -> Profile {
        let value = |s: &Entity<InputState>| s.read(cx).value().trim().to_owned();
        let number = |at: usize, usual: u32| value(&self.ratio[at]).parse().unwrap_or(usual);
        let words = value(&self.words);
        let words = words.split([',', '\n']).map(str::trim);
        Profile {
            forbidden_characters: value(&self.characters),
            forbidden_words: words.filter(|w| !w.is_empty()).map(str::to_owned).collect(),
            length_ratio_min: number(0, 50),
            length_ratio_max: number(1, 200),
            length_ratio_from: number(2, 20),
            custom_rules: self
                .rules
                .iter()
                .map(|r| Rule {
                    name: value(&r.name),
                    source: value(&r.source),
                    target: value(&r.target),
                    must_match: r.must,
                    severity: r.severity,
                })
                // one that was only begun
                .filter(|r| !(r.name.is_empty() && r.source.is_empty() && r.target.is_empty()))
                .collect(),
            ..self.profile.clone()
        }
    }
}

impl Editor {
    pub fn begin_checks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = self.open.as_ref().map(|o| {
            let code = o.work.language().to_string();
            o.work.profiles().map(|p| {
                let own = p.languages.contains_key(&code);
                (p.of(o.work.language()).clone(), own)
            })
        });
        if let Some((profile, own)) = read.and_then(|r| self.tell(r, cx)) {
            self.checks = Some(Checks::new(profile, own, window, cx));
        }
    }

    /// Keeps what is written on the page. Whether the page can be left.
    pub fn keep_checks(&mut self, cx: &mut Context<Self>) -> bool {
        let (Some(checks), Some(o)) = (&self.checks, &mut self.open) else {
            return true;
        };
        let profile = checks.written(cx);
        let own = checks.own;
        let done = profile.check().and_then(|()| {
            let mut all = o.work.profiles()?;
            let code = o.work.language().to_string();
            if own {
                all.languages.insert(code, profile);
            } else {
                all.languages.remove(&code);
                all.all = profile;
            }
            // nobody is kept on the page who only looks at it
            if all == o.work.profiles()? {
                Ok(())
            } else {
                o.work.set_profiles(&all)
            }
        });
        if self.tell(done, cx).is_none() {
            return false;
        }
        self.checks = None;
        self.load_rules(cx);
        if self.quality.is_some() {
            self.run_quality(cx);
        }
        true
    }

    pub fn checks_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let (Some(checks), Some(o)) = (&self.checks, &self.open) else {
            return div().into_any_element();
        };
        let this = cx.entity().downgrade();
        let radios =
            |id: &'static str, labels: [String; 2], on: bool, set: fn(&mut Checks, bool)| {
                let this = this.clone();
                let labels = labels.into_iter().enumerate();
                RadioGroup::vertical(id)
                    .children(labels.map(|(i, l)| Radio::new((id, i)).label(l)))
                    .selected_index(Some(usize::from(on)))
                    .on_change(move |i, _, cx| {
                        let on = *i == 1;
                        this.update(cx, |this, cx| {
                            if let Some(c) = &mut this.checks {
                                set(c, on);
                            }
                            cx.notify();
                        })
                        .ok();
                    })
            };
        let labelled = |label: String, state: &Entity<InputState>| {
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
        };
        let mut parts: Vec<AnyElement> = Vec::new();
        if o.work.languages().len() > 1 {
            let labels = [
                t("checks.for.all"),
                tw("checks.for.one", &[&language(o.work.language().code())]),
            ];
            parts.push(
                radios("checks-for", labels, checks.own, |c, on| c.own = on).into_any_element(),
            );
        }
        for group in Group::ALL {
            if group == Group::Custom {
                continue;
            }
            parts.push(self.heading(group.label()).into_any_element());
            for &check in Check::ALL.iter().filter(|c| c.group() == group) {
                parts.push(self.check_line(check, &checks.profile, cx));
            }
            match group {
                Group::Segments => {
                    let characters = labelled(t("checks.characters"), &checks.characters);
                    parts.push(characters.into_any_element());
                }
                Group::Terms => {
                    let words = labelled(t("checks.words"), &checks.words);
                    parts.push(words.into_any_element());
                }
                Group::Length => {
                    for (key, state) in ["checks.min", "checks.max", "checks.from"]
                        .into_iter()
                        .zip(&checks.ratio)
                    {
                        parts.push(labelled(t(key), state).into_any_element());
                    }
                }
                _ => {}
            }
        }
        parts.push(self.heading(Group::Custom.label()).into_any_element());
        parts.push(self.hint(t("checks.rules.help")).into_any_element());
        for (i, rule) in checks.rules.iter().enumerate() {
            parts.push(self.rule_form(i, rule, cx));
        }
        parts.push(
            div()
                .pt_2()
                .flex()
                .child(
                    Button::new("rule-add")
                        .small()
                        .label(t("checks.rules.add"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let mut input = || cx.new(|cx| InputState::new(window, cx));
                            let rule = RuleForm {
                                name: input(),
                                source: input(),
                                target: input(),
                                must: false,
                                severity: Severity::Warning,
                            };
                            if let Some(c) = &mut this.checks {
                                c.rules.push(rule);
                            }
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        parts.push(self.heading(t("checks.when")).into_any_element());
        parts.push(
            Switch::new("on-confirm")
                .checked(checks.profile.check_on_confirm)
                .label(t("checks.on_confirm"))
                .on_change({
                    let this = this.clone();
                    move |on, _, cx| {
                        this.update(cx, |this, cx| {
                            if let Some(c) = &mut this.checks {
                                c.profile.check_on_confirm = *on;
                            }
                            cx.notify();
                        })
                        .ok();
                    }
                })
                .into_any_element(),
        );
        parts.push(self.heading(t("checks.gate")).into_any_element());
        parts.push(
            radios(
                "checks-gate",
                [t("checks.gate.warn"), t("checks.gate.block")],
                checks.profile.gate == Gate::Block,
                |c, on| c.profile.gate = if on { Gate::Block } else { Gate::Warn },
            )
            .into_any_element(),
        );
        parts.push(
            div()
                .pt_4()
                .flex()
                .gap_2()
                .child(
                    Button::new("checks-done")
                        .small()
                        .primary()
                        .label(t("page.back"))
                        .on_click(cx.listener(|this, _, window, cx| this.leave_page(window, cx))),
                )
                .child(
                    Button::new("profile-in")
                        .small()
                        .label(t("checks.import"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.ask_files(
                                t("checks.import"),
                                false,
                                |this, files, window, cx| this.take_profile(&files, window, cx),
                                window,
                                cx,
                            );
                        })),
                )
                .child(
                    Button::new("profile-out")
                        .small()
                        .label(t("checks.export"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_profile(window, cx);
                        })),
                )
                .into_any_element(),
        );
        parts.push(self.hint(t("checks.files.help")).pt_1().into_any_element());
        self.framed_page(t("checks.title"), t("checks.help"), parts, cx)
            .into_any_element()
    }

    /// A button for how serious something is.
    fn severity_button(
        id: impl Into<ElementId>,
        now: Severity,
        set: impl Fn(&mut Checks, Severity) + 'static,
        cx: &mut Context<Self>,
    ) -> Button {
        let (label, other) = match now {
            Severity::Error => ("checks.error", Severity::Warning),
            Severity::Warning => ("checks.warning", Severity::Error),
        };
        Button::new(id)
            .xsmall()
            .icon(Icon::empty().path(severity_icon(now)))
            .label(t(label))
            .tooltip(t("checks.severity"))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(c) = &mut this.checks {
                    set(c, other);
                }
                cx.notify();
            }))
    }

    fn check_line(&self, check: Check, profile: &Profile, cx: &mut Context<Self>) -> AnyElement {
        let (on, severity) = (profile.is_on(check), profile.severity(check));
        let this = cx.entity().downgrade();
        let serious = Self::severity_button(
            check.name(),
            severity,
            move |c, s| c.profile.set(check, on, s),
            cx,
        );
        div()
            .flex()
            .items_center()
            .justify_between()
            .py(px(3.))
            .border_b_1()
            .border_color(self.look.border)
            .child(
                Checkbox::new(SharedString::from(format!("on-{}", check.name())))
                    .label(check.label())
                    .checked(on)
                    .on_change(move |on, _, cx| {
                        this.update(cx, |this, cx| {
                            if let Some(c) = &mut this.checks {
                                c.profile.set(check, *on, severity);
                            }
                            cx.notify();
                        })
                        .ok();
                    }),
            )
            .when(on, |d| d.child(serious))
            .into_any_element()
    }

    fn rule_form(&self, i: usize, rule: &RuleForm, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let field = |key: &str, state: &Entity<InputState>| {
            div()
                .flex_1()
                .min_w_0()
                .child(self.hint(t(key)))
                .child(Input::new(state).small().aria_label(t(key)))
        };
        let serious = Self::severity_button(
            ("rule-severity", i),
            rule.severity,
            move |c, s| {
                if let Some(r) = c.rules.get_mut(i) {
                    r.severity = s;
                }
            },
            cx,
        );
        div()
            .py_2()
            .border_b_1()
            .border_color(self.look.border)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(field("checks.rule.name", &rule.name))
                    .child(field("checks.rule.source", &rule.source))
                    .child(field("checks.rule.target", &rule.target)),
            )
            .child(
                div()
                    .pt_1()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        Checkbox::new(("rule-must", i))
                            .label(t("checks.rule.must"))
                            .checked(rule.must)
                            .on_change(move |on, _, cx| {
                                this.update(cx, |this, cx| {
                                    let rules = this.checks.as_mut().map(|c| &mut c.rules);
                                    if let Some(r) = rules.and_then(|r| r.get_mut(i)) {
                                        r.must = *on;
                                    }
                                    cx.notify();
                                })
                                .ok();
                            }),
                    )
                    .child(serious)
                    .child(
                        Button::new(("rule-remove", i))
                            .xsmall()
                            .ghost()
                            .label(t("new.files.remove"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(c) = &mut this.checks {
                                    c.rules.remove(i);
                                }
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    /// A profile from a file, also one of the Java version.
    fn take_profile(&mut self, files: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = files.first() else {
            return;
        };
        let read = std::fs::read_to_string(file)
            .map_err(|e| omegaq_core::Error::new("file.not_read", &[&file.display(), &e]))
            .and_then(|json| Profile::read(&json));
        let own = self.checks.as_ref().is_some_and(|c| c.own);
        if let Some(profile) = self.tell(read, cx) {
            self.checks = Some(Checks::new(profile, own, window, cx));
        }
        cx.notify();
    }

    fn save_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(checks)) = (&self.open, &self.checks) else {
            return;
        };
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        let json = checks.written(cx).written();
        self.ask_new_file(
            &folder,
            "qa-profile.json",
            move |this, path: PathBuf, _, cx| {
                let done = write_whole(&path, json.as_bytes());
                if this.tell(done, cx).is_some() {
                    this.say_with_file(tw("export.done", &[&path.display()]), &path, cx);
                }
            },
            window,
            cx,
        );
    }
}
