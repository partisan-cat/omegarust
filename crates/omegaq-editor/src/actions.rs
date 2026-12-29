// SPDX-License-Identifier: GPL-3.0-or-later
//! What a project does by itself: the page and the part of the new project where that is said, and doing it.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::Duration,
};

use gpui_kit::{
    component::{
        Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Error, Language,
    actions::{Action, Around, Line, Outcome, What, When, Which},
    library::Pretranslation,
    message,
    project::{DocumentId, Overwrite, Project, SegmentId},
    workflow::Step,
};

use crate::{
    editor::{Editor, Page},
    pages::{Busy, analysis_word},
    texts::{language, t, tw},
    tmlist::moment,
    wizard::{CONFIRM, RATES, rate_name},
};

/// So many of the things done are shown.
const SHOWN: usize = 30;

/// Whose actions are being changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// Those of the open project.
    Open,
    /// Those of the new one that is being filled in.
    New,
}

/// An action that waits for its turn.
struct Waiting {
    project: PathBuf,
    action: Action,
    documents: Vec<DocumentId>,
    language: Language,
}

/// Actions on their way.
#[derive(Default)]
pub struct Automation {
    waiting: VecDeque<Waiting>,
    working: bool,
    /// The one that is being done. It goes on whatever page is open.
    pub busy: Option<Busy>,
    what: String,
    /// What was done since they began.
    done: Vec<Line>,
    /// What is said before that, when they are done: what was there to say when they began.
    pub before: Vec<String>,
}

fn name(key: &str) -> String {
    message::text(key, &[])
}

impl Editor {
    // ------------------------------------------------------------------ doing them

    /// Does what the project does by itself when this happens to these documents. The languages are done one after the
    /// other, in the background.
    pub fn happened(
        &mut self,
        when: When,
        documents: &[DocumentId],
        languages: &[Language],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(o) = &self.open else {
            return;
        };
        // in a project of a server, that is said when it is done there
        if o.work.away().is_some() {
            return;
        }
        let actions = o.work.actions_for(when);
        let Some(actions) = self.tell(actions, cx) else {
            return;
        };
        self.do_actions(&actions, documents, languages, window, cx);
    }

    /// When all of a document is confirmed now: one of those that have these segments.
    pub fn confirmed_now(
        &mut self,
        segments: &[SegmentId],
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let when = When::done(step);
        let Some(o) = &self.open else {
            return;
        };
        if o.work.away().is_some() || o.work.actions_for(when).is_ok_and(|all| all.is_empty()) {
            return;
        }
        let to = o.work.language().clone();
        let documents = o.work.done_with(segments, step);
        let Some(documents) = self.tell(documents, cx) else {
            return;
        };
        self.happened(when, &documents, &[to], window, cx);
    }

    pub fn do_actions(
        &mut self,
        actions: &[Action],
        documents: &[DocumentId],
        languages: &[Language],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(o) = &self.open else {
            return;
        };
        if documents.is_empty() {
            return;
        }
        for &action in actions {
            for language in languages {
                self.automation.waiting.push_back(Waiting {
                    project: o.work.path().to_owned(),
                    action,
                    documents: documents.to_vec(),
                    language: language.clone(),
                });
            }
        }
        if self.automation.waiting.is_empty() || self.automation.working {
            return;
        }
        self.automation.working = true;
        cx.spawn_in(window, async move |this, cx| {
            loop {
                // other long work goes first
                let busy = this.update(cx, |this, _| this.busy.is_some());
                let Ok(busy) = busy else {
                    return;
                };
                if busy {
                    let pause = cx.background_executor().timer(Duration::from_millis(200));
                    pause.await;
                    continue;
                }
                let Ok(next) = this.update(cx, |this, cx| this.next_action(cx)) else {
                    return;
                };
                let Some((project, what, ready)) = next else {
                    break;
                };
                let outcome = match ready {
                    Ok(work) => work.await,
                    Err(e) => Err(e),
                };
                let kept = this.update_in(cx, |this, window, cx| {
                    this.automation.busy = None;
                    this.action_done(&project, &what, outcome, window, cx);
                    cx.notify();
                });
                if kept.is_err() {
                    return;
                }
            }
            this.update(cx, |this, cx| this.actions_done(cx)).ok();
        })
        .detach();
    }

