// SPDX-License-Identifier: GPL-3.0-or-later
//! What was changed: the translations now, against the translator's last ones or those of a moment.

use std::path::Path;

use gpui_kit::{
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    *,
};
use omegaq_core::{
    files::{file_name, write_whole},
    project::{
        DocumentId, Project,
        compare::{Against, Comparison, Line},
    },
    tm::delta::Part,
    workflow::{Role, Step},
};

use crate::{
    editor::{Editor, Open},
    matches::shown,
    texts::{language, t, tw},
    tmlist::moment,
};

/// So many segments are shown first, and so many more each time.
const SHOWN: usize = 100;

/// Which documents a page is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Which {
    #[default]
    This,
    All,
}

impl Which {
    pub fn ids(self, o: &Open) -> Vec<DocumentId> {
        match (self, o.work.document()) {
            (Self::This, Some(d)) => vec![d.id],
            _ => o.work.documents().iter().map(|d| d.id).collect(),
        }
    }
}

pub struct ComparePage {
    which: Which,
    /// `None`: a moment.
    step: Option<Step>,
    at: Entity<InputState>,
    /// `None`: the moment is none.
    done: Option<Comparison>,
    shown: usize,
    _typed: Subscription,
}

/// "2026-12-27" or "2026-12-27 18:05", here.
pub fn when(text: &str) -> Option<i64> {
    let text = text.trim();
    let at: jiff::civil::DateTime = text.parse().ok().or_else(|| {
        let day: jiff::civil::Date = text.parse().ok()?;
        Some(day.at(0, 0, 0, 0))
    })?;
    let zoned = at.to_zoned_datetime(jiff::tz::TimeZone::system()).ok()?;
    Some(zoned.timestamp().as_millisecond())
}

