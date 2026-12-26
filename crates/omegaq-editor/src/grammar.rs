// SPDX-License-Identifier: GPL-3.0-or-later
//! Grammar and style by LanguageTool, for QA. It is started, or looked for, when it is needed first; everything goes on
//! beside the window.

use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use gpui_kit::{
    component::{
        Sizable as _,
        button::Button,
        input::{Input, InputEvent, InputState},
        switch::Switch,
    },
    *,
};
use omegaq_core::{
    Language, Result,
    grammar::{Problem, findings},
    project::SegmentId,
    qa::{Check, Finding, Item},
};
use omegaq_net::{LanguageTool, Program};

use crate::{
    editor::Editor,
    texts::{language, t, tw},
};

/// So many segments are looked at before the list shows what was found in them.
const PART: usize = 60;

/// LanguageTool, once it is there. A failure is kept too, so that not every segment waits for it again.
#[derive(Default)]
pub struct Tool {
    /// The `languagetool-server.jar` or the address.
    place: String,
    program: Program,
    ready: Mutex<Option<Result<Arc<LanguageTool>>>>,
}

impl Tool {
    /// Starts it if it is not there; waits.
    fn get(&self) -> Result<Arc<LanguageTool>> {
        let mut ready = self.ready.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = &*ready {
            return known.clone();
        }
        let place = self.place.trim();
        let is_file = Path::new(place)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("jar"));
        let new = if is_file {
            self.program.start(Path::new(place))
        } else {
            LanguageTool::connect(place)
        };
        let new = new.map(Arc::new);
        *ready = Some(new.clone());
        new
    }

    /// Ends the program, if it was started here.
    pub fn stop(&self) {
        self.program.stop();
    }

    /// Tries again next time, if it did not work.
    fn forget_failure(&self) {
        // while it starts there is none
        if let Ok(mut ready) = self.ready.try_lock()
            && matches!(&*ready, Some(Err(_)))
        {
            *ready = None;
        }
    }
}

/// How far LanguageTool is with a run of QA.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Progress {
    /// It is not asked.
    #[default]
    Off,
    /// So many of all.
    Of(usize, usize),
    Done,
    /// It does not know the language.
    Unknown,
    Failed(String),
}

/// What was found in some segments; `None` when the language is not known.
type Found = Result<Option<Vec<Vec<Problem>>>>;

