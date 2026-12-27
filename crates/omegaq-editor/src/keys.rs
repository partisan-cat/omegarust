// SPDX-License-Identifier: GPL-3.0-or-later
//! The page with the keys of all commands: looking for one, and giving a command another.

use std::collections::HashSet;

use gpui_kit::{
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    commands::{self, Command},
    editor::{Editor, Page},
    ribbon,
    texts::{t, tw},
};

/// Keys that are always the same: their name among the texts, and how they are written.
const FIXED: [(&str, &str); 9] = [
    ("keys.fixed.match", "Ctrl+1 … Ctrl+9"),
    ("keys.fixed.side", "Tab"),
    ("keys.fixed.undo", "Ctrl+Z"),
    ("keys.fixed.redo", "Ctrl+Y"),
    ("keys.fixed.clipboard", "Ctrl+X, Ctrl+C, Ctrl+V"),
    ("keys.fixed.all", "Ctrl+A"),
    ("keys.fixed.words", "Ctrl+Left, Ctrl+Right"),
    ("keys.fixed.line", "Shift+Enter"),
    ("keys.fixed.close", "Esc"),
];

#[derive(Default)]
pub struct KeysPage {
    search: Option<(Entity<InputState>, Subscription)>,
    /// A command that should get a key which another one has.
    clash: Option<Clash>,
}

#[derive(Clone)]
struct Clash {
    wants: Command,
    key: String,
    has: Command,
}

