// SPDX-License-Identifier: GPL-3.0-or-later
//! The pane beside the grid: all that is known about the open segment.

use gpui_kit::{
    component::{Sizable as _, input::Input},
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{formats::NoteKind, tm::delta::Part};

use crate::{
    editor::Editor,
    matches::shown,
    texts::{t, tw},
};

/// How many lines of the history are shown.
const HISTORY: usize = 30;

impl Editor {
    pub fn side_pane(&self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = self.look;
        let title = |text: String| {
            div()
                .pt_3()
                .pb_1()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(look.text2)
                .child(text)
        };
        let show = self.settings.show();
        let seen = |text: &omegaq_core::Text| shown([(Part::Same, text)], show, look);
        let pair = |name: String, value: StyledText| {
            div()
                .py_1()
                .border_b_1()
                .border_color(look.border)
                .child(div().text_size(px(11.)).text_color(look.text2).child(name))
                .child(div().text_color(look.text).child(value))
        };
        let offers = self.offers(cx);
        let terms = self.terms_found(cx);
        let findings = self.findings_here(cx);
        let mut about: Vec<AnyElement> = Vec::new();
        let mut comments: Vec<AnyElement> = Vec::new();
        let mut history: Vec<AnyElement> = Vec::new();
        if let Some(o) = &self.open
            && let Some(s) = o.work.get(o.active)
        {
            let mut add = |name: &str, value: String| {
                about.push(pair(t(name), StyledText::new(value)).into_any_element());
            };
            if s.header {
                add("side.header", t("side.header.help"));
            } else if !s.name.is_empty() {
                add("side.name", s.name.clone());
            }
            if !s.context.is_empty() {
                add("side.context", s.context.clone());
            }
            if let Some(form) = s.form {
                add("side.form", tw("side.form.number", &[&(form + 1)]));
            }
            if let Some(limit) = s.max_length {
                add("side.limit", tw("side.limit.number", &[&limit]));
            }
            if let Some(style) = &s.room.style {
                add("side.style", style.clone());
            }
            if let Some(width) = s.room.width {
                add("side.width", tw("side.width.number", &[&width]));
            }
            for note in s.notes.iter() {
                let name = match note.kind {
                    NoteKind::Developer => "side.note.developer",
                    NoteKind::Translator => "side.note.translator",
                    NoteKind::Reference => "side.note.reference",
                    NoteKind::Plural => "side.note.plural",
                };
                add(name, note.text.clone());
            }
            if let Some(previous) = &s.previous {
                add("side.previous", previous.clone());
            }
            if let Some(text) = &o.from_file {
                about.push(
                    pair(t("side.from_file"), seen(text))
                        .child(
                            div()
                                .id("use-from-file")
                                .role(gpui_kit::Role::Button)
                                .aria_label(t("side.from_file.use"))
                                .cursor_pointer()
                                .text_color(look.accent)
                                .child(t("side.from_file.use"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.use_from_file(window, cx);
                                })),
                        )
                        .into_any_element(),
                );
            }
            comments.extend(o.comments.iter().map(|c| {
                pair(
                    format!("{}, {}", c.by, time(c.at)),
                    StyledText::new(c.text.clone()),
                )
                .into_any_element()
            }));
            history.extend(o.history.iter().rev().take(HISTORY).map(|e| {
                let what = match e.what.as_str() {
                    "text" => "history.text",
                    "confirmed" => "history.confirmed",
                    "reopened" => "history.reopened",
                    "locked" => "history.locked",
                    "unlocked" => "history.unlocked",
                    "joined" => "history.joined",
                    "split" => "history.split",
                    _ => "history.undone",
                };
                let step = e
                    .step
                    .filter(|_| e.what != "text")
                    .map(|s| format!(" ({})", omegaq_core::message::text(s.key(), &[])))
                    .unwrap_or_default();
                let text = e.text.as_ref().map(seen);
                let text = text.unwrap_or_else(|| StyledText::new(""));
                pair(format!("{}, {}: {}{step}", e.by, time(e.at), t(what)), text)
                    .into_any_element()
            }));
        }
        div()
            .w(px(330.))
            .flex_none()
            .border_l_1()
            .border_color(look.border)
            .bg(look.panel)
            .child(
                div()
                    .id("side")
                    .size_full()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_4()
                    .child(title(t("side.matches")))
                    .children(offers)
                    .child(title(t("side.terms")))
                    .children(terms)
                    .when(!findings.is_empty(), |d| d.child(title(t("qa.title"))))
                    .children(findings)
                    .child(title(t("side.segment")))
                    .when(about.is_empty(), |d| {
                        d.child(div().text_color(look.text3).child(t("side.nothing")))
                    })
                    .children(about)
                    .child(title(t("side.comments")))
                    .children(comments)
                    .child(
                        div().pt_1().child(
                            Input::new(&self.comment)
                                .small()
                                .aria_label(t("side.comment.add")),
                        ),
                    )
                    .child(title(t("side.history")))
                    .when(history.is_empty(), |d| {
                        d.child(div().text_color(look.text3).child(t("side.history.none")))
                    })
                    .children(history),
            )
    }
}

/// How long ago, in words short enough for a line.
pub fn time(ms: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(ms);
    let minutes = (now - ms).max(0) / 60_000;
    match minutes {
        0 => t("time.now"),
        1..=59 => tw("time.minutes", &[&minutes]),
        60..=1439 => tw("time.hours", &[&(minutes / 60)]),
        _ => tw("time.days", &[&(minutes / 1440)]),
    }
}
