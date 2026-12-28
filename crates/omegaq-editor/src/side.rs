// SPDX-License-Identifier: GPL-3.0-or-later
//! What the panes have: all that is known about the open segment.

use gpui_kit::{
    component::{Sizable as _, input::Input},
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Language,
    formats::{NoteKind, forms},
    project::Segment,
    tm::delta::{Part, difference},
};

use crate::{
    editor::Editor,
    layout::Pane,
    matches::shown,
    tags,
    texts::{language, t, tw},
};

/// How many lines of the history are shown.
const HISTORY: usize = 30;

/// Which form of a message a segment is, and some numbers that take it: `count: few (2~4, 22~24, …)`.
pub fn form_label(s: &Segment, language: &Language) -> Option<String> {
    let form = s.form.filter(|f| forms::is_cut(Some(*f)))?;
    let name = forms::name(&s.context);
    Some(match forms::numbers(form, language) {
        Some(numbers) => format!("{name} ({numbers})"),
        None => name.to_owned(),
    })
}

impl Editor {
    /// What a pane has about the open segment; `None` when that is nothing.
    pub fn pane_body(&self, pane: Pane, cx: &mut Context<Self>) -> Option<Vec<AnyElement>> {
        let some = |parts: Vec<AnyElement>| (!parts.is_empty()).then_some(parts);
        match pane {
            Pane::Changes => some(self.changes_here(cx)),
            Pane::Matches => some(self.offers(cx)),
            Pane::Terms => some(self.terms_found(cx)),
            Pane::Quality => some(self.findings_here(cx)),
            Pane::Segment => some(self.about_segment(cx)),
            Pane::Comments => some(self.comments_here()),
            Pane::History => some(self.history_here()),
            Pane::Languages => some(self.languages_here()),
            Pane::Queries => some(self.queries_here(cx)),
            Pane::Screenshots => some(self.screenshots_pane(cx)),
            Pane::Lqa => some(self.lqa_here(cx)),
            Pane::Unknown => None,
        }
    }

    /// A name, and under it what it is.
    fn pair(&self, name: String, value: StyledText) -> Div {
        let look = self.look;
        div()
            .py_1()
            .border_b_1()
            .border_color(look.border)
            .child(div().text_size(px(11.)).text_color(look.text2).child(name))
            .child(div().text_color(look.text).child(value))
    }

    fn as_seen(&self, text: &omegaq_core::Text) -> StyledText {
        shown([(Part::Same, text)], self.settings.show(), self.look)
    }

