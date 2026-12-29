// SPDX-License-Identifier: GPL-3.0-or-later
//! The commands above the grid: tabs, over groups of buttons.

use gpui_kit::{
    component::{Icon, tooltip::Tooltip},
    prelude::FluentBuilder as _,
    *,
};

use omegaq_core::Face;

use crate::{commands::Command, editor::Editor, layout::Pane, texts::t};

/// A group: its name among the texts, and its commands. The first `big` ones get a large button each, the others are
/// in columns of three.
struct Group {
    name: &'static str,
    big: usize,
    commands: &'static [Command],
}

const TABS: [(&str, &[Group]); 4] = [
    (
        "tab.home",
        &[
            Group {
                name: "group.confirm",
                big: 1,
                commands: &[
                    Command::Confirm,
                    Command::NextUnconfirmed,
                    Command::TakeBack,
                    Command::DiscardDraft,
                ],
            },
            Group {
                name: "group.navigate",
                big: 0,
                commands: &[Command::Previous, Command::Next, Command::GoTo],
            },
            Group {
                name: "group.translation",
                big: 0,
                commands: &[
                    Command::Pick,
                    Command::NextTag,
                    Command::EditTag,
                    Command::CopySource,
                    Command::Clear,
                    Command::Undo,
                ],
            },
            Group {
                name: "group.face",
                big: 0,
                commands: &[Command::Bold, Command::Italic, Command::Underline],
            },
            Group {
                name: "group.matches",
                big: 0,
                commands: &[
                    Command::Concordance,
                    Command::Pretranslate,
                    Command::Memories,
                ],
            },
            Group {
                name: "group.terms",
                big: 0,
                commands: &[Command::NewTerm, Command::QuickTerm, Command::TermBases],
            },
            Group {
                name: "group.quality",
                big: 1,
                commands: &[Command::Quality],
            },
            Group {
                name: "group.find",
                big: 0,
                commands: &[
                    Command::Find,
                    Command::Replace,
                    Command::FindNext,
                    Command::Filter,
                ],
            },
            Group {
                name: "group.segments",
                big: 0,
                commands: &[Command::Join, Command::Split, Command::Lock],
            },
            Group {
                name: "group.export",
                big: 1,
                commands: &[Command::Export],
            },
        ],
    ),
    (
        "tab.review",
        &[
            Group {
                name: "group.tracking",
                big: 1,
                commands: &[
                    Command::TrackChanges,
                    Command::ShowChanges,
                    Command::NextChange,
                ],
            },
            Group {
                name: "group.changes",
                big: 2,
                commands: &[
                    Command::Accept,
                    Command::Reject,
                    Command::AcceptSegment,
                    Command::RejectSegment,
                    Command::AcceptDocument,
                    Command::RejectDocument,
                ],
            },
            Group {
                name: "group.highlight",
                big: 0,
                commands: &[
                    Command::Highlight1,
                    Command::Highlight2,
                    Command::Highlight3,
                    Command::Highlight4,
                    Command::Highlight5,
                    Command::NoHighlight,
                ],
            },
            Group {
                name: "group.lqa",
                big: 1,
                commands: &[Command::AddLqaError, Command::Lqa, Command::Corrections],
            },
            Group {
                name: "group.queries",
                big: 1,
                commands: &[Command::AskQuery, Command::Queries, Command::QuerySheet],
            },
            Group {
                name: "group.screenshots",
                big: 1,
                commands: &[
                    Command::Screenshots,
                    Command::PasteScreenshot,
                    Command::ScreenshotSetup,
                ],
            },
            Group {
                name: "group.review_files",
                big: 0,
                commands: &[
                    Command::ExportReview,
                    Command::ImportReview,
                    Command::Kits,
                    Command::TwoVersions,
                    Command::Compare,
                ],
            },
        ],
    ),
    (
        "tab.view",
        &[
            Group {
                name: "group.grid",
                big: 0,
                commands: &[
                    Command::ShortTags,
                    Command::Faces,
                    Command::SidePane,
                    Command::OtherLanguages,
                    Command::MatchColumn,
                    Command::FilterBar,
                    Command::Spelling,
                    Command::FixSource,
                ],
            },
            Group {
                name: "group.views",
                big: 0,
                commands: &[Command::NewView, Command::RenewView, Command::Views],
            },
            Group {
                name: "group.window",
                big: 0,
                commands: &[
                    Command::Panes,
                    Command::Keys,
                    Command::Palette,
                    Command::Settings,
                    Command::Look,
                    Command::Ribbon,
                ],
            },
        ],
    ),
    (
        "tab.project",
        &[
            Group {
                name: "group.project",
                big: 0,
                commands: &[
                    Command::NewProject,
                    Command::OpenProject,
                    Command::CloseProject,
                ],
            },
            Group {
                name: "group.documents",
                big: 1,
                commands: &[
                    Command::Home,
                    Command::AddDocuments,
                    Command::Update,
                    Command::Slices,
                    Command::Actions,
                    Command::Export,
                    Command::ExportTo,
                    Command::ExportAll,
                    Command::MarkTags,
                    Command::Pseudo,
                ],
            },
            Group {
                name: "group.matches",
                big: 0,
                commands: &[
                    Command::Memories,
                    Command::Analyse,
                    Command::Pretranslate,
                    Command::Align,
                    Command::ReplaceInTms,
                ],
            },
            Group {
                name: "group.library",
                big: 1,
                commands: &[
                    Command::Library,
                    Command::Server,
                    Command::MyAssignments,
                    Command::Dashboard,
                    Command::Progress,
                ],
            },
            Group {
                name: "group.terms_and_quality",
                big: 0,
                commands: &[
                    Command::TermBases,
                    Command::Quality,
                    Command::Checks,
                    Command::Limits,
                    Command::ExtractTerms,
                ],
            },
        ],
    ),
];

