// SPDX-License-Identifier: GPL-3.0-or-later
//! The platforms of a project, on its page and in the window of a new project: a name, and the words of the IDs that go
//! with it.

use std::time::Duration;

use gpui_kit::{
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    *,
};
use omegaq_core::terms::Platform;

use crate::{
    editor::{Editor, Page},
    texts::t,
};

/// How long after the last letter the terms are looked for again.
const REST: Duration = Duration::from_millis(600);

struct Row {
    name: Entity<InputState>,
    ids: Entity<InputState>,
    _typed: [Subscription; 2],
}

#[derive(Default)]
pub struct PlatformRows(Vec<Row>);

impl PlatformRows {
    pub fn new(all: &[Platform], window: &mut Window, cx: &mut Context<Editor>) -> Self {
        let mut out = Self::default();
        for p in all {
            out.add(p, window, cx);
        }
        out
    }

    fn add(&mut self, p: &Platform, window: &mut Window, cx: &mut Context<Editor>) {
        let mut new = |value: &str, example: String| {
            let value = value.to_owned();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(example)
                    .default_value(value)
            })
        };
        let name = new(&p.name, t("platforms.name.example"));
        let ids = new(&p.ids, t("platforms.ids.example"));
        let typed = [&name, &ids].map(|state| {
            cx.subscribe(state, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.keep_platforms(cx);
                }
            })
        });
        self.0.push(Row {
            name,
            ids,
            _typed: typed,
        });
    }

    pub fn read(&self, cx: &App) -> Vec<Platform> {
        let all = self.0.iter().map(|row| Platform {
            name: row.name.read(cx).value().to_string(),
            ids: row.ids.read(cx).value().to_string(),
        });
        all.collect()
    }
}

impl Editor {
    fn platform_rows(&mut self) -> Option<&mut PlatformRows> {
        if self.page == Page::Home {
            self.home.as_mut().map(|h| &mut h.platforms)
        } else {
            self.new_project.as_mut().map(|n| &mut n.platforms)
        }
    }

    /// Keeps them in the open project; the terms are looked for again when nobody types any more.
    fn keep_platforms(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.page != Page::Home {
            return;
        }
        let (Some(o), Some(home)) = (&mut self.open, &mut self.home) else {
            return;
        };
        let done = o.work.set_platforms(&home.platforms.read(cx));
        home.platforms_kept += 1;
        let kept = home.platforms_kept;
        self.tell(done, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            this.update(cx, |this, cx| {
                // on another page the number is gone: then they are looked for at once
                if this.home.as_ref().is_none_or(|h| h.platforms_kept == kept) {
                    this.load_terms(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn platforms_part(&self, rows: &PlatformRows, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![
            self.heading(t("platforms.title")).into_any_element(),
            self.hint(t("platforms.help")).pb_1().into_any_element(),
        ];
        for (i, row) in rows.0.iter().enumerate() {
            out.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py(px(3.))
                    .child(
                        div().w(px(190.)).flex_none().child(
                            Input::new(&row.name)
                                .small()
                                .aria_label(t("platforms.name")),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .max_w(px(520.))
                            .child(Input::new(&row.ids).small().aria_label(t("platforms.ids"))),
                    )
                    .child(
                        Button::new(("platform-remove", i))
                            .small()
                            .ghost()
                            .label(t("platforms.remove"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(rows) = this.platform_rows()
                                    && i < rows.0.len()
                                {
                                    rows.0.remove(i);
                                    this.keep_platforms(cx);
                                }
                            })),
                    )
                    .into_any_element(),
            );
        }
        let mut buttons = div().pt_1().flex().gap_2().child(
            Button::new("platform-add")
                .small()
                .icon(Icon::empty().path("icons/plus.svg"))
                .label(t("platforms.add"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.add_platforms(&[Platform::default()], window, cx);
                })),
        );
        if rows.0.is_empty() {
            buttons = buttons.child(
                Button::new("platform-usual")
                    .small()
                    .label(t("platforms.usual"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.add_platforms(&Platform::usual(), window, cx);
                    })),
            );
        }
        out.push(buttons.into_any_element());
        out
    }

    fn add_platforms(&mut self, all: &[Platform], window: &mut Window, cx: &mut Context<Self>) {
        let Some(rows) = self.platform_rows() else {
            return;
        };
        let mut taken = std::mem::take(rows);
        for p in all {
            taken.add(p, window, cx);
        }
        // whoever adds one goes on typing its name
        if let ([_], Some(row)) = (all, taken.0.last()) {
            row.name.update(cx, |s, cx| s.focus(window, cx));
        }
        if let Some(rows) = self.platform_rows() {
            *rows = taken;
        }
        self.keep_platforms(cx);
    }
}
