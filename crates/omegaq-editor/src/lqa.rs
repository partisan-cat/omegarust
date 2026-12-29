// SPDX-License-Identifier: GPL-3.0-or-later
//! LQA: the pane where errors are recorded and answered, and the page with all of them, the score, and how LQA works in
//! the project.

use gpui_kit::{
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputState, Textarea, TextareaState},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Text, message,
    project::{
        SegmentId, Severity,
        lqa::{Answer, Category, Found, Lqa, LqaError, Placed, Score, State, Who},
    },
    tm::delta::{Part, difference},
    wire::Deed,
};

use crate::{
    comparison::Which,
    editor::{Editor, Page},
    layout::Pane,
    look::Look,
    matches::shown,
    side::time,
    texts::{language, t, tw},
    there::{noted, verdict},
};

const SHOWN: usize = 100;

/// An error that is being filled in, or changed.
pub struct LqaForm {
    segment: SegmentId,
    /// Its number, as somebody may go to another segment meanwhile.
    number: usize,
    /// The one that is changed.
    error: Option<i64>,
    /// The place in the list of the project.
    category: usize,
    severity: Severity,
    note: Entity<InputState>,
    text: Entity<TextareaState>,
    /// What the text was at first, to tell whether somebody corrected it.
    was: Text,
}

/// Which errors the page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Show {
    #[default]
    All,
    Only(State),
}

/// The fields for how LQA works.
struct SetUp {
    categories: Vec<(Entity<InputState>, Entity<InputState>)>,
    points: [Entity<InputState>; 4],
    pass: Entity<InputState>,
}

#[derive(Default)]
pub struct LqaPage {
    which: Which,
    show: Show,
    score: Score,
    errors: Vec<Placed>,
    shown: usize,
    /// Of the error that is being rejected: why.
    rejecting: Option<(i64, Entity<InputState>)>,
    /// Remove was pressed once.
    sure: Option<i64>,
    set_up: Option<SetUp>,
}

fn severity_name(severity: Severity) -> String {
    message::text(severity.key(), &[])
}

fn severity_colour(severity: Severity, look: Look) -> Rgba {
    match severity {
        Severity::Neutral => look.text2,
        Severity::Minor => look.warning,
        Severity::Major | Severity::Critical => look.error_text,
    }
}

/// "0,5" and "0.5" as a number that is not below 0.
fn number(text: &str) -> Option<f64> {
    let n: f64 = text.trim().replace(',', ".").parse().ok()?;
    (n.is_finite() && n >= 0.0).then_some(n)
}

/// A score as "98.4%", rounded down so that one that has not passed never looks as if it had.
fn percent(score: f64) -> String {
    format!("{}%", (score * 1000.0 + 1e-6).floor() / 10.0)
}

impl Editor {
    // ------------------------------------------------------------------ recording

