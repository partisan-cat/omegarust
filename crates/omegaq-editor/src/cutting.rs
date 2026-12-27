// SPDX-License-Identifier: GPL-3.0-or-later
//! Rules of one's own for how documents that come in are cut into segments, and a box to try them.

use gpui_kit::{
    component::{
        Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::{
    Language, Text,
    segmentation::{After, OwnRules, SplitRule, cut, own::READY},
};

use crate::{
    editor::Editor,
    pages::Coming,
    texts::{t, tw},
};

/// So much of a document's text is in the box at first.
const SAMPLE: usize = 500;

pub struct Cuts {
    pub rules: OwnRules,
    /// The form is seen.
    open: bool,
    /// What is typed is never split after.
    never: bool,
    /// Backslashes are characters of the file.
    written: bool,
    typed: Entity<InputState>,
    /// The two expressions of a rule, when they are asked for.
    pattern: Option<[Entity<InputState>; 2]>,
    sample: Entity<TextareaState>,
    /// The sample is a text of a document, and not somebody's.
    from_file: bool,
    /// The sample's segments, or why there are none.
    pieces: Result<Vec<String>, String>,
    name: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

/// A rule in words.
pub fn words(rule: &SplitRule) -> String {
    match &rule.after {
        After::Ready(name) => t(&format!("cut.ready.{name}")),
        After::Typed(text) if rule.split => tw("cut.rule.after", &[text]),
        After::Typed(text) => tw("cut.rule.never", &[text]),
        After::Written(text) if rule.split => tw("cut.rule.after_written", &[text]),
        After::Written(text) => tw("cut.rule.never_written", &[text]),
        After::Pattern { before, after } => {
            let key = if rule.split {
                "cut.rule.pattern"
            } else {
                "cut.rule.never_pattern"
            };
            tw(key, &[before, after])
        }
    }
}

impl Cuts {
    pub fn new(window: &mut Window, cx: &mut Context<Editor>) -> Self {
        let mut input = |key: &str| cx.new(|cx| InputState::new(window, cx).placeholder(t(key)));
        let (typed, name) = (input("cut.typed"), input("cut.set.name"));
        let sample = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8));
        let subscriptions = [
            cx.subscribe_in(&typed, window, |this, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.add_typed_cut(window, cx);
                }
            }),
            cx.subscribe(&sample, |this, state, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    let now = state.read(cx).value();
                    if let Some(coming) = &mut this.coming {
                        coming.cuts.from_file = coming.sample.as_deref() == Some(now.as_ref());
                    }
                    this.try_cuts(cx);
                }
            }),
        ];
        Self {
            rules: OwnRules::default(),
            open: false,
            never: false,
            written: false,
            typed,
            pattern: None,
            sample,
            from_file: true,
            pieces: Ok(Vec::new()),
            name,
            _subscriptions: subscriptions,
        }
    }
}

/// A text worth trying rules on: one with a line break, or else the longest.
pub fn worth_trying(texts: &[Text]) -> Option<String> {
    let first = || texts.iter().take(2000).map(Text::written);
    let broken = first().find(|t| t.trim().contains('\n') && t.chars().count() > 20);
    let text = broken.or_else(|| first().max_by_key(String::len))?;
    Some(text.chars().take(SAMPLE).collect())
}

/// The segments that rules make of a text.
fn pieces(rules: &OwnRules, text: &str, language: &Language) -> Result<Vec<String>, String> {
    let rules = rules.for_language(language).map_err(|e| e.to_string())?;
    let text = Text::from(text);
    let ranges = cut(&text, Some(&rules), &[], &[]);
    Ok(ranges
        .into_iter()
        .map(|r| text.slice(r).written())
        .collect())
}

