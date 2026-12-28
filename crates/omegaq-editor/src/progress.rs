// SPDX-License-Identifier: GPL-3.0-or-later
//! The progress report: how far each document is and who has it, on a page and as a file to send.

use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Language,
    files::{file_name, write_whole},
    message,
    project::{
        Project,
        progress::{ProgressReport, Stage, Words},
    },
};

use crate::{
    editor::Editor,
    texts::{language, t, tw},
    tmlist::moment,
};

/// The width of a column of percents.
const PERCENT: f32 = 96.;
/// The core's own text: it is that of the saved page too.
const TITLE: &str = "progress.title";

fn day(ms: i64) -> String {
    moment(ms).split(' ').next().unwrap_or_default().to_owned()
}

fn name(of: &Language) -> String {
    language(of.code())
}

impl Editor {
    pub fn begin_progress(&mut self, cx: &mut Context<Self>) {
        let report = self.open.as_ref().map(|o| o.work.progress_report(&day));
        self.report = report.and_then(|r| self.tell(r, cx));
    }

    fn save_progress(&mut self, page: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(o), Some(report)) = (&self.open, &self.report) else {
            return;
        };
        let now = moment(Project::time());
        let contents = if page {
            let deadline = report.deadline.map(moment).unwrap_or_default();
            report.html(&now, &deadline, &name)
        } else {
            report.csv(&name)
        };
        let folder = o.work.path().parent().unwrap_or(Path::new("")).to_owned();
        let today = day(Project::time());
        let key = if page {
            "progress.file.page"
        } else {
            "progress.file.table"
        };
        let file = file_name(&tw(key, &[&o.work.name(), &today]));
        self.ask_new_file(
            &folder,
            &file,
            move |this, to: PathBuf, _, cx| {
                let done = write_whole(&to, contents.as_bytes());
                if this.tell(done, cx).is_some() {
                    this.say_with_file(tw("export.done", &[&to.display()]), &to, cx);
                }
            },
            window,
            cx,
        );
    }

    /// The words and the percents of a line, with their bars.
    fn progress_cells(&self, report: &ProgressReport, words: &Words) -> Vec<AnyElement> {
        let look = self.look;
        let mut out = vec![
            div()
                .w(px(70.))
                .flex_none()
                .text_right()
                .child(words.all.to_string())
                .into_any_element(),
        ];
        for percent in report.percents(words) {
            #[allow(clippy::cast_precision_loss)]
            let part = percent as f32 / 100.;
            out.push(
                div()
                    .w(px(PERCENT))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_end()
                    .child(format!("{percent}%"))
                    .child(
                        div()
                            .mt(px(2.))
                            .w(px(PERCENT - 26.))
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
                    .into_any_element(),
            );
        }
        out
    }

    pub fn progress_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let (Some(o), Some(report)) = (&self.open, &self.report) else {
            return div().into_any_element();
        };
        let look = self.look;
        let core = |key: &str| message::text(key, &[]);
        let mut out: Vec<AnyElement> = vec![
            div()
                .pt_3()
                .pb_2()
                .flex()
                .gap_2()
                .child(
                    Button::new("progress-page")
                        .primary()
                        .small()
                        .label(t("progress.save.page"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_progress(true, window, cx);
                        })),
                )
                .child(
                    Button::new("progress-table")
                        .small()
                        .label(t("progress.save.table"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_progress(false, window, cx);
                        })),
                )
                .into_any_element(),
        ];
        let row = || {
            div()
                .py(px(6.))
                .flex()
                .items_start()
                .gap_3()
                .border_b_1()
                .border_color(look.border)
        };
        for (of, words) in &report.totals {
            let percents = report
                .heads()
                .into_iter()
                .map(|h| div().w(px(PERCENT)).flex_none().text_right().child(h));
            out.push(self.heading(name(of)).into_any_element());
            out.push(
                row()
                    .text_size(px(11.))
                    .text_color(look.text3)
                    .child(div().flex_1().child(core("progress.document")))
                    .child(div().w(px(90.)).flex_none().child(core("progress.stage")))
                    .child(
                        div()
                            .w(px(70.))
                            .flex_none()
                            .text_right()
                            .child(core("progress.words")),
                    )
                    .children(percents)
                    .into_any_element(),
            );
            let lines = report.lines.iter().filter(|l| l.language == *of);
            let mut count = 0;
            for l in lines {
                count += 1;
                let done = l.stage == Stage::Done;
                out.push(
                    row()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(l.document.clone())
                                .when(!l.people.is_empty(), |d| {
                                    d.child(self.hint(l.people.join("; ")))
                                }),
                        )
                        .child(
                            div()
                                .w(px(90.))
                                .flex_none()
                                .when(done, |d| d.text_color(look.accent))
                                .child(core(l.stage.name())),
                        )
                        .children(self.progress_cells(report, &l.words))
                        .into_any_element(),
                );
            }
            if count > 1 {
                out.push(
                    row()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(div().flex_1().child(core("progress.total")))
                        .child(div().w(px(90.)).flex_none())
                        .children(self.progress_cells(report, words))
                        .into_any_element(),
                );
            }
        }
        let title = message::text(TITLE, &[o.work.name()]);
        self.framed_page(title, core("progress.note"), out, cx)
            .into_any_element()
    }
}
