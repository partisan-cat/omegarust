// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings page. Each choice works at once and is kept.

use gpui_kit::{
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, Textarea},
        radio::{Radio, RadioGroup},
        switch::Switch,
    },
    *,
};
use omegaq_core::customer::customer;

use crate::{
    commands::Command,
    editor::Editor,
    look::Look,
    settings::{Arrows, SIZES, TabKey},
    texts::{t, tw},
};

/// Where new versions are.
const NEWER: &str = "https://github.com/partisan-cat/omegarust/releases";

impl Editor {
    pub fn settings_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = self.look;
        let title = |key: &str| {
            div()
                .pt(px(22.))
                .pb_1()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t(key))
        };
        let line = |name: String, help: String, control: AnyElement| {
            div()
                .flex()
                .justify_between()
                .items_center()
                .gap_4()
                .py_2()
                .border_b_1()
                .border_color(look.border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(name)
                        .child(div().text_size(px(11.)).text_color(look.text3).child(help)),
                )
                .child(control)
        };
        let this = cx.entity().downgrade();
        let dark = Switch::new("dark")
            .checked(self.settings.dark)
            .accessibility_label(t("settings.dark"))
            .on_change({
                let this = this.clone();
                move |on, _, cx| {
                    this.update(cx, |this, cx| {
                        this.settings.dark = *on;
                        this.look = Look::new(*on);
                        this.look.apply(cx);
                        this.save_settings(cx);
                    })
                    .ok();
                }
            });
        let to_unconfirmed = Switch::new("to-unconfirmed")
            .checked(self.settings.to_unconfirmed)
            .accessibility_label(t("settings.to_unconfirmed"))
            .on_change({
                let this = this.clone();
                move |on, _, cx| {
                    this.update(cx, |this, cx| {
                        this.settings.to_unconfirmed = *on;
                        this.save_settings(cx);
                    })
                    .ok();
                }
            });
        let terms_in_matches = Switch::new("terms-in-matches")
            .checked(self.settings.terms_in_matches)
            .accessibility_label(t("settings.terms_in_matches"))
            .on_change({
                let this = this.clone();
                move |on, _, cx| {
                    this.update(cx, |this, cx| {
                        this.settings.terms_in_matches = *on;
                        this.save_settings(cx);
                        this.swap_terms();
                    })
                    .ok();
                }
            });
        let faces = Switch::new("faces")
            .checked(self.settings.faces)
            .accessibility_label(t("command.faces"))
            .on_change({
                let this = this.clone();
                move |on, _, cx| {
                    this.update(cx, |this, cx| {
                        this.settings.faces = *on;
                        this.save_settings(cx);
                    })
                    .ok();
                }
            });
        let spelling = Switch::new("spelling")
            .checked(self.settings.spelling)
            .accessibility_label(t("command.spelling"))
            .on_change({
                let this = this.clone();
                move |_, window, cx| {
                    this.update(cx, |this, cx| this.run(Command::Spelling, window, cx))
                        .ok();
                }
            });
        let web_pictures = Switch::new("web-pictures")
            .checked(self.settings.web_pictures == Some(true))
            .accessibility_label(t("shots.settings.web"))
            .on_change(cx.listener(|this, on: &bool, _, cx| {
                this.allow_web_pictures(*on, cx);
            }));
        let keep_pictures = Switch::new("keep-pictures")
            .checked(self.settings.keep_pictures)
            .accessibility_label(t("shots.settings.keep"))
            .on_change(cx.listener(|this, on: &bool, _, cx| {
                this.keep_web_pictures(*on, cx);
            }));
        let unconfirmed = RadioGroup::vertical("unconfirmed")
            .child(Radio::new("as-translated").label(t("settings.unconfirmed.translation")))
            .child(Radio::new("as-source").label(t("settings.unconfirmed.source")))
            .selected_index(Some(usize::from(self.settings.only_confirmed)))
            .on_change({
                let this = this.clone();
                move |i, _, cx| {
                    this.update(cx, |this, cx| {
                        this.settings.only_confirmed = *i == 1;
                        this.save_settings(cx);
                    })
                    .ok();
                }
            });
        let size = self.settings.text_size;
        let step = |id: &'static str, label: &'static str, name: String, by: f32| {
            Button::new(id)
                .small()
                .label(label)
                .accessibility_label(name)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let (least, most) = (f32::from(*SIZES.start()), f32::from(*SIZES.end()));
                    this.settings.text_size = (this.settings.text_size + by).clamp(least, most);
                    this.save_settings(cx);
                }))
        };
        let size = div()
            .flex()
            .items_center()
            .gap_2()
            .child(step("smaller", "−", t("settings.text_size.smaller"), -1.))
            .child(format!("{size}"))
            .child(step("larger", "+", t("settings.text_size.larger"), 1.));
        let tab = RadioGroup::vertical("tab-key")
            .child(Radio::new("side").label(t("settings.tab.side")))
            .child(Radio::new("segment").label(t("settings.tab.segment")))
            .selected_index(Some(usize::from(self.settings.tab == TabKey::Segment)))
            .on_change({
                let this = this.clone();
                move |i, _, cx| {
                    this.update(cx, |this, cx| {
                        this.settings.tab = if *i == 0 {
                            TabKey::Side
                        } else {
                            TabKey::Segment
                        };
                        this.save_settings(cx);
                    })
                    .ok();
                }
            });
        let arrows = RadioGroup::vertical("arrows")
            .child(Radio::new("read").label(t("settings.arrows.read")))
            .child(Radio::new("seen").label(t("settings.arrows.seen")))
            .selected_index(Some(usize::from(self.settings.arrows == Arrows::Seen)))
            .on_change(move |i, _, cx| {
                this.update(cx, |this, cx| {
                    this.settings.arrows = if *i == 0 { Arrows::Read } else { Arrows::Seen };
                    this.set_arrows(cx);
                    this.save_settings(cx);
                })
                .ok();
            });
        let notices = std::env::current_exe().ok();
        let notices = notices.and_then(|p| Some(p.parent()?.join("THIRD-PARTY.txt")));
        let about = div()
            .flex()
            .gap_2()
            .children(notices.filter(|p| p.is_file()).map(|path| {
                Button::new("notices")
                    .small()
                    .label(t("settings.notices"))
                    .on_click(move |_, _, cx| cx.open_with_system(&path))
            }))
            // a customer's comes from their server
            .children(customer().is_none().then(|| {
                Button::new("newer")
                    .small()
                    .label(t("settings.newer"))
                    .tooltip(NEWER)
                    .on_click(|_, _, cx| cx.open_url(NEWER))
            }));
        div()
            .size_full()
            .flex()
            .justify_center()
            .bg(look.editor)
            .child(
                div()
                    .id("settings")
                    .overflow_y_scroll()
                    .w(px(680.))
                    .px_2()
                    .pt_4()
                    .pb(px(60.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(t("command.settings")),
                            )
                            .child(
                                Button::new("done")
                                    .primary()
                                    .small()
                                    .label(t("settings.done"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.leave_settings(window, cx);
                                    })),
                            ),
                    )
                    .child(title("settings.general"))
                    .child(line(
                        t("settings.name"),
                        t("settings.name.help"),
                        div()
                            .w(px(220.))
                            .child(
                                Input::new(&self.name_box)
                                    .small()
                                    .aria_label(t("settings.name")),
                            )
                            .into_any_element(),
                    ))
                    .child(line(
                        t("settings.dark"),
                        String::new(),
                        dark.into_any_element(),
                    ))
                    .child(line(
                        t("settings.text_size"),
                        String::new(),
                        size.into_any_element(),
                    ))
                    .child(line(
                        t("library.folder"),
                        self.library().root().display().to_string(),
                        self.library_button(cx).into_any_element(),
                    ))
                    .child(title("settings.export"))
                    .child(line(
                        t("settings.unconfirmed"),
                        t("settings.unconfirmed.help"),
                        unconfirmed.into_any_element(),
                    ))
                    .child(title("settings.editing"))
                    .child(line(
                        t("settings.to_unconfirmed"),
                        t("settings.to_unconfirmed.help"),
                        to_unconfirmed.into_any_element(),
                    ))
                    .child(line(
                        t("settings.terms_in_matches"),
                        t("settings.terms_in_matches.help"),
                        terms_in_matches.into_any_element(),
                    ))
                    .child(line(
                        t("settings.tab"),
                        String::new(),
                        tab.into_any_element(),
                    ))
                    .child(line(
                        t("command.faces"),
                        t("settings.faces.help"),
                        faces.into_any_element(),
                    ))
                    .child(title("settings.spelling"))
                    .child(line(
                        t("command.spelling"),
                        t("settings.spelling.help"),
                        spelling.into_any_element(),
                    ))
                    .child(line(
                        t("settings.dictionaries"),
                        tw("settings.dictionaries.help", &[&self.dictionaries()]),
                        Button::new("add-dictionary")
                            .small()
                            .label(t("spelling.add"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_dictionary(window, cx);
                            }))
                            .into_any_element(),
                    ))
                    .child(title("settings.grammar"))
                    .children(
                        self.grammar_settings(cx)
                            .map(|(name, help, control)| line(name, help, control)),
                    )
                    .child(title("side.screenshots"))
                    .child(line(
                        t("shots.settings.web"),
                        t("shots.settings.web.help"),
                        web_pictures.into_any_element(),
                    ))
                    .child(line(
                        t("shots.settings.keep"),
                        t("shots.settings.keep.help"),
                        keep_pictures.into_any_element(),
                    ))
                    .child(title("settings.rtl"))
                    .child(line(
                        t("settings.arrows"),
                        t("settings.arrows.help"),
                        arrows.into_any_element(),
                    ))
                    .child(
                        div()
                            .py_2()
                            .text_size(px(16.))
                            .child(
                                Textarea::new(&self.sample)
                                    .aria_label(t("settings.arrows.try"))
                                    .text_right(),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(look.text3)
                                    .child(t("settings.arrows.try")),
                            ),
                    )
                    .child(title("settings.keys"))
                    .child(line(
                        t("command.keys"),
                        String::new(),
                        Button::new("keys")
                            .small()
                            .label(t("ribbon.keys"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.begin_keys(window, cx);
                            }))
                            .into_any_element(),
                    ))
                    .child(title("settings.about"))
                    .child(line(
                        tw("settings.version", &[&env!("CARGO_PKG_VERSION")]),
                        t("settings.licence"),
                        about.into_any_element(),
                    ))
                    .children(customer().map(|c| {
                        let source = env!("CARGO_PKG_REPOSITORY");
                        let made = tw("about.made_with", &[&env!("CARGO_PKG_VERSION"), &source]);
                        div()
                            .pt_2()
                            .text_size(px(11.))
                            .text_color(look.text3)
                            .child(made)
                            .child(div().pt_1().child(c.support.clone()))
                    }))
                    .children(self.pace.summary().map(|(n, ms)| {
                        div()
                            .pt_4()
                            .text_size(px(11.))
                            .text_color(look.text3)
                            .child(tw("settings.pace", &[&n, &format!("{ms:.1}")]))
                    })),
            )
    }
}