impl Editor {
    /// Cuts the sample again.
    pub fn try_cuts(&mut self, cx: &mut Context<Self>) {
        let (source, _) = self.coming_languages(cx);
        if let Some(coming) = &mut self.coming {
            let text = coming.cuts.sample.read(cx).value().to_string();
            coming.cuts.pieces = pieces(&coming.cuts.rules, &text, &source);
        }
        cx.notify();
    }

    /// Puts a text of the new documents in the box, unless somebody typed another there.
    pub fn renew_sample(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(coming) = &self.coming else {
            return;
        };
        if coming.cuts.from_file
            && let Some(text) = coming.sample.clone()
        {
            let sample = coming.cuts.sample.clone();
            sample.update(cx, |s, cx| s.set_value(text, window, cx));
        }
        self.try_cuts(cx);
    }

    fn change_cuts(&mut self, change: impl FnOnce(&mut Cuts), cx: &mut Context<Self>) {
        if let Some(coming) = &mut self.coming {
            change(&mut coming.cuts);
        }
        self.try_cuts(cx);
    }

    fn add_cut(&mut self, rule: SplitRule, cx: &mut Context<Self>) -> bool {
        if self.tell(rule.check(), cx).is_none() {
            return false;
        }
        self.change_cuts(
            |c| {
                if !c.rules.rules.contains(&rule) {
                    c.rules.rules.push(rule);
                }
            },
            cx,
        );
        true
    }

