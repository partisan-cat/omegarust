// SPDX-License-Identifier: GPL-3.0-or-later
//! The window for the tag rules of documents that come in: those that are used on the left, the ready-made ones on the
//! right. The rules are the editor's; this window only shows them.

use gpui_kit::{
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    editor::Editor,
    texts::{t, tw},
};

pub struct TagWindow {
    editor: WeakEntity<Editor>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl TagWindow {
    fn new(editor: &Entity<Editor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // the boxes belong to the window that they are in
        editor.update(cx, |editor, cx| {
            if let Some(coming) = &mut editor.coming {
                coming.marking.move_to(window, cx);
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let subscriptions = [
            cx.observe_in(editor, window, |_, editor, window, cx| {
                // the documents were added, or somebody changed their mind
                if editor.read(cx).coming.is_none() {
                    window.remove_window();
                }
                cx.notify();
            }),
            cx.observe_release_in(editor, window, |_, _, window, _| window.remove_window()),
        ];
        Self {
            editor: editor.downgrade(),
            focus,
            _subscriptions: subscriptions,
        }
    }
}

impl Render for TagWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(editor) = self.editor.upgrade() else {
            return div().into_any_element();
        };
        let parts = editor.update(cx, |editor, cx| {
            let marking = &editor.coming.as_ref()?.marking;
            let used = editor.marking_form(marking, true, cx);
            let ready = editor.ready_rules(marking, cx);
            Some((
                editor.look,
                used,
                ready,
                editor.note(cx).map(IntoElement::into_any_element),
            ))
        });
        let Some((look, used, ready, note)) = parts else {
            return div().into_any_element();
        };
        let title = |key: &str| {
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t(key))
        };
        let hint = |text: String| {
            div()
                .pb_2()
                .text_size(px(11.))
                .text_color(look.text3)
                .child(text)
        };
        let column = |id: &'static str| {
            div()
                .id(id)
                .h_full()
                .overflow_y_scroll()
                .px_4()
                .pt_3()
                .pb_4()
        };
        div()
            .key_context("TagWindow")
            .track_focus(&self.focus)
            .on_key_down(|e: &KeyDownEvent, window, _| {
                if e.keystroke.key == "escape" {
                    window.remove_window();
                }
            })
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(look.editor)
            .text_color(look.text)
            .text_size(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        column("tags-used")
                            .flex_1()
                            .min_w_0()
                            .child(title("marks.title"))
                            .child(hint(t("marks.help")))
                            .children(used),
                    )
                    .child(
                        column("tags-ready")
                            .w(px(300.))
                            .flex_none()
                            .bg(look.panel)
                            .border_l_1()
                            .border_color(look.border)
                            .child(title("marks.ready"))
                            .child(hint(t("marks.ready.help")))
                            .children(ready),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(look.border)
                    .bg(look.panel)
                    .child(
                        Button::new("tags-done")
                            .primary()
                            .label(t("marks.window.done"))
                            .on_click(|_, window, _| window.remove_window()),
                    ),
            )
            .children(note)
            .into_any_element()
    }
}

impl Editor {
    /// What the rules for the documents that come in do, in a few lines, and the button for their window.
    pub fn marking_summary(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(coming) = &self.coming else {
            return Vec::new();
        };
        let (tags, names) = coming.marking.summary();
        let more = coming.marking.offered();
        let said = if names.is_empty() {
            t("marks.used.none")
        } else {
            tw("marks.used", &[&tags, &names.join(", ")])
        };
        vec![
            self.heading(t("marks.title")).into_any_element(),
            div().child(said).into_any_element(),
            div()
                .when(more > 0, |d| {
                    d.child(self.hint(tw("marks.offered", &[&more])))
                })
                .into_any_element(),
            div()
                .pt_2()
                .flex()
                .child(
                    Button::new("tag-window")
                        .small()
                        .label(t("marks.window"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_tag_window(window, cx);
                        })),
                )
                .into_any_element(),
        ]
    }

    fn open_tag_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // it is there already, perhaps behind this one
        if let Some(there) = self.tag_window {
            let shown = there.update(cx, |_, window, _| window.activate_window());
            if shown.is_ok() {
                return;
            }
        }
        let editor = cx.entity();
        let size = size(px(980.), px(700.));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                window.display(cx).map(|d| d.id()),
                size,
                cx,
            ))),
            window_min_size: Some(self::size(px(640.), px(400.))),
            titlebar: Some(TitlebarOptions {
                title: Some(t("marks.title").into()),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| TagWindow::new(&editor, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            this.update(cx, |this, cx| match opened {
                Ok((window, _)) => this.tag_window = Some(window),
                Err(e) => this.say_bad(e.to_string(), cx),
            })
            .ok();
        })
        .detach();
    }
}