impl Editor {
    /// The box for its place, in the settings.
    pub fn new_tool_box(
        place: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(place.to_owned())
                .placeholder("http://localhost:8081")
        });
        let changed = cx.subscribe(&input, |this, input, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                let place = input.read(cx).value().trim().to_owned();
                this.set_tool(place, cx);
            }
        });
        (input, changed)
    }

    fn set_tool(&mut self, place: String, cx: &mut Context<Self>) {
        if self.settings.languagetool != place {
            self.settings.languagetool = place;
            self.stop_tool();
            self.tool_said = None;
            self.save_settings(cx);
        }
    }

    /// Ends the program, if it was started here.
    pub fn stop_tool(&mut self) {
        self.tool.stop();
        self.tool = Arc::new(Tool {
            place: self.settings.languagetool.clone(),
            ..Tool::default()
        });
    }

    fn checks_grammar(&self) -> bool {
        let on = |o: &crate::editor::Open| o.rules.profile.is_on(Check::Grammar);
        self.settings.grammar && self.open.as_ref().is_some_and(on)
    }

    /// The question that goes to the background.
    fn ask_tool(
        &self,
        items: Vec<Item>,
        cx: &mut Context<Self>,
    ) -> Option<Task<(Vec<Item>, Found)>> {
        let o = self.open.as_ref()?;
        let tool = Arc::clone(&self.tool);
        let (from, to): (Language, Language) =
            (o.work.source_language().clone(), o.work.language().clone());
        // without a dictionary of our own, it looks at the spelling too
        let spelling = o.spelling.missing;
        Some(cx.background_executor().spawn(async move {
            let found = tool.get().and_then(|tool| {
                let Some(known) = tool.knows(&from, &to, spelling) else {
                    return Ok(None);
                };
                let targets: Vec<_> = items.iter().filter_map(|i| i.target.as_ref()).collect();
                tool.check_all(&targets, &known).map(Some)
            });
            (items, found)
        }))
    }

    /// Looks through what QA has just looked through, part by part.
    pub fn run_grammar(&mut self, run: u64, items: &[Item], cx: &mut Context<Self>) {
        if !self.checks_grammar() {
            return;
        }
        self.tool.forget_failure();
        let items: Vec<Item> = items
            .iter()
            .filter(|i| i.target.as_ref().is_some_and(|t| !t.is_blank()))
            .cloned()
            .collect();
        let all = items.len();
        self.grammar_is(Progress::Of(0, all), cx);
        cx.spawn(async move |this, cx| {
            let mut items = items.into_iter();
            let mut done = 0;
            loop {
                let part: Vec<Item> = items.by_ref().take(PART).collect();
                if part.is_empty() {
                    this.update(cx, |this, cx| this.grammar_is(Progress::Done, cx))
                        .ok();
                    return;
                }
                done += part.len();
                let asked = this.update(cx, |this, cx| {
                    this.is_run(run).then(|| this.ask_tool(part, cx)).flatten()
                });
                let Ok(Some(asked)) = asked else {
                    return;
                };
                let (part, found) = asked.await;
                let go_on = this.update(cx, |this, cx| {
                    if !this.is_run(run) {
                        return false;
                    }
                    match found {
                        Ok(Some(found)) => {
                            this.add_grammar(&part, &found);
                            this.grammar_is(Progress::Of(done, all), cx);
                            true
                        }
                        Ok(None) => {
                            this.grammar_is(Progress::Unknown, cx);
                            false
                        }
                        Err(e) => {
                            this.grammar_is(Progress::Failed(e.to_string()), cx);
                            false
                        }
                    }
                });
                if !go_on.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Looks at a segment that was just confirmed.
    pub fn check_grammar(&mut self, item: Item, cx: &mut Context<Self>) {
        if !self.checks_grammar() || item.target.as_ref().is_none_or(omegaq_core::Text::is_blank) {
            return;
        }
        let Some(asked) = self.ask_tool(vec![item], cx) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let (item, found) = asked.await;
            if let Ok(Some(found)) = found {
                this.update(cx, |this, cx| {
                    this.add_grammar(&item, &found);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// Puts what was found beside the segments and in the list. A translation that has changed meanwhile is left.
    fn add_grammar(&mut self, items: &[Item], found: &[Vec<Problem>]) {
        let Some(o) = &mut self.open else {
            return;
        };
        let profile = Arc::clone(&o.rules.profile);
        let mut new: Vec<Finding> = Vec::new();
        let mut looked: Vec<SegmentId> = Vec::new();
        for (item, problems) in items.iter().zip(found) {
            let mark = o
                .rules
                .marks
                .entry(item.segment)
                .or_insert_with(|| (item.target.clone(), Vec::new()));
            if mark.0 != item.target {
                continue;
            }
            looked.push(item.segment);
            let findings = findings(item, problems, &profile);
            mark.1.retain(|f| f.check != Check::Grammar);
            mark.1.extend(findings.iter().cloned());
            new.extend(findings);
        }
        if let Some(q) = &mut self.quality {
            q.add_grammar(&looked, new, &o.rules.ignored);
        }
    }

    /// Asks it something, to see whether it is there.
    fn try_tool(&mut self, cx: &mut Context<Self>) {
        self.tool.forget_failure();
        self.tool_said = Some((t("grammar.looking"), false));
        let tool = Arc::clone(&self.tool);
        let asked = cx.background_executor().spawn({
            let tool = Arc::clone(&tool);
            async move { tool.get() }
        });
        cx.spawn(async move |this, cx| {
            let got = asked.await;
            this.update(cx, |this, cx| {
                // another place was typed meanwhile
                if !Arc::ptr_eq(&tool, &this.tool) {
                    return;
                }
                this.tool_said = Some(match got {
                    Ok(tool) => (tw("grammar.there", &[&tool.languages()]), false),
                    Err(e) => (e.to_string(), true),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// What the summary of QA says about it.
    pub fn grammar_note(&self, progress: &Progress) -> Option<String> {
        Some(match progress {
            Progress::Off | Progress::Done => return None,
            Progress::Of(done, all) => tw("grammar.progress", &[done, all]),
            Progress::Unknown => {
                let code = self.open.as_ref()?.work.language().code().to_owned();
                tw("grammar.unknown", &[&language(&code)])
            }
            Progress::Failed(e) => e.clone(),
        })
    }

    /// The part of the settings page.
    pub fn grammar_settings(&self, cx: &mut Context<Self>) -> [(String, String, AnyElement); 2] {
        let look = self.look;
        let this = cx.entity().downgrade();
        let on = Switch::new("grammar")
            .checked(self.settings.grammar)
            .accessibility_label(t("settings.grammar.on"))
            .on_change(move |on, _, cx| {
                this.update(cx, |this, cx| {
                    this.settings.grammar = *on;
                    if !*on {
                        this.stop_tool();
                    }
                    this.save_settings(cx);
                })
                .ok();
            });
        let said = self.tool_said.clone().map(|(said, bad)| {
            div()
                .pt_1()
                .text_size(px(11.))
                .text_color(if bad { look.error_text } else { look.text2 })
                .child(said)
        });
        let place = div()
            .w(px(330.))
            .child(
                Input::new(&self.tool_box)
                    .small()
                    .aria_label(t("settings.grammar.place")),
            )
            .child(
                div()
                    .pt_1()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("tool-file")
                            .small()
                            .label(t("grammar.choose"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ask_files(
                                    t("grammar.choose"),
                                    false,
                                    |this, files, window, cx| {
                                        let Some(file) = files.first() else {
                                            return;
                                        };
                                        let place = file.to_string_lossy().into_owned();
                                        this.tool_box.update(cx, |s, cx| {
                                            s.set_value(place.clone(), window, cx);
                                        });
                                        this.set_tool(place, cx);
                                        this.try_tool(cx);
                                    },
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new("tool-try")
                            .small()
                            .label(t("grammar.try"))
                            .on_click(cx.listener(|this, _, _, cx| this.try_tool(cx))),
                    ),
            )
            .children(said);
        [
            (
                t("settings.grammar.on"),
                t("settings.grammar.help"),
                on.into_any_element(),
            ),
            (
                t("settings.grammar.place"),
                t("settings.grammar.place.help"),
                place.into_any_element(),
            ),
        ]
    }
}
