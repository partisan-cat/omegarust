// SPDX-License-Identifier: GPL-3.0-or-later
//! The page before a project is open: a new project, or one from before.

use std::path::PathBuf;

use gpui_kit::{
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputState},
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
    work::{self, Work},
};

/// Languages to pick from; any other can be typed.
const COMMON: [&str; 50] = [
    "en", "en-US", "en-GB", "es", "es-ES", "es-AR", "es-MX", "es-419", "pt-BR", "pt-PT", "fr",
    "fr-CA", "de", "it", "nl", "ca", "gl", "eu", "da", "sv", "no", "fi", "is", "pl", "cs", "sk",
    "hu", "ro", "bg", "hr", "sr", "sl", "el", "tr", "ru", "uk", "ar", "he", "fa", "hi", "th", "vi",
    "id", "ms", "ja", "ko", "zh-CN", "zh-TW", "lt", "lv",
];

/// The new project being filled in.
pub struct NewProject {
    pub files: Vec<PathBuf>,
    pub name: Entity<InputState>,
    pub source: Entity<InputState>,
    pub targets: Entity<InputState>,
    /// Where it goes; `None`: beside its first document.
    pub path: Option<PathBuf>,
}

/// Turns "es-AR, fr" into languages.
fn languages(typed: &str) -> Result<Vec<Language>, omegaq_core::Error> {
    typed
        .split([',', ';', ' '])
        .filter(|c| !c.trim().is_empty())
        .map(str::parse)
        .collect()
}

/// The names of the languages typed, to see that they are the right ones.
fn names(typed: &str) -> String {
    match languages(typed) {
        Ok(all) => all
            .iter()
            .map(|l| language(l.code()))
            .collect::<Vec<_>>()
            .join(", "),
        Err(e) => e.to_string(),
    }
}

/// A name that any system takes for a file.
fn file_name(name: &str) -> String {
    let clean: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim_end_matches(['.', ' ']);
    format!(
        "{}.omegaq",
        if clean.is_empty() { "project" } else { clean }
    )
}

impl Editor {
    pub fn begin_new_project(
        &mut self,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut new =
            |placeholder: String| cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let project = NewProject {
            files: Vec::new(),
            name: new(t("new.name")),
            source: new(t("new.source.example")),
            targets: new(t("new.targets.example")),
            path: None,
        };
        project.name.update(cx, |s, cx| s.focus(window, cx));
        self.new_project = Some(project);
        self.new_files(files, window, cx);
        // what the documents did not say is as in the last project
        if let Some(new) = &self.new_project {
            for (state, last) in [
                (&new.source, &self.settings.source),
                (&new.targets, &self.settings.targets),
            ] {
                if state.read(cx).value().is_empty() {
                    state.update(cx, |s, cx| s.set_value(last.clone(), window, cx));
                }
            }
        }
        cx.notify();
    }

    /// Adds documents to the new project; what they say about their languages fills the empty boxes.
    fn new_files(&mut self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(new) = &mut self.new_project else {
            return;
        };
        for file in files {
            if new.files.contains(&file) {
                continue;
            }
            let (source, target) = work::languages_of(&file);
            // an English PO says that it is in English: nobody translates into that
            let known: Option<Language> = match &source {
                Some(source) => Some(source.clone()),
                None => self.settings.source.parse().ok(),
            };
            let target = target.filter(|t| known.as_ref().is_none_or(|s| !s.same_base(t)));
            let mut fill = |state: &Entity<InputState>, text: Option<String>| {
                if let Some(text) = text
                    && state.read(cx).value().is_empty()
                {
                    state.update(cx, |s, cx| s.set_value(text, window, cx));
                }
            };
            fill(
                &new.name,
                file.file_stem().map(|n| n.to_string_lossy().into_owned()),
            );
            fill(&new.source, source.map(|l| l.to_string()));
            fill(&new.targets, target.map(|l| l.to_string()));
            new.files.push(file);
        }
        cx.notify();
    }