    /// Takes what the next action needs out of the project, and begins it.
    #[allow(clippy::type_complexity)]
    fn next_action(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<(
        PathBuf,
        String,
        Result<Task<Result<Option<Outcome>, Error>>, Error>,
    )> {
        let path = self.open.as_ref().map(|o| o.work.path().to_owned());
        // a project that is closed does nothing more
        self.automation
            .waiting
            .retain(|w| Some(&w.project) == path.as_ref());
        let next = self.automation.waiting.pop_front()?;
        let unconfirmed = self.settings.unconfirmed();
        self.save_typed(cx);
        let o = self.open.as_ref()?;
        let what = next.action.describe();
        let ready = o
            .work
            .prepare(next.action, &next.documents, &next.language, unconfirmed);
        let ready = match ready {
            Ok(ready) => ready,
            Err(e) => return Some((next.project, what, Err(e))),
        };
        self.automation.what = ready.describe();
        let busy = Busy::new(ready.size());
        let (done, stop) = busy.handles();
        self.automation.busy = Some(busy);
        self.watch_busy(cx);
        let weights = self.settings.weights;
        let at = moment(Project::time()).replace(':', ".");
        let work = cx.background_executor().spawn(async move {
            let around = Around {
                moment: &at,
                weights,
                word: analysis_word,
            };
            ready.run(around, &|| {
                done.fetch_add(1, Ordering::Relaxed);
                !stop.load(Ordering::Relaxed)
            })
        });
        Some((next.project, what, Ok(work)))
    }

    fn action_done(
        &mut self,
        project: &Path,
        what: &str,
        outcome: Result<Option<Outcome>, Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // what somebody typed meanwhile
        self.save_typed(cx);
        let Some(o) = self.open.as_mut().filter(|o| o.work.path() == project) else {
            return;
        };
        let line = match outcome {
            Ok(Some(outcome)) => {
                let before = o.work.len();
                let fills = o.work.finish(outcome);
                let here = self.page == Page::Grid;
                if here && fills.as_ref().is_ok_and(|(_, changed)| *changed) {
                    self.texts_changed(before, window, cx);
                }
                fills.map(|(line, _)| line)
            }
            // somebody stopped it, and does not want the others either
            Ok(None) => {
                self.automation.waiting.clear();
                return;
            }
            Err(e) => o.work.not_done(what, &e),
        };
        if let Some(o) = &mut self.open {
            o.progress = o.work.progress();
        }
        if let Some(line) = self.tell(line, cx) {
            self.automation.done.push(line);
        }
    }

    fn actions_done(&mut self, cx: &mut Context<Self>) {
        self.automation.working = false;
        let done = std::mem::take(&mut self.automation.done);
        // TMs and translations may be others now
        self.load_matches(cx);
        let mut said = std::mem::take(&mut self.automation.before);
        said.extend(done.iter().map(|l| l.said.clone()));
        let lines = said.len();
        let said = said.join("\n");
        let mut files = done.iter().filter_map(|l| l.file.as_ref());
        if said.is_empty() {
            // somebody stopped them
        } else if done.iter().any(|l| l.failed) {
            self.say_bad(said, cx);
        } else if let Some(file) = files.next_back() {
            self.say_with_file(said, file, cx);
        } else {
            self.say(said, cx);
        }
        if lines > 1
            && let Some(note) = &mut self.note
        {
            note.until += Duration::from_secs(10);
        }
        cx.notify();
    }

    /// What is being done now, for the line under the grid.
    pub fn actions_status(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let busy = self.automation.busy.as_ref()?;
        let what = format!("{} · {}", self.automation.what, busy.words());
        Some(
            div()
                .id("actions-status")
                .role(gpui_kit::Role::Button)
                .aria_label(what.clone())
                .cursor_pointer()
                .text_color(self.look.accent)
                .child(what)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.enter_page(Page::Actions, window, cx);
                }))
                .into_any_element(),
        )
    }

    // ------------------------------------------------------------------ saying what they are

    fn actions_of(&self, whose: Whose) -> Vec<Action> {
        match whose {
            Whose::Open => {
                let o = self.open.as_ref();
                o.and_then(|o| o.work.actions().ok()).unwrap_or_default()
            }
            Whose::New => self.new_actions().unwrap_or_default(),
        }
    }

    fn change_actions(
        &mut self,
        whose: Whose,
        change: impl FnOnce(&mut Vec<Action>),
        cx: &mut Context<Self>,
    ) {
        let mut all = self.actions_of(whose);
        change(&mut all);
        match whose {
            Whose::Open => {
                if self.may_set(cx)
                    && let Some(o) = &mut self.open
                {
                    let done = o.work.set_actions(&all);
                    self.tell(done, cx);
                }
            }
            Whose::New => self.set_new_actions(all),
        }
        cx.notify();
    }

    /// What is chosen, with its name before it.
    fn choice_line(&self, name: String, control: AnyElement) -> Div {
        div()
            .flex()
            .gap_2()
            .items_center()
            .child(div().w(px(180.)).text_color(self.look.text2).child(name))
            .child(control)
    }

    /// How to pre-translate: from which match on, which ones are confirmed, and whether they are locked.
    pub fn fill_choices(
        &self,
        id: usize,
        how: Pretranslation,
        set: impl Fn(&mut Self, Pretranslation, &mut Context<Self>) + Copy + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let line = |key: &str, control: AnyElement| self.choice_line(t(key), control);
        let lowest = Self::pick_one(
            ("fill-lowest", id),
            t("fill.lowest"),
            how.lowest,
            RATES.map(|v| (v, rate_name(v))),
            move |this, lowest, cx| set(this, Pretranslation { lowest, ..how }, cx),
            cx,
        );
        let confirm = Self::pick_one(
            ("fill-confirm", id),
            t("fill.confirm"),
            how.confirm_from,
            CONFIRM.map(|v| (v, rate_name(v))),
            move |this, confirm_from, cx| {
                let how = Pretranslation {
                    confirm_from,
                    lock: how.lock && confirm_from > 0,
                    ..how
                };
                set(this, how, cx);
            },
            cx,
        );
        div()
            .pt_2()
            .pl(px(28.))
            .flex()
            .flex_col()
            .gap_2()
            .child(line("fill.lowest", lowest))
            .child(line("fill.confirm", confirm))
            .child(
                Checkbox::new(("fill-lock", id))
                    .label(t("fill.lock"))
                    .checked(how.lock)
                    .disabled(!how.confirms())
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        set(this, Pretranslation { lock: *on, ..how }, cx);
                    })),
            )
    }

    /// The list of actions, where each can be changed.
    pub fn action_list(&self, whose: Whose, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let all = self.actions_of(whose);
        let mut out = Vec::new();
        if all.is_empty() {
            let none = div().py_2().text_color(look.text3).child(t("auto.none"));
            out.push(none.into_any_element());
        }
        let count = all.len();
        for (i, action) in all.into_iter().enumerate() {
            out.push(self.action_line(whose, i, count, action, cx));
        }
        out.push(
            div()
                .pt_3()
                .flex()
                .child(
                    Button::new("action-add")
                        .small()
                        .label(t("auto.add"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change_actions(whose, |all| all.push(Action::default()), cx);
                        })),
                )
                .into_any_element(),
        );
        out
    }

    fn action_line(
        &self,
        whose: Whose,
        i: usize,
        count: usize,
        action: Action,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let change = move |change: fn(&mut Action, Action)| {
            move |this: &mut Self, new: Action, cx: &mut Context<Self>| {
                let set = |all: &mut Vec<Action>| {
                    if let Some(a) = all.get_mut(i) {
                        change(a, new);
                    }
                };
                this.change_actions(whose, set, cx);
            }
        };
        let replace = change(|a, new| *a = new);
        // what a newer version made cannot be changed here, only taken out
        let known = action.when != When::Unknown && action.what != What::Unknown;
        let there = whose == Whose::Open && self.is_copy();
        let when_there = matches!(action.when, When::Import | When::Update);
        let not_there = known && there && !(when_there && action.what == What::Pretranslate);
        let when = Self::pick_one(
            ("action-when", i),
            t("auto.when"),
            action.when,
            When::ALL.map(|v| (v, name(v.name()))),
            move |this, when, cx| replace(this, Action { when, ..action }, cx),
            cx,
        );
        let what = Self::pick_one(
            ("action-what", i),
            t("auto.what"),
            action.what,
            What::ALL.map(|v| (v, name(v.name()))),
            move |this, what, cx| replace(this, Action { what, ..action }, cx),
            cx,
        );
        let which = (action.what == What::Master).then(|| {
            Self::pick_one(
                ("action-which", i),
                t("auto.which"),
                action.which,
                Which::ALL.map(|v| (v, name(v.name()))),
                move |this, which, cx| replace(this, Action { which, ..action }, cx),
                cx,
            )
        });
        let fill = (action.what == What::Pretranslate).then(|| {
            let set = move |this: &mut Self, fill, cx: &mut Context<Self>| {
                replace(this, Action { fill, ..action }, cx);
            };
            self.fill_choices(i + 1, action.fill, set, cx)
        });
        let button = |id: &'static str, icon: &str, label: String| {
            Button::new((id, i))
                .small()
                .ghost()
                .icon(Icon::empty().path(format!("icons/{icon}.svg")))
                .tooltip(label.clone())
                .accessibility_label(label)
        };
        div()
            .py_2()
            .border_b_1()
            .border_color(look.border)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(20.))
                            .flex_none()
                            .text_color(look.text3)
                            .child(format!("{}", i + 1)),
                    )
                    .when(!known, |d| {
                        d.child(div().flex_1().child(name("actions.newer")))
                    })
                    .when(known, |d| d.child(when).child(what).child(div().flex_1()))
                    .when(known && whose == Whose::Open, |d| {
                        d.child(
                            Button::new(("action-now", i))
                                .small()
                                .label(t("auto.now"))
                                .tooltip(t("auto.now.help"))
                                .disabled(
                                    self.automation.working
                                        || there && action.what != What::Pretranslate,
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.do_now(action, window, cx);
                                })),
                        )
                    })
                    .child(
                        button("action-up", "chevron-up", t("auto.up"))
                            .disabled(i == 0)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change_actions(whose, |all| all.swap(i, i - 1), cx);
                            })),
                    )
                    .child(
                        button("action-down", "chevron-down", t("auto.down"))
                            .disabled(i + 1 == count)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change_actions(whose, |all| all.swap(i, i + 1), cx);
                            })),
                    )
                    .child(
                        button("action-remove", "x", t("new.files.remove")).on_click(cx.listener(
                            move |this, _, _, cx| {
                                let out = |all: &mut Vec<Action>| {
                                    all.remove(i);
                                };
                                this.change_actions(whose, out, cx);
                            },
                        )),
                    ),
            )
            .when(not_there, |d| {
                let said = self.hint(t("auto.not_there")).text_color(look.warning);
                d.child(said.pt_1().pl(px(28.)))
            })
            .children(fill)
            .children(which.map(|which| {
                let line = self.choice_line(t("auto.which"), which);
                line.pt_2().pl(px(28.))
            }))
            .into_any_element()
    }

    /// Does an action now, for all documents and languages.
    pub fn do_now(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_copy() {
            if self.may_set(cx) {
                let (all, nothing) = ((true, true), Overwrite::Nothing);
                self.pretranslate_there(all, action.fill, nothing, window, cx);
            }
            return;
        }
        let Some(o) = &self.open else {
            return;
        };
        let documents: Vec<DocumentId> = o.work.documents().iter().map(|d| d.id).collect();
        let languages = o.work.languages();
        self.do_actions(&[action], &documents, &languages, window, cx);
    }

    // ------------------------------------------------------------------ the page

    pub fn actions_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let Some(o) = &self.open else {
            return div().into_any_element();
        };
        let mut parts = self.action_list(Whose::Open, cx);
        if self.is_copy() {
            let help = self.hint(t("auto.there.help")).pt_2();
            parts.insert(0, help.into_any_element());
        }
        let masters = |a: &Action| a.what == What::Master;
        let without: Vec<String> = (o.work.languages().iter())
            .filter(|l| o.work.master(l).is_ok_and(|m| m.is_none()))
            .map(|l| language(l.code()))
            .collect();
        let masters = !self.is_copy() && self.actions_of(Whose::Open).iter().any(masters);
        if masters && !without.is_empty() {
            parts.push(
                div()
                    .pt_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_color(look.warning)
                            .child(tw("auto.no_master", &[&without.join(", ")])),
                    )
                    .child(
                        Button::new("actions-tms")
                            .small()
                            .label(t("auto.to_tms"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.enter_page(Page::Memories, window, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        if let Some(busy) = &self.automation.busy {
            let what = div().pt_3().child(self.automation.what.clone());
            parts.push(what.into_any_element());
            parts.push(self.bar_of(busy, |this| this.automation.busy = None, cx));
        }
        let done = o.work.actions_done().unwrap_or_default();
        if !done.is_empty() {
            parts.push(self.heading(t("auto.done")).pt_4().into_any_element());
        }
        for (i, line) in done.into_iter().take(SHOWN).enumerate() {
            let there = line.file.filter(|f| f.exists());
            parts.push(
                div()
                    .py_1()
                    .flex()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .w(px(120.))
                            .flex_none()
                            .text_color(look.text3)
                            .child(moment(line.at)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(line.failed, |d| d.text_color(look.error_text))
                            .child(line.said),
                    )
                    .when_some(there, |d, file| {
                        d.child(
                            Button::new(("action-file", i))
                                .small()
                                .ghost()
                                .label(t("export.show"))
                                .on_click(move |_, _, cx| cx.reveal_path(&file)),
                        )
                    })
                    .into_any_element(),
            );
        }
        self.framed_page(t("command.actions"), t("auto.help"), parts, cx)
            .into_any_element()
    }
}