    fn about_segment(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut about: Vec<AnyElement> = Vec::new();
        let Some(o) = &self.open else {
            return about;
        };
        let Some(s) = o.work.get(o.active) else {
            return about;
        };
        let mut add = |name: &str, value: String| {
            about.push(
                self.pair(t(name), StyledText::new(value))
                    .into_any_element(),
            );
        };
        if o.work.view().is_some()
            && let Some((document, number)) = o.work.home_of(o.active)
        {
            add("bar.document", format!("{} {number}", document.name));
        }
        if s.header {
            add("side.header", t("side.header.help"));
        } else if !s.name.is_empty() {
            add("side.name", s.name.clone());
        }
        if !s.context.is_empty() {
            add("side.context", s.context.clone());
        }
        if let Some(label) = form_label(s, o.work.language()) {
            add("side.form", label);
        } else if let Some(form) = s.form {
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
        if let Some(e) = &s.earlier {
            let name = if e.source == s.source {
                "side.earlier.same"
            } else {
                "side.earlier"
            };
            let name = tw(name, &[&time(e.replaced_at)]);
            let changed = difference(&s.source, &e.source);
            let pieces = changed.pieces.iter().map(|(p, t)| (*p, t));
            let source = shown(pieces, self.settings.show(), self.look);
            about.push(self.pair(name, source).into_any_element());
            let by = if e.by.is_empty() {
                t("side.earlier.target")
            } else {
                tw("side.earlier.target.by", &[&e.by])
            };
            about.push(self.pair(by, self.as_seen(&e.target)).into_any_element());
        }
        if let Some(text) = &o.from_file {
            about.push(
                self.pair(t("side.from_file"), self.as_seen(text))
                    .child(
                        div()
                            .id("use-from-file")
                            .role(gpui_kit::Role::Button)
                            .aria_label(t("side.from_file.use"))
                            .cursor_pointer()
                            .text_color(self.look.accent)
                            .child(t("side.from_file.use"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.use_from_file(window, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        if about.is_empty() {
            let nothing = div().text_color(self.look.text3).child(t("side.nothing"));
            about.push(nothing.into_any_element());
        }
        about
    }

    /// Reads the open segment in the other languages, if they are to be seen.
    pub fn read_languages(&mut self) {
        let shown = self.settings.layout.place(Pane::Languages).is_some();
        if let Some(o) = &mut self.open {
            o.elsewhere = if shown {
                o.work.elsewhere(o.active)
            } else {
                Vec::new()
            };
        }
    }

    fn languages_here(&self) -> Vec<AnyElement> {
        let look = self.look;
        let Some(o) = &self.open else {
            return Vec::new();
        };
        if o.elsewhere.is_empty() {
            let none = div().text_color(look.text3).child(t("side.languages.none"));
            return vec![none.into_any_element()];
        }
        let lines = o.elsewhere.iter().map(|(of, segments)| {
            let mut out = div().py_1().border_b_1().border_color(look.border).child(
                div()
                    .text_size(px(11.))
                    .text_color(look.text2)
                    .child(language(of.code())),
            );
            for s in segments {
                let state = if s.draft.is_some() {
                    Some("side.languages.draft")
                } else if s.confirmed.iter().all(Option::is_none) {
                    Some("side.languages.unconfirmed")
                } else {
                    None
                };
                out = match s.target().filter(|t| !t.is_empty()) {
                    Some(text) => out
                        .child(
                            div()
                                .when(tags::right_to_left(text, of), Styled::text_right)
                                .text_color(look.text)
                                .child(self.as_seen(text)),
                        )
                        .children(state.map(|key| {
                            div()
                                .text_size(px(11.))
                                .text_color(look.text3)
                                .child(t(key))
                        })),
                    None => out.child(
                        div()
                            .text_color(look.text3)
                            .child(t("side.languages.empty")),
                    ),
                };
            }
            out.into_any_element()
        });
        lines.collect()
    }

    fn comments_here(&self) -> Vec<AnyElement> {
        let mut comments: Vec<AnyElement> = Vec::new();
        if let Some(o) = &self.open {
            comments.extend(o.comments.iter().map(|c| {
                self.pair(
                    format!("{}, {}", c.by, time(c.at)),
                    StyledText::new(c.text.clone()),
                )
                .into_any_element()
            }));
        }
        let add = Input::new(&self.comment)
            .small()
            .aria_label(t("side.comment.add"));
        comments.push(div().pt_1().child(add).into_any_element());
        comments
    }

    fn history_here(&self) -> Vec<AnyElement> {
        let mut history: Vec<AnyElement> = Vec::new();
        if let Some(o) = &self.open {
            history.extend(o.history.iter().rev().take(HISTORY).map(|e| {
                let what = match e.what.as_str() {
                    "text" => "history.text",
                    "confirmed" => "history.confirmed",
                    "reopened" => "history.reopened",
                    "locked" => "history.locked",
                    "unlocked" => "history.unlocked",
                    "joined" => "history.joined",
                    "split" => "history.split",
                    "source" => "history.source",
                    "moved" => "history.moved",
                    _ => "history.undone",
                };
                let step = e
                    .step
                    .filter(|_| e.what != "text")
                    .map(|s| format!(" ({})", omegaq_core::message::text(s.key(), &[])))
                    .or_else(|| e.lqa.then(|| format!(" ({})", t("role.lqa"))))
                    .unwrap_or_default();
                let text = e.text.as_ref().map(|t| self.as_seen(t));
                let text = text.unwrap_or_else(|| StyledText::new(""));
                self.pair(format!("{}, {}: {}{step}", e.by, time(e.at), t(what)), text)
                    .into_any_element()
            }));
        }
        if history.is_empty() {
            let none = div()
                .text_color(self.look.text3)
                .child(t("side.history.none"));
            history.push(none.into_any_element());
        }
        history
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