    fn project_path(new: &NewProject, cx: &App) -> Option<PathBuf> {
        if new.path.is_some() {
            return new.path.clone();
        }
        let folder = new.files.first()?.parent()?;
        Some(folder.join(file_name(&new.name.read(cx).value())))
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(new) = &self.new_project else {
            return;
        };
        let name = new.name.read(cx).value().trim().to_owned();
        let source = languages(&new.source.read(cx).value());
        let targets = languages(&new.targets.read(cx).value());
        let path = Self::project_path(new, cx);
        let files = new.files.clone();
        let (Some(source), Some(targets)) = (self.tell(source, cx), self.tell(targets, cx)) else {
            return;
        };
        let missing = if files.is_empty() {
            Some("new.missing.files")
        } else if name.is_empty() {
            Some("new.missing.name")
        } else if source.len() != 1 {
            Some("new.missing.source")
        } else if targets.is_empty() {
            Some("new.missing.targets")
        } else {
            None
        };
        if let Some(missing) = missing {
            return self.say_bad(t(missing), cx);
        }
        let (Some(path), Some(source)) = (path, source.first()) else {
            return;
        };
        let person = self.settings.person();
        let done = Work::create(&path, &name, source, &targets, &person, &files);
        if let Some(work) = self.tell(done, cx) {
            self.settings.source = source.to_string();
            let targets: Vec<&str> = targets.iter().map(Language::code).collect();
            self.settings.targets = targets.join(", ");
            self.start_work(work, window, cx);
        }
    }

    pub fn start_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = self.look;
        let inside = if self.new_project.is_some() {
            self.new_form(window, cx).into_any_element()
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
                                    .text_size(px(24.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(t("app.title")),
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
                    )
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

    fn new_form(&self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = self.look;
        let Some(new) = &self.new_project else {
            return div();
        };
        let field = |name: String| {
            div()
                .pt_3()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_color(look.text2).child(name))
        };
        let hint = |text: String| div().text_size(px(11.)).text_color(look.text3).child(text);
        // a list to pick from, which writes into the box
        let pick = |id: &'static str, state: &Entity<InputState>, several: bool| {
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
        };
        let files = new.files.iter().enumerate().map(|(i, file)| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .py(px(2.))
                .border_b_1()
                .border_color(look.border)
                .child(
                    file.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                )
                .child(
                    Button::new(("remove", i))
                        .ghost()
                        .xsmall()
                        .label(t("new.files.remove"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(new) = &mut this.new_project {
                                new.files.remove(i);
                            }
                            cx.notify();
                        })),
                )
        });
        let files: Vec<_> = files.collect();
        let place = Self::project_path(new, cx).map(|p| p.display().to_string());
        div()
            .child(
                field(t("new.files")).children(files).child(
                    div().flex().child(
                        Button::new("add-files")
                            .small()
                            .label(t("start.files.add"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ask_files(
                                    t("start.files.add"),
                                    true,
                                    |this, files, window, cx| this.new_files(files, window, cx),
                                    window,
                                    cx,
                                );
                            })),
                    ),
                ),
            )
            .child(field(t("new.name")).child(Input::new(&new.name).aria_label(t("new.name"))))
            .child(
                field(t("new.source"))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .child(Input::new(&new.source).aria_label(t("new.source")))
                            .child(pick("pick-source", &new.source, false)),
                    )
                    .child(hint(names(&new.source.read(cx).value()))),
            )
            .child(
                field(t("new.targets"))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .child(Input::new(&new.targets).aria_label(t("new.targets")))
                            .child(pick("pick-targets", &new.targets, true)),
                    )
                    .child(hint(names(&new.targets.read(cx).value()))),
            )
            .child(
                field(t("new.place"))
                    .when_some(place, |d, place| {
                        d.child(
                            div()
                                .flex()
                                .gap_2()
                                .items_center()
                                .child(div().min_w_0().child(place))
                                .child(
                                    Button::new("place")
                                        .small()
                                        .label(t("new.place.change"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.change_place(window, cx);
                                        })),
                                ),
                        )
                    })
                    .child(hint(t("new.place.help"))),
            )
            .child(
                div()
                    .pt_4()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("create")
                            .primary()
                            .label(t("new.create"))
                            .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
                    )
                    .child(
                        Button::new("cancel")
                            .label(t("new.cancel"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_project = None;
                                this.focus.focus(window, cx);
                                cx.notify();
                            })),
                    ),
            )
    }

    fn change_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let place = self
            .new_project
            .as_ref()
            .and_then(|new| Self::project_path(new, cx));
        let Some(place) = place else {
            return;
        };
        let folder = place.parent().map(PathBuf::from).unwrap_or_default();
        let name = file_name(&place.file_stem().unwrap_or_default().to_string_lossy());
        self.ask_new_file(
            &folder,
            &name,
            |this, path, _, cx| {
                if let Some(new) = &mut this.new_project {
                    new.path = Some(path.with_extension("omegaq"));
                }
                cx.notify();
            },
            window,
            cx,
        );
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

    #[test]
    fn names_that_can_be_files() {
        assert_eq!(file_name(" a: b/c? "), "a_ b_c_.omegaq");
        assert_eq!(file_name("..."), "project.omegaq");
        assert_eq!(file_name("Juego 2"), "Juego 2.omegaq");
    }
}