    fn add_typed_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cuts) = self.coming.as_ref().map(|c| &c.cuts) else {
            return;
        };
        let (split, typed) = (!cuts.never, cuts.typed.clone());
        let text = typed.read(cx).value().to_string();
        let after = if cuts.written {
            After::Written(text)
        } else {
            After::Typed(text)
        };
        if self.add_cut(SplitRule { split, after }, cx) {
            typed.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    fn add_pattern_cut(&mut self, cx: &mut Context<Self>) {
        let Some(cuts) = self.coming.as_ref().map(|c| &c.cuts) else {
            return;
        };
        let Some(fields) = &cuts.pattern else {
            return;
        };
        let [before, after] = fields.each_ref().map(|s| s.read(cx).value().to_string());
        let split = !cuts.never;
        let after = After::Pattern { before, after };
        if self.add_cut(SplitRule { split, after }, cx) {
            self.change_cuts(|c| c.pattern = None, cx);
        }
    }

    /// Keeps the rules under a name, for other documents.
    fn keep_cuts(&mut self, cx: &mut Context<Self>) {
        let Some(cuts) = self.coming.as_ref().map(|c| &c.cuts) else {
            return;
        };
        let name = cuts.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return self.say_bad(t("cut.set.no_name"), cx);
        }
        let rules = cuts.rules.clone();
        self.settings.cuts.insert(name.clone(), rules);
        self.save_settings(cx);
        self.say(tw("cut.set.kept", &[&name]), cx);
    }

    pub fn cuts_form(&self, coming: &Coming, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = self.look;
        let cuts = &coming.cuts;
        let row = || div().pt_2().flex().items_center().gap_2();
        let count = cuts.rules.rules.len();
        let label = if count > 0 || cuts.rules.alone {
            tw("cut.own.count", &[&count])
        } else {
            t("cut.own")
        };
        let mut out = vec![
            row()
                .child(
                    Button::new("own-cuts")
                        .small()
                        .label(label)
                        .icon(Icon::empty().path(if cuts.open {
                            "icons/chevron-down.svg"
                        } else {
                            "icons/chevron-right.svg"
                        }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.change_cuts(|c| c.open = !c.open, cx);
                        })),
                )
                .into_any_element(),
        ];
        if !cuts.open {
            return out;
        }
        let this = cx.entity().downgrade();
        let menu = |id: &'static str, label: String| {
            Button::new(id).small().label(label).dropdown_caret(true)
        };
        let check = |id: &'static str, on: bool, set: fn(&mut Cuts, bool)| {
            let this = this.clone();
            Checkbox::new(id)
                .label(t(&format!("cut.{id}")))
                .checked(on)
                .on_change(move |on, _, cx| {
                    let on = *on;
                    this.update(cx, |this, cx| this.change_cuts(|c| set(c, on), cx))
                        .ok();
                })
        };
        let never = cuts.never;
        let kind = menu("cut-kind", t(if never { "cut.never" } else { "cut.after" }))
            .dropdown_menu({
                let this = this.clone();
                move |mut menu: PopupMenu, _, _| {
                    for (key, value) in [("cut.after", false), ("cut.never", true)] {
                        let this = this.clone();
                        menu =
                            menu.item(PopupMenuItem::new(t(key)).checked(value == never).on_click(
                                move |_, _, cx| {
                                    this.update(cx, |this, cx| {
                                        this.change_cuts(|c| c.never = value, cx);
                                    })
                                    .ok();
                                },
                            ));
                    }
                    menu
                }
            });
        out.push(
            row()
                .child(kind)
                .child(
                    div()
                        .w(px(230.))
                        .child(Input::new(&cuts.typed).small().aria_label(t("cut.typed"))),
                )
                .child(
                    Button::new("cut-add")
                        .small()
                        .label(t("cut.add"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_typed_cut(window, cx);
                        })),
                )
                .child(check("written", cuts.written, |c, on| c.written = on))
                .into_any_element(),
        );
        out.push(
            self.hint(t(if cuts.written {
                "cut.typed.written"
            } else {
                "cut.typed.help"
            }))
            .into_any_element(),
        );
        let ready = menu("cut-ready", t("cut.ready")).dropdown_menu({
            let this = this.clone();
            move |mut menu: PopupMenu, _, _| {
                for rule in READY.iter().filter_map(|r| SplitRule::ready(r.name)) {
                    let this = this.clone();
                    menu = menu.item(PopupMenuItem::new(words(&rule)).on_click(move |_, _, cx| {
                        let rule = rule.clone();
                        this.update(cx, |this, cx| this.add_cut(rule, cx)).ok();
                    }));
                }
                menu
            }
        });
        let kept = self.settings.cuts.clone();
        let sets = menu("cut-sets", t("cut.sets"))
            .disabled(kept.is_empty())
            .dropdown_menu({
                let this = this.clone();
                move |mut menu: PopupMenu, _, _| {
                    for (name, rules) in kept.clone() {
                        let this = this.clone();
                        menu = menu.item(PopupMenuItem::new(name).on_click(move |_, _, cx| {
                            let rules = rules.clone();
                            this.update(cx, |this, cx| {
                                this.change_cuts(|c| c.rules = rules, cx);
                            })
                            .ok();
                        }));
                    }
                    menu.scrollable(true).max_h(px(400.))
                }
            });
        out.push(
            row()
                .child(ready)
                .child(
                    Button::new("cut-pattern")
                        .small()
                        .label(t("cut.pattern"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let mut input = |key: &str| {
                                cx.new(|cx| InputState::new(window, cx).placeholder(t(key)))
                            };
                            let fields = [input("cut.before"), input("cut.behind")];
                            this.change_cuts(
                                |c| {
                                    let none = c.pattern.is_none();
                                    c.pattern = none.then_some(fields);
                                },
                                cx,
                            );
                        })),
                )
                .child(sets)
                .into_any_element(),
        );
        if let Some([before, after]) = &cuts.pattern {
            let field = |state: &Entity<InputState>, key: &str| {
                let field = Input::new(state).small().aria_label(t(key));
                div().w(px(230.)).child(field)
            };
            out.push(
                row()
                    .child(t(if never { "cut.never" } else { "cut.after" }))
                    .child(field(before, "cut.before"))
                    .child(field(after, "cut.behind"))
                    .child(
                        Button::new("cut-pattern-add")
                            .small()
                            .label(t("cut.add"))
                            .on_click(cx.listener(|this, _, _, cx| this.add_pattern_cut(cx))),
                    )
                    .into_any_element(),
            );
        }
        out.extend(cuts.rules.rules.iter().enumerate().map(|(i, rule)| {
            div()
                .py(px(3.))
                .flex()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(look.border)
                .child(div().flex_1().min_w_0().child(words(rule)))
                .child(
                    Button::new(("cut-remove", i))
                        .ghost()
                        .xsmall()
                        .label(t("new.files.remove"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change_cuts(
                                |c| {
                                    c.rules.rules.remove(i);
                                },
                                cx,
                            );
                        })),
                )
                .into_any_element()
        }));
        out.push(
            row()
                .child(check("too", !cuts.rules.alone, |c, on| c.rules.alone = !on))
                .into_any_element(),
        );
        let result = match &cuts.pieces {
            Ok(pieces) => div().flex().flex_col().gap(px(3.)).children(
                pieces.iter().take(40).enumerate().map(|(i, piece)| {
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .w(px(20.))
                                .flex_none()
                                .text_right()
                                .text_color(look.text3)
                                .child((i + 1).to_string()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px_1()
                                .rounded(px(3.))
                                .bg(look.raised)
                                .child(piece.clone()),
                        )
                }),
            ),
            Err(e) => div().text_color(look.error_text).child(e.clone()),
        };
        out.push(
            div()
                .pt_2()
                .flex()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(self.hint(t("cut.sample")).pb_1())
                        .child(Textarea::new(&cuts.sample).aria_label(t("cut.sample"))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(self.hint(t("cut.pieces")).pb_1())
                        .child(result),
                )
                .into_any_element(),
        );
        out.push(
            row()
                .child(
                    div()
                        .w(px(230.))
                        .child(Input::new(&cuts.name).small().aria_label(t("cut.set.name"))),
                )
                .child(
                    Button::new("cut-keep")
                        .small()
                        .label(t("cut.set.keep"))
                        .disabled(cuts.rules.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.keep_cuts(cx))),
                )
                .when(!self.settings.cuts.is_empty(), |d| {
                    let kept = self.settings.cuts.keys().cloned().collect::<Vec<_>>();
                    let this = this.clone();
                    d.child(menu("cut-forget", t("cut.set.forget")).dropdown_menu(
                        move |mut menu: PopupMenu, _, _| {
                            for name in kept.clone() {
                                let this = this.clone();
                                menu = menu.item(PopupMenuItem::new(name.clone()).on_click(
                                    move |_, _, cx| {
                                        this.update(cx, |this, cx| {
                                            this.settings.cuts.remove(&name);
                                            this.save_settings(cx);
                                            cx.notify();
                                        })
                                        .ok();
                                    },
                                ));
                            }
                            menu
                        },
                    ))
                })
                .into_any_element(),
        );
        out
    }
}

#[cfg(test)]
mod tests {
    // not the toolkit's macro of that name
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_text_to_try_on_and_its_pieces() {
        let texts: Vec<Text> = [
            "Short",
            "A much longer one. It has two.",
            "First line\nsecond line here",
        ]
        .map(Text::from)
        .to_vec();
        assert_eq!(
            worth_trying(&texts).unwrap(),
            "First line\nsecond line here"
        );
        assert_eq!(
            worth_trying(&texts[..2]).unwrap(),
            "A much longer one. It has two."
        );
        assert_eq!(worth_trying(&[]), None);
        let en = "en".parse().unwrap();
        let mut rules = OwnRules::default();
        assert_eq!(pieces(&rules, "One. Two", &en).unwrap().len(), 2);
        rules.rules.push(SplitRule::ready("line").unwrap());
        rules.alone = true;
        assert_eq!(
            pieces(&rules, "One. Two\nThree", &en).unwrap(),
            ["One. Two", "Three"]
        );
        for r in &READY {
            let name = words(&SplitRule::ready(r.name).unwrap());
            assert!(!name.starts_with("cut."), "{name}");
        }
    }
}
