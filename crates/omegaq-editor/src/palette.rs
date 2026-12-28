// SPDX-License-Identifier: GPL-3.0-or-later
//! Any command by its name: a few letters, and Enter.

use gpui_kit::{
    component::{
        Icon,
        input::{Input, InputEvent, InputState, MoveDown, MoveUp},
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    commands::Command,
    editor::{Editor, Page},
    ribbon,
    texts::t,
};

/// So many of the last ones used are offered first.
const LAST: usize = 5;

/// A command as the list has it.
struct Line {
    command: Command,
    /// Where the ribbon has it: "Home › Segments".
    place: String,
    /// All that it is found by.
    words: String,
}

pub struct Palette {
    typed: Entity<InputState>,
    all: Vec<Line>,
    /// Places in `all`, the best first.
    shown: Vec<usize>,
    at: usize,
    list: ScrollHandle,
    /// What had the keyboard before.
    before: Option<FocusHandle>,
    _subscription: Subscription,
}

/// How well a command fits what is typed; the smallest is the best, `None` not at all. Each word must be somewhere.
fn fit(name: &str, words: &str, typed: &str) -> Option<u8> {
    let (name, typed) = (name.to_lowercase(), typed.trim().to_lowercase());
    let begins = |text: &str, part: &str| {
        text.split(|c: char| !c.is_alphanumeric())
            .any(|w| w.starts_with(part))
    };
    let mut parts = typed.split_whitespace();
    if !parts.clone().all(|p| words.contains(p)) {
        return None;
    }
    Some(if name.starts_with(&typed) {
        0
    } else if parts.clone().all(|p| begins(&name, p)) {
        1
    } else if parts.all(|p| name.contains(p)) {
        2
    } else {
        3
    })
}

impl Palette {
    fn narrow(&mut self, typed: &str, last: &[Command]) {
        self.at = 0;
        self.list.scroll_to_item(0);
        let place = |c: Command| last.iter().position(|&l| l == c).unwrap_or(last.len());
        let mut shown: Vec<(u8, usize, usize)> = Vec::new();
        for (i, line) in self.all.iter().enumerate() {
            if let Some(fit) = fit(&line.command.label(), &line.words, typed) {
                shown.push((fit, place(line.command), i));
            }
        }
        shown.sort_unstable();
        self.shown = shown.into_iter().map(|(.., i)| i).collect();
    }
}

impl Editor {
    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            return self.close_palette(window, cx);
        }
        let mut all: Vec<Line> = Vec::new();
        for (tab, group, commands) in ribbon::groups() {
            for &command in commands {
                let known = all.iter().any(|l| l.command == command);
                if known || !self.can_run(command) {
                    continue;
                }
                let place = format!("{} › {}", t(tab), t(group));
                let key = command.key_shown(&self.settings);
                let words = format!("{} {} {place} {key}", command.label(), command.short());
                all.push(Line {
                    command,
                    place,
                    words: words.to_lowercase(),
                });
            }
        }
        let typed = cx.new(|cx| InputState::new(window, cx).placeholder(t("palette.type")));
        let subscription = cx.subscribe_in(
            &typed,
            window,
            |this, state, e: &InputEvent, window, cx| match e {
                InputEvent::Change => {
                    let typed = state.read(cx).value();
                    if let Some(p) = &mut this.palette {
                        p.narrow(&typed, &this.last_commands);
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    let at = this.palette.as_ref().map_or(0, |p| p.at);
                    this.run_from_palette(at, window, cx);
                }
                InputEvent::Blur => {
                    this.palette = None;
                    cx.notify();
                }
                InputEvent::Focus => {}
            },
        );
        let before = window.focused(cx);
        typed.update(cx, |s, cx| s.focus(window, cx));
        let mut palette = Palette {
            typed,
            all,
            shown: Vec::new(),
            at: 0,
            list: ScrollHandle::new(),
            before,
            _subscription: subscription,
        };
        palette.narrow("", &self.last_commands);
        self.palette = Some(palette);
        cx.notify();
    }

    pub fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.palette.take() {
            let to = p.before.unwrap_or_else(|| self.focus.clone());
            to.focus(window, cx);
        }
        cx.notify();
    }

    /// Whether a command does something now. Those for the segments also work from most pages, which are left for them.
    fn can_run(&self, command: Command) -> bool {
        command != Command::Palette
            && (!command.needs_project() || (self.open.is_some() && self.page != Page::Entry))
    }

    fn run_from_palette(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.palette.as_ref().and_then(|p| {
            let i = p.shown.get(at)?;
            Some(p.all.get(*i)?.command)
        });
        self.close_palette(window, cx);
        let Some(command) = found else {
            return;
        };
        // a page may lead back to another one before the segments
        for _ in 0..3 {
            if command.needs_project() && self.page != Page::Grid {
                self.leave_page(window, cx);
            }
        }
        self.last_commands.retain(|&c| c != command);
        self.last_commands.insert(0, command);
        self.last_commands.truncate(LAST);
        self.run(command, window, cx);
    }

    fn move_palette(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.palette
            && !p.shown.is_empty()
        {
            let n = p.shown.len().cast_signed();
            p.at = (p.at.cast_signed() + by).rem_euclid(n).cast_unsigned();
            p.list.scroll_to_item(p.at);
        }
        cx.notify();
    }

    pub fn palette_box(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let look = self.look;
        let p = self.palette.as_ref()?;
        let lines = p.shown.iter().enumerate().filter_map(|(n, i)| {
            let line = p.all.get(*i)?;
            let on = n == p.at;
            let key = line.command.key_shown(&self.settings);
            Some(
                div()
                    .id(("palette-line", n))
                    .role(gpui_kit::Role::ListItem)
                    .aria_label(line.command.label())
                    .aria_selected(on)
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py(px(5.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(look.selected))
                    .hover(|d| d.bg(look.selected))
                    .child(
                        Icon::empty()
                            .path(line.command.icon())
                            .size(px(14.))
                            .text_color(look.text2),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .child(line.command.label()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(look.text3)
                            .child(line.place.clone()),
                    )
                    .when(!key.is_empty(), |d| {
                        d.child(
                            div()
                                .px_1()
                                .rounded(px(3.))
                                .border_1()
                                .border_color(look.border)
                                .text_size(px(11.))
                                .text_color(look.text2)
                                .child(key),
                        )
                    })
                    // before the list loses the keyboard, which closes it
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.run_from_palette(n, window, cx);
                        }),
                    ),
            )
        });
        let lines: Vec<_> = lines.collect();
        let none = lines.is_empty();
        Some(
            deferred(
                div()
                    .absolute()
                    .top(px(60.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("palette")
                            .key_context("Palette")
                            .role(gpui_kit::Role::Dialog)
                            .aria_label(Command::Palette.label())
                            .occlude()
                            .w(px(600.))
                            .bg(look.raised)
                            .border_1()
                            .border_color(look.outline)
                            .rounded(px(6.))
                            .shadow_lg()
                            .text_size(px(12.))
                            .text_color(look.text)
                            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                                cx.stop_propagation();
                                this.move_palette(-1, cx);
                            }))
                            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                                cx.stop_propagation();
                                this.move_palette(1, cx);
                            }))
                            .child(
                                div()
                                    .p_2()
                                    .child(Input::new(&p.typed).aria_label(t("palette.type"))),
                            )
                            .child(
                                div()
                                    .id("palette-lines")
                                    .role(gpui_kit::Role::List)
                                    .track_scroll(&p.list)
                                    .max_h(px(380.))
                                    .overflow_y_scroll()
                                    .pb_1()
                                    .children(lines)
                                    .when(none, |d| {
                                        d.child(
                                            div()
                                                .px_3()
                                                .pb_2()
                                                .text_color(look.text3)
                                                .child(t("palette.none")),
                                        )
                                    }),
                            ),
                    ),
            )
            .with_priority(3),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn the_best_command_comes_first() {
        let find = |name: &str, typed: &str| fit(name, &name.to_lowercase(), typed);
        assert_eq!(find("Export the document", "exp"), Some(0));
        assert_eq!(find("Export the document", "doc exp"), Some(1));
        assert_eq!(find("Export the document", "port"), Some(2));
        assert_eq!(fit("Join", "join segments", "seg"), Some(3));
        assert_eq!(find("Join", "x"), None);
        assert_eq!(find("Join", ""), Some(0));
    }
}
