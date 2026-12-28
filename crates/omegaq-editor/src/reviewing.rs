// SPDX-License-Identifier: GPL-3.0-or-later
//! Review files: the page that makes them, and taking one that came back.

use std::path::Path;

use gpui_kit::{
    component::{
        Disableable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        radio::{Radio, RadioGroup},
    },
    *,
};
use omegaq_core::{
    formats::read_file,
    review::{self, Kind, Options},
};

use crate::{
    editor::Editor,
    texts::{t, tw},
};

/// So many numbers of segments are told.
const MOST: usize = 8;

/// Whether a file is a review file of OmegaQ.
pub fn is_review(path: &Path) -> bool {
    let end = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    matches!(end.as_deref(), Some("docx" | "xlsx" | "xlf" | "xliff"))
        && read_file(path).is_ok_and(|bytes| review::read(&bytes).is_ok())
}

/// What the page has chosen.
#[derive(Clone, Copy, Debug)]
pub struct Reviewing {
    /// 0: the open document, 1: only what the filter shows of it, 2: all documents.
    what: usize,
    options: Options,
}

impl Default for Reviewing {
    fn default() -> Self {
        Self {
            what: 0,
            options: Options {
                kind: Kind::Word,
                names: true,
                protect: true,
            },
        }
    }
}

impl Editor {
    pub fn review_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let now = self.reviewing;
        let radios =
            |id: &'static str, labels: Vec<String>, at: usize, set: fn(&mut Reviewing, usize)| {
                let this = this.clone();
                let radios = labels.into_iter().enumerate();
                RadioGroup::vertical(id)
                    .children(radios.map(|(i, l)| Radio::new((id, i)).label(l)))
                    .selected_index(Some(at))
                    .on_change(move |i, _, cx| {
                        let i = *i;
                        this.update(cx, |this, cx| {
                            set(&mut this.reviewing, i);
                            cx.notify();
                        })
                        .ok();
                    })
                    .into_any_element()
            };
        let check = |id: &'static str, on: bool, set: fn(&mut Reviewing, bool)| {
            let this = this.clone();
            Checkbox::new(id)
                .label(t(&format!("review.{id}")))
                .checked(on)
                .on_change(move |on, _, cx| {
                    let on = *on;
                    this.update(cx, |this, cx| {
                        set(&mut this.reviewing, on);
                        cx.notify();
                    })
                    .ok();
                })
        };
        let check = |id, on, set| {
            div()
                .py(px(2.))
                .child(check(id, on, set))
                .into_any_element()
        };
        let kind = Kind::ALL.iter().position(|k| *k == now.options.kind);
        let shown = self.open.as_ref().map_or(0, |o| o.work.len());
        let kinds = Kind::ALL.iter();
        let kinds: Vec<String> = kinds
            .map(|k| t(&format!("review.kind.{}", k.name())))
            .collect();
        let table = matches!(now.options.kind, Kind::Word | Kind::Excel);
        let mut parts = vec![
            self.heading(t("review.kind")).into_any_element(),
            radios("review-kind", kinds, kind.unwrap_or(0), |r, i| {
                r.options.kind = Kind::ALL.get(i).copied().unwrap_or_default();
            }),
            self.heading(t("review.what")).into_any_element(),
            radios(
                "review-what",
                vec![
                    self.in_this(),
                    tw("review.what.shown", &[&shown]),
                    t("fill.where.all"),
                ],
                now.what,
                |r, i| r.what = i,
            ),
        ];
        if table {
            parts.push(self.heading(t("review.table")).into_any_element());
            let boxes = [
                check("names", now.options.names, |r, on| r.options.names = on),
                check("protect", now.options.protect, |r, on| {
                    r.options.protect = on;
                }),
            ];
            parts.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(boxes)
                    .into_any_element(),
            );
        }
        parts.push(
            div()
                .pt_4()
                .flex()
                .child(
                    Button::new("review-now")
                        .primary()
                        .label(t("review.now"))
                        .disabled(now.what == 1 && shown == 0)
                        .on_click(cx.listener(|this, _, _, cx| this.make_review(cx))),
                )
                .into_any_element(),
        );
        self.framed_page(t("command.export_review"), t("review.help"), parts, cx)
            .into_any_element()
    }

    fn make_review(&mut self, cx: &mut Context<Self>) {
        let now = self.reviewing;
        let Some(o) = &self.open else {
            return;
        };
        let done = o.work.review(now.what == 2, now.what == 1, now.options);
        let Some(files) = self.tell(done, cx) else {
            return;
        };
        if let Some(first) = files.first() {
            let text = if files.len() == 1 {
                tw("review.made", &[&first.display()])
            } else {
                let folder = first.parent().unwrap_or(Path::new(""));
                tw("review.made.several", &[&files.len(), &folder.display()])
            };
            self.say_with_file(text, first, cx);
        }
    }

    pub fn ask_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        self.ask_files(
            t("review.open"),
            false,
            |this, files, window, cx| {
                if let Some(file) = files.first() {
                    this.take_review(file, window, cx);
                }
            },
            window,
            cx,
        );
    }

    /// Takes a review file, says what came of it and goes to the first segment that changed.
    pub fn take_review(&mut self, file: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let person = self.settings.person();
        let Some(o) = &mut self.open else {
            return;
        };
        let done = o.work.take_review(file, &person);
        let Some(taken) = self.tell(done, cx) else {
            return;
        };
        let row = taken
            .first
            .and_then(|id| self.open.as_mut()?.work.reveal(id));
        self.rows_changed(row, window, cx);
        let mut said = vec![tw("review.taken", &[&taken.changed, &taken.rows])];
        for (n, key) in [
            (taken.confirmed, "review.taken.confirmed"),
            (taken.comments, "review.taken.comments"),
            (taken.left, "review.taken.left"),
            (taken.missing, "review.taken.missing"),
        ] {
            if n > 0 {
                said.push(tw(key, &[&n]));
            }
        }
        if !taken.newer.is_empty() {
            let several = self
                .open
                .as_ref()
                .is_some_and(|o| o.work.documents().len() > 1);
            let numbers = taken.newer.iter().take(MOST);
            let numbers = numbers.map(|(d, n)| {
                if several {
                    format!("{d} {n}")
                } else {
                    n.to_string()
                }
            });
            let mut numbers = numbers.collect::<Vec<_>>().join(", ");
            if taken.newer.len() > MOST {
                numbers += ", …";
            }
            said.push(tw("review.taken.newer", &[&taken.newer.len(), &numbers]));
        }
        let text = said.join(" ");
        if taken.left + taken.missing + taken.newer.len() > 0 {
            self.say_bad(text, cx);
        } else {
            // several numbers to read, so it stays longer; the file is there to look into
            self.say_with_file(text, file, cx);
        }
        let step = self.open.as_ref().and_then(|o| o.work.step());
        if let Some(step) = step {
            self.confirmed_now(&taken.news, step, window, cx);
        }
    }
}
