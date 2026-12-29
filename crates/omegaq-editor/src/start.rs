// SPDX-License-Identifier: GPL-3.0-or-later
//! The page before a project is open: a new project, or one from before.

use gpui_kit::{
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::InputState,
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
    *,
};
use omegaq_core::Language;

use crate::{
    commands::Command,
    editor::Editor,
    texts::{language, t, tw},
};

/// Languages to pick from; any other can be typed.
const COMMON: [&str; 50] = [
    "en", "en-US", "en-GB", "es", "es-ES", "es-AR", "es-MX", "es-419", "pt-BR", "pt-PT", "fr",
    "fr-CA", "de", "it", "nl", "ca", "gl", "eu", "da", "sv", "no", "fi", "is", "pl", "cs", "sk",
    "hu", "ro", "bg", "hr", "sr", "sl", "el", "tr", "ru", "uk", "ar", "he", "fa", "hi", "th", "vi",
    "id", "ms", "ja", "ko", "zh-CN", "zh-TW", "lt", "lv",
];

/// Turns "es-AR, fr" into languages.
pub fn languages(typed: &str) -> Result<Vec<Language>, omegaq_core::Error> {
    typed
        .split([',', ';', ' '])
        .filter(|c| !c.trim().is_empty())
        .map(str::parse)
        .collect()
}

/// The names of the languages typed, to see that they are the right ones.
pub fn names(typed: &str) -> String {
    match languages(typed) {
        Ok(all) => all
            .iter()
            .map(|l| language(l.code()))
            .collect::<Vec<_>>()
            .join(", "),
        Err(e) => e.to_string(),
    }
}

impl Editor {
    pub fn start_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = self.look;
        let inside = if self.new_project.is_some() {
            self.new_form(cx)
        } else {
            self.recent(cx).into_any_element()
        };
        div()
            .size_full()
            .flex()
            .justify_center()
            .bg(look.editor)
            .child(
                div()
                    .id("start")
                    .overflow_y_scroll()
                    .w(px(640.))
                    .pt(px(56.))
                    .pb_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .children(self.logo.clone().map(|logo| {
                                        // as high as the title, however wide
                                        img(logo).h(px(36.)).max_w(px(220.))
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(24.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(t("app.title")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_1()
                                    .child(
                                        Button::new("start-mine")
                                            .ghost()
                                            .small()
                                            .label(Command::MyAssignments.short())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.run(Command::MyAssignments, window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("start-dashboard")
                                            .ghost()
                                            .small()
                                            .label(Command::Dashboard.short())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.run(Command::Dashboard, window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("start-library")
                                            .ghost()
                                            .small()
                                            .label(Command::Library.short())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.run(Command::Library, window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("start-settings")
                                            .ghost()
                                            .small()
                                            .label(t("command.settings"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.run(Command::Settings, window, cx);
                                            })),
                                    ),
                            ),
                    )
                    .children(self.newer_there(cx))
                    .child(inside),
            )
    }

    fn recent(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = self.look;
        let rows = self.settings.recent.iter().enumerate().map(|(i, path)| {
            let there = path.is_file();
            let name = path
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let place = path
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let place = if there {
                place
            } else {
                tw("start.gone", &[&place])
            };
            let path = path.clone();
            div()
                .id(("recent", i))
                .role(gpui_kit::Role::Button)
                .aria_label(name.clone())
                .px_2()
                .py(px(6.))
                .border_b_1()
                .border_color(look.border)
                .hover(|d| d.bg(look.raised))
                .cursor_pointer()
                .child(
                    div()
                        .text_size(px(14.))
                        .text_color(if there { look.text } else { look.disabled })
                        .child(name),
                )
                .child(div().text_size(px(11.)).text_color(look.text3).child(place))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_project(&path.clone(), window, cx);
                }))
        });
        let rows: Vec<_> = rows.collect();
        div()
            .pt_4()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("new")
                            .primary()
                            .label(Command::NewProject.label())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.begin_new_project(Vec::new(), window, cx);
                            })),
                    )
                    .child(
                        Button::new("open")
                            .label(Command::OpenProject.label())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.run(Command::OpenProject, window, cx);
                            })),
                    ),
            )
            .child(div().pt_3().text_color(look.text2).child(t("start.drop")))
            .when(!rows.is_empty(), |d| {
                d.child(
                    div()
                        .pt_4()
                        .pb_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(look.text2)
                        .child(t("start.recent")),
                )
                .children(rows)
            })
    }

    /// A list of languages to pick from, which writes into a box.
    pub fn language_list(
        id: &'static str,
        state: &Entity<InputState>,
        several: bool,
    ) -> impl IntoElement {
        let state = state.clone();
        Button::new(id)
            .small()
            .label(t("new.pick"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu: PopupMenu, _, _| {
                for code in COMMON {
                    let state = state.clone();
                    menu = menu.item(PopupMenuItem::new(language(code)).on_click(
                        move |_, window, cx| {
                            state.update(cx, |s, cx| {
                                let old = s.value().trim().trim_end_matches(',').to_owned();
                                let new = if several && !old.is_empty() {
                                    format!("{old}, {code}")
                                } else {
                                    code.to_owned()
                                };
                                s.set_value(new, window, cx);
                            });
                        },
                    ));
                }
                menu.scrollable(true).max_h(px(360.))
            })
    }
}

#[cfg(test)]
mod tests {
    // not the toolkit's macro of that name
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn typed_languages() {
        assert_eq!(languages("es-AR, fr;ja").unwrap().len(), 3);
        assert!(languages("").unwrap().is_empty());
        assert!(languages("spanish please").is_err());
        assert_eq!(names("es_AR, fr"), "Spanish (es-AR), French (fr)");
        for code in COMMON {
            assert!(language(code).contains('('), "no name for {code}");
            assert_eq!(code.parse::<Language>().unwrap().code(), code);
        }
    }
}
