// SPDX-License-Identifier: GPL-3.0-or-later
//! How much the words of each band count: the fields under the analysis.

use gpui_kit::{
    component::{
        Sizable as _,
        button::Button,
        input::{Input, InputEvent, InputState},
    },
    *,
};
use omegaq_core::tm::analysis::{Band, Weights, number};

use crate::{
    editor::Editor,
    texts::{t, tw},
};

/// The fields, one for each band and one for the tags.
pub struct Weighing {
    fields: Vec<Entity<InputState>>,
    /// What they were when somebody went to a field: they are that again while it says something that cannot be.
    before: Weights,
    _subscriptions: Vec<Subscription>,
}

/// The name of a band.
pub fn band_name(band: Band) -> String {
    match band {
        Band::Repetition => t("analysis.repetitions"),
        Band::NoMatch => t("analysis.no_match"),
        band => band.range().to_owned(),
    }
}

/// The weights that were typed, if they can be.
fn weights(typed: &[String]) -> Option<Weights> {
    let (tag, percent) = typed.split_last()?;
    let mut out = Weights::default();
    if percent.len() != out.percent.len() {
        return None;
    }
    for (to, text) in out.percent.iter_mut().zip(percent) {
        let n = text.trim().trim_end_matches('%').trim_end().parse().ok()?;
        *to = Some(n).filter(|&n| n <= Weights::MOST_PERCENT)?;
    }
    let tag: f64 = tag.trim().replace(',', ".").parse().ok()?;
    out.tag = Some(tag).filter(|n| (0.0..=Weights::MOST_TAG).contains(n))?;
    Some(out)
}

impl Editor {
    fn toggle_weights(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.weighing.take().is_none() {
            self.begin_weights(self.settings.weights, window, cx);
        }
        cx.notify();
    }

    fn begin_weights(&mut self, now: Weights, window: &mut Window, cx: &mut Context<Self>) {
        let now = now.percent.map(|n| n.to_string());
        let tag = number(self.settings.weights.tag);
        let mut out = Weighing {
            fields: Vec::new(),
            before: self.settings.weights,
            _subscriptions: Vec::new(),
        };
        for text in now.into_iter().chain([tag]) {
            let state = cx.new(|cx| InputState::new(window, cx).default_value(text));
            let subscription = cx.subscribe(&state, |this, _, e: &InputEvent, cx| {
                let new = this.typed_weights(cx);
                let now = this.settings.weights;
                match (e, &mut this.weighing) {
                    (InputEvent::Focus, Some(form)) => form.before = now,
                    (InputEvent::Change, Some(form)) => {
                        this.settings.weights = new.unwrap_or(form.before);
                        this.save_settings(cx);
                    }
                    _ => {}
                }
                cx.notify();
            });
            out.fields.push(state);
            out._subscriptions.push(subscription);
        }
        self.weighing = Some(out);
    }

    fn typed_weights(&self, cx: &App) -> Option<Weights> {
        let fields = self.weighing.as_ref()?.fields.iter();
        let typed: Vec<String> = fields.map(|f| f.read(cx).value().to_string()).collect();
        weights(&typed)
    }

    pub fn weights_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let button = Button::new("weights")
            .small()
            .label(t("weights.name"))
            .dropdown_caret(true)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_weights(window, cx)));
        let mut out = div()
            .pt_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().child(button));
        let Some(form) = &self.weighing else {
            return out.into_any_element();
        };
        let names = Band::ALL
            .map(band_name)
            .into_iter()
            .chain([t("weights.tag")]);
        let units = Band::ALL.map(|_| t("weights.percent")).into_iter();
        let units = units.chain([t("weights.words")]);
        let fields = form.fields.iter().zip(names).zip(units);
        let fields = fields.map(|((state, name), unit)| {
            div()
                .w(px(180.))
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(80.)).text_color(look.text2).child(name.clone()))
                .child(
                    div()
                        .w(px(52.))
                        .child(Input::new(state).small().aria_label(name)),
                )
                .child(div().text_color(look.text2).child(unit))
        });
        let fields: Vec<_> = fields.collect();
        out = out.child(div().flex().flex_wrap().gap_2().children(fields));
        let bad = self.typed_weights(cx).is_none();
        let help = if bad {
            let most = number(Weights::MOST_TAG);
            tw("weights.bad", &[&Weights::MOST_PERCENT, &most])
        } else {
            t("weights.help")
        };
        let colour = if bad { look.error_text } else { look.text3 };
        out.child(self.hint(help).text_color(colour))
            .child(
                div().flex().child(
                    Button::new("weights-usual")
                        .small()
                        .label(t("weights.usual"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.settings.weights = Weights::default();
                            this.save_settings(cx);
                            this.begin_weights(Weights::default(), window, cx);
                        })),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // not the toolkit's macro of that name
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn typed_weights() {
        let typed = |last: &str, tag: &str| {
            let mut all = vec!["0".to_owned(); 7];
            all.extend([last.to_owned(), tag.to_owned()]);
            weights(&all)
        };
        assert_eq!(typed(" 100 %", "0,5").unwrap().percent[7], 100);
        assert!((typed("1", "0,5").unwrap().tag - 0.5).abs() < 1e-9);
        for (last, tag) in [
            ("201", "0"),
            ("-1", "0"),
            ("", "0"),
            ("1", "6"),
            ("1", "NaN"),
        ] {
            assert!(typed(last, tag).is_none(), "{last} {tag}");
        }
    }
}