impl Editor {
    pub fn begin_comparison(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.comparison.is_none() {
            let at = cx.new(|cx| InputState::new(window, cx).placeholder(t("compare.at")));
            let typed = cx.subscribe(&at, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.compare_again(cx);
                }
            });
            self.comparison = Some(ComparePage {
                which: Which::default(),
                step: Some(Step::Translator),
                at,
                done: None,
                shown: SHOWN,
                _typed: typed,
            });
        }
        self.compare_again(cx);
    }

    fn compare_again(&mut self, cx: &mut Context<Self>) {
        let (Some(o), Some(p)) = (&self.open, &self.comparison) else {
            return;
        };
        let against = match p.step {
            Some(step) => Some(Against::Step(step)),
            None => when(&p.at.read(cx).value()).map(Against::Moment),
        };
        let done = against.map(|a| o.work.compare(&p.which.ids(o), a));
        let done = done.and_then(|d| self.tell(d, cx));
        if let Some(p) = &mut self.comparison {
            p.done = done;
            p.shown = SHOWN;
        }
        cx.notify();
    }

    fn save_comparison(&mut self, page: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(p)) = (&self.open, &self.comparison) else {
            return;
        };
        let Some(done) = &p.done else {
            return;
        };
        let now = moment(Project::time());
        let contents = if page {
            let language = language(done.language.code());
            done.html(&format!(
                "{language} · {} · {now}",
                against_name(done.against)
            ))
        } else {
            done.csv()
        };
        let day = now.split(' ').next().unwrap_or_default();
        let key = if page {
            "compare.file.page"
        } else {
            "compare.file.table"
        };
        let name = file_name(&tw(key, &[&o.work.name(), &done.language, &day]));
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        self.ask_new_file(
            &folder,
            &name,
            move |this, to, _, cx| {
                let written = write_whole(&to, contents.as_bytes());
                if this.tell(written, cx).is_some() {
                    this.say_with_file(tw("export.done", &[&to.display()]), &to, cx);
                }
            },
            window,
            cx,
        );
    }

    /// The button that chooses the documents of a page.
    pub fn pick_documents(
        id: &'static str,
        now: Which,
        set: impl Fn(&mut Self, Which, &mut Context<Self>) + Copy + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Self::pick_one(
            (id, 0),
            t("which.documents"),
            now,
            [(Which::This, t("which.this")), (Which::All, t("which.all"))],
            set,
            cx,
        )
    }

    pub fn comparison_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let (Some(o), Some(p)) = (&self.open, &self.comparison) else {
            return div().into_any_element();
        };
        let look = self.look;
        let steps = [Step::Translator, Step::Reviewer1].map(Some);
        let choices = steps.into_iter().chain([None]).map(|s| (s, step_name(s)));
        let mut bar = div()
            .pt_3()
            .flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(Self::pick_documents(
                "compare-which",
                p.which,
                |this, which, cx| {
                    if let Some(p) = &mut this.comparison {
                        p.which = which;
                    }
                    this.compare_again(cx);
                },
                cx,
            ))
            .child(Self::pick_one(
                ("compare-step", 0),
                t("compare.with"),
                p.step,
                choices,
                |this, step, cx| {
                    if let Some(p) = &mut this.comparison {
                        p.step = step;
                    }
                    this.compare_again(cx);
                },
                cx,
            ));
        if p.step.is_none() {
            let input = Input::new(&p.at).small().aria_label(t("compare.at"));
            bar = bar.child(div().w(px(160.)).child(input));
        }
        if p.done.as_ref().is_some_and(|d| !d.lines.is_empty()) {
            bar = bar
                .child(div().flex_1())
                .child(
                    Button::new("compare-page")
                        .primary()
                        .small()
                        .label(t("progress.save.page"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_comparison(true, window, cx);
                        })),
                )
                .child(
                    Button::new("compare-table")
                        .small()
                        .label(t("progress.save.table"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_comparison(false, window, cx);
                        })),
                );
        }
        let mut out: Vec<AnyElement> = vec![bar.into_any_element()];
        if let Some(done) = &p.done {
            let said = done.summary().into_iter().enumerate().map(|(i, line)| {
                let colour = if i == 0 { look.text } else { look.text2 };
                div().text_color(colour).child(line)
            });
            out.push(div().py_3().children(said).into_any_element());
            for (i, line) in done.lines.iter().take(p.shown).enumerate() {
                out.push(self.changed_line(done, i, line, cx));
            }
            let more = done.lines.len().saturating_sub(p.shown);
            if more > 0 {
                let button = Button::new("compare-more")
                    .small()
                    .label(tw("list.more", &[&more]))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(p) = &mut this.comparison {
                            p.shown += SHOWN;
                        }
                        cx.notify();
                    }));
                out.push(div().pt_3().flex().child(button).into_any_element());
            }
        } else {
            let hint = div().py_3().text_color(look.text3).child(t("compare.when"));
            out.push(hint.into_any_element());
        }
        let title = tw("compare.page", &[&language(o.work.language().code())]);
        self.framed_page(title, t("compare.help"), out, cx)
            .into_any_element()
    }

    fn changed_line(
        &self,
        done: &Comparison,
        i: usize,
        line: &Line,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (look, show) = (self.look, self.settings.show());
        let (document, segment) = (line.document, line.segment);
        let name = done.documents.iter().find(|(d, _)| *d == document);
        let name = name.map_or("", |(_, n)| n);
        let place = tw("two.place", &[&name, &line.number]);
        let who = tw(
            "compare.line",
            &[&line.after_by, &moment(line.after_at), &line.percent],
        );
        let pieces = line.pieces.iter().map(|(p, t)| (*p, t));
        div()
            .py_2()
            .border_b_1()
            .border_color(look.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .text_size(px(11.))
                    .text_color(look.text3)
                    .child(place)
                    .child(div().flex_1().child(who))
                    .child(
                        Button::new(("compare-go", i))
                            .small()
                            .ghost()
                            .label(t("two.go"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.go_from_page(document, segment, window, cx);
                            })),
                    ),
            )
            .child(div().text_color(look.text2).child(shown(
                [(Part::Same, &line.source)],
                show,
                look,
            )))
            .child(div().child(shown(pieces, show, look)))
            .into_any_element()
    }

    /// Leaves the page for a segment.
    pub fn go_from_page(
        &mut self,
        document: DocumentId,
        segment: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let o = self.open.as_ref();
        let at = o.and_then(|o| o.work.documents().iter().position(|d| d.id == document));
        if let Some(at) = at {
            self.leave_page(window, cx);
            self.go_to_segment(at, segment, window, cx);
        }
    }
}

fn step_name(step: Option<Step>) -> String {
    match step {
        Some(step) => tw("compare.step", &[&Editor::role_name(Role::Works(step))]),
        None => t("compare.moment"),
    }
}

fn against_name(against: Against) -> String {
    match against {
        Against::Step(step) => step_name(Some(step)),
        Against::Moment(at) => tw("compare.since", &[&moment(at)]),
    }
}

#[cfg(test)]
mod tests {
    use super::when;

    #[test]
    fn moments_are_read() {
        let hour = 3_600_000;
        let day = when("2026-12-27").unwrap();
        assert_eq!(when(" 2026-12-27 02:30 "), Some(day + 2 * hour + hour / 2));
        assert_eq!(when("yesterday"), None);
        assert_eq!(when("2026-13-01"), None);
    }
}