    /// Opens the form for a new error about the open segment, or to change one of it.
    pub fn begin_lqa_error(
        &mut self,
        error: Option<&LqaError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_typed(cx);
        let Some(o) = &self.open else {
            return;
        };
        let (lqa, role) = (o.work.lqa(), o.work.role);
        if !lqa.may_record(role) {
            let why = omegaq_core::Error::new("lqa.not_you", &[]);
            return self.say_bad(why.to_string(), cx);
        }
        let Some(s) = o.work.get(o.active) else {
            return;
        };
        let was = s.target().cloned().unwrap_or_default();
        let place = |name: &str| lqa.categories.iter().position(|c| c.name == name);
        let (category, severity, said, text) = match error {
            Some(e) => (
                place(&e.category).unwrap_or(0),
                e.severity,
                e.note.clone(),
                e.proposal.clone().unwrap_or_else(|| was.clone()),
            ),
            None => {
                // the same kind as the last time
                let last = self.lqa_form.as_ref().map(|f| (f.category, f.severity));
                let (category, severity) = last.unwrap_or((0, Severity::Minor));
                (category, severity, String::new(), was.clone())
            }
        };
        let (segment, number) = (s.id, o.work.number(o.active));
        let note = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("lqa.note"))
                .default_value(said)
        });
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .default_value(text.spelled())
        });
        note.update(cx, |s, cx| s.focus(window, cx));
        self.lqa_form = Some(LqaForm {
            segment,
            number,
            error: error.map(|e| e.id),
            category,
            severity,
            note,
            text,
            was,
        });
        self.settings.side = true;
        self.show_found_pane(Some(Pane::Lqa), cx);
        cx.notify();
    }

    /// Whether the keys go into the form.
    pub fn in_lqa_form(&self, window: &Window, cx: &App) -> bool {
        self.lqa_form.as_ref().is_some_and(|f| {
            f.note.read(cx).focus_handle(cx).is_focused(window)
                || f.text.read(cx).focus_handle(cx).is_focused(window)
        })
    }

    pub fn record_lqa(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let copy = self.is_copy();
        let (Some(o), Some(f)) = (&mut self.open, &self.lqa_form) else {
            return;
        };
        let mut known = o.work.source_of(f.segment).unwrap_or_default();
        known.push_text(&f.was);
        let text = Text::from_spelled(&f.text.read(cx).value(), &known);
        let category = o.work.lqa().categories.get(f.category);
        let found = Found {
            category: category.map(|c| c.name.clone()).unwrap_or_default(),
            severity: f.severity,
            note: f.note.read(cx).value().to_string(),
            proposal: (text != f.was).then_some(text),
        };
        let put = found.proposal.is_some() && o.work.role.step().is_none() && o.work.lqa().corrects;
        let (segment, error) = (f.segment, f.error);
        if copy {
            let noted = noted(&found);
            let then =
                move |this: &mut Self, _: &_, window: &mut Window, cx: &mut Context<Self>| {
                    this.lqa_recorded(put, window, cx);
                };
            return self.do_there(
                vec![(segment, Deed::Record { error, noted })],
                then,
                window,
                cx,
            );
        }
        let done = o.work.record_lqa(segment, error, &found);
        if self.tell(done, cx).is_some() {
            self.lqa_recorded(put, window, cx);
        }
    }

    fn lqa_recorded(&mut self, put: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.lqa_form = None;
        self.lqa_changed(window, cx);
        self.say(
            t(if put {
                "lqa.recorded.put"
            } else {
                "lqa.recorded"
            }),
            cx,
        );
    }

    /// Shows the errors, the texts and the score again.
    fn lqa_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.page;
        if let Some(o) = &self.open {
            let row = o.active;
            self.rows_changed(Some(row), window, cx);
        }
        if page != Page::Grid {
            self.page = page;
            self.focus.focus(window, cx);
            self.count_lqa(cx);
        }
        cx.notify();
    }

    fn answer_lqa(
        &mut self,
        error: &LqaError,
        answer: Answer<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_typed(cx);
        let accepted = answer == Answer::Accept;
        if self.is_copy() {
            let (verdict, why) = verdict(answer);
            let deed = Deed::Answer {
                error: error.id,
                verdict,
                why,
            };
            let then =
                move |this: &mut Self, _: &_, window: &mut Window, cx: &mut Context<Self>| {
                    this.lqa_answered(accepted, window, cx);
                };
            return self.do_there(vec![(error.segment, deed)], then, window, cx);
        }
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.answer_lqa(error.segment, error.id, answer);
        if self.tell(done, cx).is_some() {
            self.lqa_answered(accepted, window, cx);
        }
    }

    fn lqa_answered(&mut self, accepted: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.lqa_page.rejecting = None;
        self.lqa_changed(window, cx);
        if accepted {
            self.say(t("lqa.accepted"), cx);
        }
    }

    fn remove_lqa(&mut self, error: &LqaError, window: &mut Window, cx: &mut Context<Self>) {
        if self.lqa_page.sure != Some(error.id) {
            self.lqa_page.sure = Some(error.id);
            return cx.notify();
        }
        self.lqa_page.sure = None;
        self.save_typed(cx);
        if self.is_copy() {
            let deed = Deed::Unrecord { error: error.id };
            let then = |this: &mut Self, _: &_, window: &mut Window, cx: &mut Context<Self>| {
                this.lqa_changed(window, cx);
            };
            return self.do_there(vec![(error.segment, deed)], then, window, cx);
        }
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.remove_lqa(error.segment, error.id);
        if self.tell(done, cx).is_some() {
            self.lqa_changed(window, cx);
        }
    }

    // ------------------------------------------------------------------ the pane

    /// The mark beside the number of a segment with open errors.
    pub fn lqa_mark(&self, segment: SegmentId) -> Option<AnyElement> {
        let n = *self.open.as_ref()?.work.lqa_open().get(&segment)?;
        let tip = tw("lqa.mark", &[&n]);
        Some(
            div()
                .id("lqa")
                .child(
                    Icon::empty()
                        .path("icons/flag.svg")
                        .size(px(12.))
                        .text_color(self.look.error),
                )
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .into_any_element(),
        )
    }

    pub fn lqa_here(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let Some(o) = &self.open else {
            return Vec::new();
        };
        let mut out: Vec<AnyElement> = Vec::new();
        // first, so that it is in sight
        if let Some(form) = &self.lqa_form {
            out.push(self.lqa_fields(form, cx));
        }
        let now = o.work.get(o.active).and_then(|s| s.target());
        for (i, error) in o.lqa.iter().enumerate() {
            out.push(
                div()
                    .py_1()
                    .border_b_1()
                    .border_color(look.border)
                    .child(self.lqa_error(i, error, now, true, cx))
                    .into_any_element(),
            );
        }
        if self.lqa_form.is_none() {
            if o.lqa.is_empty() {
                out.push(self.hint(t("lqa.none")).into_any_element());
            }
            if o.work.lqa().may_record(o.work.role) {
                let button =
                    Button::new("lqa-add")
                        .small()
                        .label(t("lqa.add"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.begin_lqa_error(None, window, cx);
                        }));
                out.push(div().pt_1().flex().child(button).into_any_element());
            }
        }
        out
    }

    fn lqa_fields(&self, form: &LqaForm, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let Some(o) = &self.open else {
            return div().into_any_element();
        };
        let elsewhere = o.work.get(o.active).is_none_or(|s| s.id != form.segment);
        let categories = o.work.lqa().categories.iter().enumerate();
        let categories: Vec<(usize, String)> =
            categories.map(|(i, c)| (i, c.name.clone())).collect();
        let set = |this: &mut Self, change: &dyn Fn(&mut LqaForm)| {
            if let Some(f) = &mut this.lqa_form {
                change(f);
            }
        };
        let at_once = o.work.lqa().corrects && o.work.role.step().is_none();
        let head = |name: String| {
            div()
                .pt_1()
                .text_size(px(11.))
                .text_color(look.text2)
                .child(name)
        };
        div()
            .mt_1()
            .p_2()
            .rounded(px(4.))
            .bg(look.raised)
            .flex()
            .flex_col()
            .gap_1()
            .when(elsewhere, |d| {
                d.child(
                    div()
                        .text_color(look.accent)
                        .child(tw("lqa.segment", &[&form.number])),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .child(Self::pick_one(
                        ("lqa-category", 0),
                        t("lqa.category"),
                        form.category,
                        categories,
                        move |this, i, _| set(this, &|f| f.category = i),
                        cx,
                    ))
                    .child(Self::pick_one(
                        ("lqa-severity", 0),
                        t("lqa.severity"),
                        form.severity,
                        Severity::ALL.map(|s| (s, severity_name(s))),
                        move |this, s, _| set(this, &|f| f.severity = s),
                        cx,
                    )),
            )
            .child(Input::new(&form.note).small().aria_label(t("lqa.note")))
            .child(head(t("lqa.text")))
            .child(Textarea::new(&form.text).aria_label(t("lqa.text")))
            .when(at_once, |d| d.child(self.hint(t("lqa.text.at_once"))))
            .child(
                div()
                    .pt_1()
                    .flex()
                    .gap_1()
                    .child(
                        Button::new("lqa-record")
                            .small()
                            .primary()
                            .label(t(if form.error.is_some() {
                                "lqa.save"
                            } else {
                                "lqa.record"
                            }))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.record_lqa(window, cx);
                            })),
                    )
                    .child(
                        Button::new("lqa-cancel")
                            .small()
                            .ghost()
                            .label(t("lqa.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.lqa_form = None;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    /// An error with its buttons, in the pane or on the page.
    fn lqa_error(
        &self,
        i: usize,
        error: &LqaError,
        now: Option<&Text>,
        in_pane: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (look, show) = (self.look, self.settings.show());
        let Some(o) = &self.open else {
            return div().into_any_element();
        };
        let (lqa, role) = (o.work.lqa(), o.work.role);
        let (records, answers) = (lqa.may_record(role), lqa.may_answer(role));
        // on a server, only a manager changes what somebody else has recorded
        let own = || error.by == self.person_here();
        let records = records && self.link.as_ref().is_none_or(|l| l.manager || own());
        let open = error.state == State::Open;
        let state = message::text(error.state.key(), &[]);
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(severity_colour(error.severity, look))
                    .child(severity_name(error.severity)),
            )
            .child(div().text_color(look.text).child(error.category.clone()))
            .child(self.hint(tw("lqa.by", &[&error.by, &time(error.at)])));
        // what the correction changes now; once it is answered, what it was about
        let was = now.filter(|_| open).or(error.before.as_ref());
        let was = was.cloned().unwrap_or_default();
        let proposal = error.proposal.as_ref().map(|new| {
            let changed = difference(new, &was);
            let pieces: Vec<(Part, Text)> = changed.pieces;
            div()
                .pl_2()
                .border_l_2()
                .border_color(look.accent)
                .child(shown(pieces.iter().map(|(p, t)| (*p, t)), show, look))
        });
        let button = |id: &'static str, key: &str| Button::new((id, i)).xsmall().label(t(key));
        let own = |what: fn(&mut Self, &LqaError, &mut Window, &mut Context<Self>)| {
            let error = error.clone();
            cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                what(this, &error, window, cx);
            })
        };
        let rejecting = self
            .lqa_page
            .rejecting
            .as_ref()
            .filter(|(id, _)| *id == error.id);
        let accept = (open && answers && error.proposal.is_some()).then(|| {
            button("lqa-accept", "lqa.accept")
                .primary()
                .on_click(own(|this, e, window, cx| {
                    this.answer_lqa(e, Answer::Accept, window, cx)
                }))
        });
        let corrected = (open && answers).then(|| {
            button("lqa-corrected", "lqa.corrected").on_click(own(|this, e, window, cx| {
                this.answer_lqa(e, Answer::Corrected, window, cx);
            }))
        });
        let reject = (open && answers && rejecting.is_none()).then(|| {
            button("lqa-reject", "lqa.reject").on_click(own(|this, e, window, cx| {
                let why = cx.new(|cx| InputState::new(window, cx).placeholder(t("lqa.reject.why")));
                why.update(cx, |s, cx| s.focus(window, cx));
                this.lqa_page.rejecting = Some((e.id, why));
                cx.notify();
            }))
        });
        let again = (!open && (answers || records)).then(|| {
            button("lqa-open", "lqa.open")
                .ghost()
                .on_click(own(|this, e, window, cx| {
                    this.answer_lqa(e, Answer::Open, window, cx);
                }))
        });
        let change = (open && records && in_pane && self.lqa_form.is_none()).then(|| {
            button("lqa-change", "lqa.change")
                .ghost()
                .on_click(own(|this, e, window, cx| {
                    this.begin_lqa_error(Some(e), window, cx);
                }))
        });
        let sure = self.lqa_page.sure == Some(error.id);
        let remove = records.then(|| {
            button(
                "lqa-remove",
                if sure {
                    "lqa.remove.sure"
                } else {
                    "lqa.remove"
                },
            )
            .map(|b| if sure { b.danger() } else { b.ghost() })
            .on_click(own(Self::remove_lqa))
        });
        let reason = rejecting.map(|(_, why)| {
            let error = error.clone();
            let state = why.clone();
            div()
                .pt_1()
                .flex()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(why).small().aria_label(t("lqa.reject.why"))),
                )
                .child(
                    Button::new(("lqa-reject-now", i))
                        .small()
                        .label(t("lqa.reject.now"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let why = state.read(cx).value().to_string();
                            this.answer_lqa(&error, Answer::Reject(&why), window, cx);
                        })),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(head)
            .when(!error.note.is_empty(), |d| {
                d.child(div().text_color(look.text).child(error.note.clone()))
            })
            .children(proposal)
            .when(!open, |d| {
                let when = time(error.answered_at);
                let said = tw("lqa.answered", &[&state, &error.answered_by, &when]);
                d.child(
                    div()
                        .text_color(look.text2)
                        .child(if error.answer.is_empty() {
                            said
                        } else {
                            format!("{said}: {}", error.answer)
                        }),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(accept)
                    .children(corrected)
                    .children(reject)
                    .children(again)
                    .children(change)
                    .children(remove),
            )
            .children(reason)
            .into_any_element()
    }

    // ------------------------------------------------------------------ the page

    pub fn begin_lqa(&mut self, cx: &mut Context<Self>) {
        self.lqa_page.set_up = None;
        self.lqa_page.sure = None;
        self.count_lqa(cx);
    }

    fn count_lqa(&mut self, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let done = o.work.lqa_score(&self.lqa_page.which.ids(o));
        if let Some((score, errors)) = self.tell(done, cx) {
            (self.lqa_page.score, self.lqa_page.errors) = (score, errors);
            self.lqa_page.shown = self.lqa_page.shown.max(SHOWN);
        }
        cx.notify();
    }

    fn change_lqa(&mut self, change: impl FnOnce(&mut Lqa), cx: &mut Context<Self>) {
        self.save_typed(cx);
        let Some(o) = &mut self.open else {
            return;
        };
        let mut lqa = o.work.lqa().clone();
        change(&mut lqa);
        let done = o.work.set_lqa(&lqa);
        self.tell(done, cx);
        self.count_lqa(cx);
    }

    pub fn let_lqa_correct(&mut self, on: bool, cx: &mut Context<Self>) {
        self.change_lqa(|lqa| lqa.corrects = on, cx);
    }

    fn begin_lqa_set_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else {
            return;
        };
        let lqa = o.work.lqa().clone();
        let mut boxed = |text: String| cx.new(|cx| InputState::new(window, cx).default_value(text));
        self.lqa_page.set_up = Some(SetUp {
            categories: lqa
                .categories
                .iter()
                .map(|c| (boxed(c.name.clone()), boxed(c.weight.to_string())))
                .collect(),
            points: lqa.points.map(|p| boxed(p.to_string())),
            pass: boxed(((lqa.pass * 10_000.0).round() / 100.0).to_string()),
        });
        cx.notify();
    }

    /// Takes over what is in the fields. `false` when something in them is wrong: they stay open then.
    pub fn keep_lqa_set_up(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(set_up) = &self.lqa_page.set_up else {
            return true;
        };
        let read = |s: &Entity<InputState>| s.read(cx).value().trim().to_owned();
        let of = |s: &Entity<InputState>| number(&read(s)).ok_or_else(|| read(s));
        let categories: Result<Vec<Category>, String> = set_up
            .categories
            .iter()
            .filter(|(name, _)| !read(name).is_empty())
            .map(|(name, weight)| {
                Ok(Category {
                    name: read(name),
                    weight: of(weight)?,
                })
            })
            .collect();
        let points = set_up.points.each_ref().map(of);
        let pass = of(&set_up.pass).and_then(|p| {
            if p <= 100.0 {
                Ok(p / 100.0)
            } else {
                Err(read(&set_up.pass))
            }
        });
        let all = (|| {
            let [a, b, c, d] = points;
            Ok::<_, String>((categories?, [a?, b?, c?, d?], pass?))
        })();
        let (categories, points, pass) = match all {
            Ok(all) => all,
            Err(wrong) => {
                self.say_bad(tw("lqa.wrong_number", &[&wrong]), cx);
                return false;
            }
        };
        if categories.is_empty() {
            self.say_bad(t("lqa.no_category"), cx);
            return false;
        }
        self.lqa_page.set_up = None;
        self.change_lqa(
            |lqa| (lqa.categories, lqa.points, lqa.pass) = (categories, points, pass),
            cx,
        );
        true
    }

    pub fn lqa_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(o) = &self.open else {
            return div().into_any_element();
        };
        let look = self.look;
        let p = &self.lqa_page;
        let mut out: Vec<AnyElement> = Vec::new();
        let states = [
            (Show::All, "lqa.show.all"),
            (Show::Only(State::Open), "lqa.show.open"),
            (Show::Only(State::Corrected), "lqa.show.corrected"),
            (Show::Only(State::Rejected), "lqa.show.rejected"),
        ];
        out.push(
            div()
                .pt_3()
                .flex()
                .gap_2()
                .child(Self::pick_documents(
                    "lqa-which",
                    p.which,
                    |this, which, cx| {
                        this.lqa_page.which = which;
                        this.count_lqa(cx);
                    },
                    cx,
                ))
                .child(Self::pick_one(
                    ("lqa-show", 0),
                    t("lqa.show"),
                    p.show,
                    states.map(|(s, key)| (s, t(key))),
                    |this, show, _| this.lqa_page.show = show,
                    cx,
                ))
                .child(div().flex_1())
                .when(p.set_up.is_none(), |d| {
                    d.child(
                        Button::new("lqa-set-up")
                            .small()
                            .label(t("lqa.set_up.show"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.begin_lqa_set_up(window, cx);
                            })),
                    )
                })
                .child(
                    Button::new("lqa-report")
                        .small()
                        .label(t("lqa.report"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_lqa_report(this.lqa_page.which, window, cx);
                        })),
                )
                .child(
                    Button::new("lqa-corrections")
                        .small()
                        .label(t("ribbon.corrections"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if this.keep_lqa_set_up(cx) {
                                this.enter_page(Page::Corrections, window, cx);
                            }
                        })),
                )
                .into_any_element(),
        );
        if let Some(set_up) = &p.set_up {
            out.push(self.heading(t("lqa.set_up")).into_any_element());
            out.extend(self.lqa_set_up(o.work.lqa(), set_up, cx));
        }
        out.push(self.lqa_score(&p.score, o.work.lqa()));
        let errors = p.errors.iter().enumerate();
        let errors: Vec<(usize, &Placed)> = errors
            .filter(|(_, e)| p.show == Show::All || p.show == Show::Only(e.error.state))
            .collect();
        if errors.is_empty() {
            let none = div().py_2().text_color(look.text3).child(t("lqa.empty"));
            out.push(none.into_any_element());
        }
        for &(i, placed) in errors.iter().take(p.shown) {
            out.push(self.placed_error(i, placed, cx));
        }
        let more = errors.len().saturating_sub(p.shown);
        if more > 0 {
            let button = Button::new("lqa-more")
                .small()
                .label(tw("list.more", &[&more]))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.lqa_page.shown += SHOWN;
                    cx.notify();
                }));
            out.push(div().pt_3().flex().child(button).into_any_element());
        }
        let title = tw("lqa.title", &[&language(o.work.language().code())]);
        self.framed_page(title, t("lqa.help"), out, cx)
            .into_any_element()
    }

    fn placed_error(&self, i: usize, placed: &Placed, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let documents = self.open.as_ref().map(|o| o.work.documents());
        let mut all = documents.unwrap_or_default().iter();
        let name = all.find(|d| d.id == placed.document);
        let name = name.map_or("", |d| d.name.as_str());
        let (document, segment) = (placed.document, placed.error.segment);
        div()
            .py_2()
            .border_b_1()
            .border_color(look.border)
            .flex()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.hint(tw("two.place", &[&name, &placed.number])))
                    .child(self.lqa_error(i, &placed.error, placed.now.as_ref(), false, cx)),
            )
            .child(
                Button::new(("lqa-go", i))
                    .small()
                    .ghost()
                    .label(t("two.go"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go_from_page(document, segment, window, cx);
                    })),
            )
            .into_any_element()
    }

    fn lqa_score(&self, score: &Score, lqa: &Lqa) -> AnyElement {
        let look = self.look;
        let (key, colour) = if score.passed {
            ("lqa.score.passed", look.success)
        } else {
            ("lqa.score.failed", look.error_text)
        };
        let points = (score.points * 100.0).round() / 100.0;
        let about = tw(
            "lqa.score.about",
            &[
                &points,
                &score.words,
                &score.errors,
                &score.open,
                &score.rejected,
            ],
        );
        let kinds = score.kinds.iter().map(|(name, counts)| {
            let some = Severity::ALL.iter().zip(counts).filter(|(_, n)| **n > 0);
            let some: Vec<String> = some
                .map(|(s, n)| format!("{n} {}", severity_name(*s).to_lowercase()))
                .collect();
            div()
                .flex()
                .gap_2()
                .child(div().w(px(150.)).flex_none().child(name.clone()))
                .child(div().text_color(look.text2).child(some.join(", ")))
        });
        div()
            .my_3()
            .p_3()
            .rounded(px(6.))
            .bg(look.panel)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(24.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(percent(score.score)),
                    )
                    .child(
                        div()
                            .text_color(colour)
                            .child(tw(key, &[&percent(lqa.pass)])),
                    ),
            )
            .child(div().pb_2().text_color(look.text2).child(about))
            .children(kinds)
            .into_any_element()
    }

    fn lqa_set_up(&self, lqa: &Lqa, set_up: &SetUp, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let mut out: Vec<AnyElement> = vec![
            Checkbox::new("lqa-may-correct")
                .label(t("roles.lqa"))
                .checked(lqa.corrects)
                .on_change(cx.listener(|this, on: &bool, _, cx| this.let_lqa_correct(*on, cx)))
                .into_any_element(),
            self.hint(t("roles.lqa.help")).pb_2().into_any_element(),
        ];
        let line = |label: String, field: AnyElement| {
            div()
                .py_1()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(300.))
                        .flex_none()
                        .text_color(look.text2)
                        .child(label),
                )
                .child(field)
                .into_any_element()
        };
        let who = [
            (Who::Everyone, "lqa.who.everyone"),
            (Who::Reviewers, "lqa.who.reviewers"),
            (Who::Lqa, "lqa.who.lqa"),
        ];
        out.push(line(
            t("lqa.who"),
            Self::pick_one(
                ("lqa-who", 0),
                t("lqa.who"),
                lqa.who,
                who.map(|(w, key)| (w, t(key))),
                |this, who, cx| this.change_lqa(|lqa| lqa.who = who, cx),
                cx,
            ),
        ));
        let small = |state: &Entity<InputState>, label: String| {
            div()
                .w(px(70.))
                .child(Input::new(state).small().aria_label(label))
        };
        out.push(
            div()
                .pt_2()
                .text_color(look.text2)
                .child(t("lqa.categories"))
                .into_any_element(),
        );
        for (i, (name, weight)) in set_up.categories.iter().enumerate() {
            let called = name.read(cx).value().to_string();
            out.push(
                div()
                    .py(px(2.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div().w(px(220.)).child(
                            Input::new(name)
                                .small()
                                .aria_label(t("lqa.categories.name")),
                        ),
                    )
                    .child(small(weight, tw("lqa.categories.weight", &[&called])))
                    .child(
                        Button::new(("lqa-category-remove", i))
                            .small()
                            .ghost()
                            .label(t("lqa.remove"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(s) = &mut this.lqa_page.set_up {
                                    s.categories.remove(i);
                                }
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        let add = Button::new("lqa-category-add")
            .small()
            .label(t("lqa.categories.add"))
            .on_click(cx.listener(|this, _, window, cx| {
                let name = cx.new(|cx| InputState::new(window, cx));
                let weight = cx.new(|cx| InputState::new(window, cx).default_value("1"));
                name.update(cx, |s, cx| s.focus(window, cx));
                if let Some(s) = &mut this.lqa_page.set_up {
                    s.categories.push((name, weight));
                }
                cx.notify();
            }));
        out.push(div().py_1().flex().child(add).into_any_element());
        let points = Severity::ALL.iter().zip(&set_up.points).map(|(s, state)| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().text_color(look.text2).child(severity_name(*s)))
                .child(small(state, severity_name(*s)))
        });
        out.push(line(
            t("lqa.points"),
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .children(points)
                .into_any_element(),
        ));
        out.push(line(
            t("lqa.pass"),
            small(&set_up.pass, t("lqa.pass")).into_any_element(),
        ));
        let done = Button::new("lqa-set-up-done")
            .small()
            .primary()
            .label(t("lqa.set_up.hide"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.keep_lqa_set_up(cx);
                cx.notify();
            }));
        out.push(div().pt_2().flex().child(done).into_any_element());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{number, percent};

    #[test]
    fn numbers_and_scores() {
        assert_eq!(number(" 0,5 "), Some(0.5));
        assert_eq!(
            (number("-1"), number("x"), number("inf")),
            (None, None, None)
        );
        assert_eq!(percent(0.9799), "97.9%");
        assert_eq!((percent(0.98), percent(1.0)), ("98%".into(), "100%".into()));
    }
}