/// All groups: the tab, the name, and the commands.
pub fn groups() -> impl Iterator<Item = (&'static str, &'static str, &'static [Command])> {
    let tabs = TABS.iter();
    tabs.flat_map(|(tab, groups)| groups.iter().map(move |g| (*tab, g.name, g.commands)))
}

impl Editor {
    pub fn ribbon(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = self.look;
        let shown = self.settings.ribbon;
        let tabs = TABS.iter().enumerate().map(|(i, (name, _))| {
            let on = i == self.tab;
            div()
                .id(("tab", i))
                .role(gpui_kit::Role::Tab)
                .aria_label(t(name))
                .aria_selected(on)
                .px_3()
                .pt(px(5.))
                .pb(px(3.))
                .border_b_2()
                .border_color(if on && shown { look.accent } else { look.panel })
                .text_color(if on { look.text } else { look.text2 })
                .hover(|d| d.text_color(look.text))
                .cursor_pointer()
                .child(t(name))
                // on the press: a hand that moves a little between press and release still chooses
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        if e.click_count == 2 {
                            this.settings.ribbon = !this.settings.ribbon;
                            this.save_settings(cx);
                        } else {
                            this.tab = i;
                            if !this.settings.ribbon {
                                this.settings.ribbon = true;
                                this.save_settings(cx);
                            }
                        }
                        cx.notify();
                    }),
                )
        });
        let tabs: Vec<_> = tabs.collect();
        let groups = TABS
            .get(self.tab)
            .map(|(_, groups)| *groups)
            .unwrap_or_default();
        let groups: Vec<_> = groups.iter().map(|g| self.group(g, cx)).collect();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .bg(look.panel)
            .child(
                div()
                    .flex()
                    .px_1()
                    .border_b_1()
                    .border_color(look.border)
                    .children(tabs),
            )
            .when(shown, |d| {
                d.child(
                    div()
                        .flex()
                        .overflow_hidden()
                        .h(px(92.))
                        .py_1()
                        .border_b_1()
                        .border_color(look.border)
                        .children(groups),
                )
            })
    }

    fn group(&self, group: &Group, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = self.look;
        let (big, small) = group.commands.split_at(group.big.min(group.commands.len()));
        let big: Vec<_> = big.iter().map(|&c| self.big_button(c, cx)).collect();
        let columns: Vec<_> = small
            .chunks(3)
            .map(|column| {
                div()
                    .flex()
                    .flex_col()
                    .children(column.iter().map(|&c| self.button(c, cx)))
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .justify_between()
            .px_1()
            .border_r_1()
            .border_color(look.border)
            .child(div().flex().children(big).children(columns))
            .child(
                div()
                    .text_center()
                    .text_size(px(11.))
                    .text_color(look.text3)
                    .child(t(group.name)),
            )
    }

    fn whether_on(&self, command: Command, cx: &App) -> bool {
        let face = || self.face_now(cx);
        match command {
            Command::ShortTags => self.settings.short_tags,
            Command::Faces => self.settings.faces,
            Command::Bold => face().has(Face::BOLD),
            Command::Italic => face().has(Face::ITALIC),
            Command::Underline => face().has(Face::UNDERLINED),
            Command::SidePane => self.settings.side,
            Command::OtherLanguages => self.settings.layout.place(Pane::Languages).is_some(),
            Command::MatchColumn => self.settings.match_column,
            Command::FilterBar => self.settings.filter,
            Command::Spelling => self.settings.spelling,
            Command::ShowChanges => self.settings.changes,
            Command::TrackChanges => self.open.as_ref().is_some_and(|o| o.work.tracks()),
            Command::Ribbon => self.settings.ribbon,
            Command::FixSource => self.open.as_ref().is_some_and(|o| o.fixing),
            _ => false,
        }
    }

    fn base(&self, command: Command, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = self.look;
        let key = command.key_shown(&self.settings);
        let tip = if key.is_empty() {
            command.label()
        } else {
            format!("{} ({key})", command.label())
        };
        let on = self.whether_on(command, cx);
        div()
            .id(command.name())
            .role(gpui_kit::Role::Button)
            .aria_label(command.label())
            .flex()
            .items_center()
            .rounded(px(4.))
            .border_1()
            .border_color(if on { look.accent } else { look.panel })
            .when(on, |d| d.bg(look.selected))
            .hover(|d| d.bg(look.raised))
            .active(|d| d.bg(look.selected))
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            // the text box keeps the cursor
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, _, window, cx| this.run(command, window, cx)))
    }

    fn button(&self, command: Command, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = self.look;
        self.base(command, cx)
            .h(px(20.))
            .px_1()
            .gap(px(6.))
            .child(match command.highlight() {
                // the colour it marks with
                Some(n) => div()
                    .size(px(14.))
                    .rounded(px(2.))
                    .bg(look.highlights[usize::from(n - 1)]),
                None => div().child(
                    Icon::empty()
                        .path(command.icon())
                        .size(px(14.))
                        .text_color(look.text2),
                ),
            })
            .child(div().whitespace_nowrap().child(command.short()))
    }

    fn big_button(&self, command: Command, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = self.look;
        self.base(command, cx)
            .flex_col()
            .justify_center()
            .h(px(60.))
            .min_w(px(64.))
            .px_2()
            .gap_1()
            .child(
                Icon::empty()
                    .path(command.icon())
                    .size(px(22.))
                    .text_color(look.accent),
            )
            .child(command.short())
    }
}

#[cfg(test)]
mod tests {
    // not the toolkit's macro of that name
    use core::prelude::v1::test;

    use super::*;

    /// No command is only in the keyboard: each is somewhere in the ribbon.
    #[test]
    fn every_command_has_a_button() {
        for command in Command::all() {
            let there = TABS
                .iter()
                .flat_map(|(_, groups)| groups.iter())
                .any(|g| g.commands.contains(&command));
            assert!(there, "{command:?}");
        }
    }
}