impl Editor {
    pub fn begin_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_page(Page::Keys, window, cx);
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(t("keys.search")));
        state.update(cx, |s, cx| s.focus(window, cx));
        let subscription = cx.subscribe(&state, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        });
        self.keys = KeysPage {
            search: Some((state, subscription)),
            clash: None,
        };
    }

    /// While a key is being chosen, the next key pressed is it. Whether the key was taken.
    pub fn key_chosen(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        self.pace.pressed();
        let Some(command) = self.choosing_key else {
            return false;
        };
        let written = commands::written(key);
        self.keys.clash = None;
        if key.key == "escape" {
            self.choosing_key = None;
        } else if matches!(key.key.as_str(), "backspace" | "delete") && !key.modifiers.modified() {
            self.give_key(command, String::new(), cx);
        } else if !commands::allowed(key) {
            self.say_bad(
                tw("settings.keys.not_allowed", &[&commands::shown(&written)]),
                cx,
            );
        } else if let Some(has) = commands::who_has(&written, &self.settings, command) {
            self.choosing_key = None;
            self.keys.clash = Some(Clash {
                wants: command,
                key: written,
                has,
            });
        } else {
            self.give_key(command, written, cx);
        }
        cx.notify();
        true
    }

    fn give_key(&mut self, command: Command, key: String, cx: &mut Context<Self>) {
        self.choosing_key = None;
        self.keys.clash = None;
        self.settings.give_key(command, key);
        self.save_settings(cx);
        self.bind_keys(cx);
    }

    pub fn bind_keys(&mut self, cx: &mut Context<Self>) {
        // not while a key press is on its way through the ones there are
        let settings = self.settings.clone();
        cx.defer(move |cx| commands::bind(&settings, cx));
    }

    pub fn keys_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let search = self.keys.search.as_ref();
        let wanted = search.map_or_else(String::new, |(s, _)| {
            s.read(cx).value().trim().to_lowercase()
        });
        let fits = |name: &str, key: &str| {
            name.to_lowercase().contains(&wanted) || key.to_lowercase().contains(&wanted)
        };
        let mut parts: Vec<AnyElement> = Vec::new();
        parts.push(
            div()
                .py_2()
                .flex()
                .items_center()
                .gap_2()
                .children(search.map(|(state, _)| {
                    let field = Input::new(state).small().cleanable(true);
                    div().flex_1().child(field.aria_label(t("keys.search")))
                }))
                .child(
                    Button::new("usual-keys")
                        .small()
                        .label(t("settings.keys.usual"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings.keys.clear();
                            this.keys.clash = None;
                            this.save_settings(cx);
                            this.bind_keys(cx);
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        let mut seen = HashSet::new();
        for (tab, group, commands) in ribbon::groups() {
            let lines: Vec<AnyElement> = commands
                .iter()
                .filter(|c| seen.insert(**c))
                .filter(|c| {
                    let name = format!("{} {}", c.label(), c.short());
                    fits(&name, &c.key_shown(&self.settings))
                })
                .map(|c| self.key_line(*c, cx))
                .collect();
            if !lines.is_empty() {
                let name = format!("{} › {}", t(tab), t(group));
                parts.push(self.heading(name).into_any_element());
                parts.extend(lines);
            }
        }
        let fixed = FIXED.iter().map(|(name, key)| (t(name), *key));
        let fixed: Vec<AnyElement> = fixed
            .filter(|(name, key)| fits(name, key))
            .map(|(name, key)| {
                div()
                    .flex()
                    .justify_between()
                    .py(px(5.))
                    .border_b_1()
                    .border_color(look.border)
                    .child(name)
                    .child(div().text_color(look.text2).child(key))
                    .into_any_element()
            })
            .collect();
        if !fixed.is_empty() {
            parts.push(self.heading(t("keys.fixed")).into_any_element());
            parts.extend(fixed);
        } else if parts.len() == 1 {
            let none = div().py_4().text_color(look.text3).child(t("keys.none"));
            parts.push(none.into_any_element());
        }
        self.framed_page(Command::Keys.label(), t("settings.keys.help"), parts, cx)
            .into_any_element()
    }

    fn key_line(&self, command: Command, cx: &mut Context<Self>) -> AnyElement {
        let look = self.look;
        let choosing = self.choosing_key == Some(command);
        let key = command.key_shown(&self.settings);
        let own = self.settings.keys.contains_key(command.name());
        let label = if choosing {
            t("settings.keys.press")
        } else if key.is_empty() {
            t("settings.keys.none")
        } else {
            key
        };
        let clash = self.keys.clash.as_ref().filter(|c| c.wants == command);
        div()
            .py(px(2.))
            .border_b_1()
            .border_color(look.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(command.label()))
                    .when(own, |d| {
                        let usual = commands::shown(command.usual_key());
                        let usual = if usual.is_empty() {
                            t("settings.keys.none")
                        } else {
                            usual
                        };
                        d.child(
                            Button::new(("usual-key", command as usize))
                                .xsmall()
                                .ghost()
                                .label(tw("keys.usual", &[&usual]))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let key = command.usual_key().to_owned();
                                    let has = commands::who_has(&key, &this.settings, command);
                                    match has.filter(|_| !key.is_empty()) {
                                        Some(has) => {
                                            let wants = command;
                                            this.keys.clash = Some(Clash { wants, key, has });
                                        }
                                        None => this.give_key(command, key, cx),
                                    }
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new(command.name())
                            .small()
                            .ghost()
                            .accessibility_label(tw(
                                "settings.keys.of",
                                &[&command.label(), &label],
                            ))
                            .label(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let again = this.choosing_key == Some(command);
                                this.choosing_key = (!again).then_some(command);
                                this.keys.clash = None;
                                cx.notify();
                            })),
                    ),
            )
            .children(clash.cloned().map(|c| {
                let text = tw(
                    "settings.keys.taken",
                    &[&commands::shown(&c.key), &c.has.label()],
                );
                div()
                    .py_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().text_color(look.warning).child(text))
                    .child(
                        Button::new("take-key")
                            .xsmall()
                            .primary()
                            .label(t("keys.take"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings.give_key(c.has, String::new());
                                this.give_key(c.wants, c.key.clone(), cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("leave-key")
                            .xsmall()
                            .label(t("keys.leave"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.keys.clash = None;
                                cx.notify();
                            })),
                    )
            }))
            .into_any_element()
    }
}
