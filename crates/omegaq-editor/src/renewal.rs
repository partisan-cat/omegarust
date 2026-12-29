// SPDX-License-Identifier: GPL-3.0-or-later
//! A newer version of the editor itself, which the server hands out. The person says when; the editor fetches it, looks at
//! its signature, puts it in its own place and starts again (`omegaq-net`).

use gpui_kit::{
    component::{Disableable as _, Sizable as _, button::Button, button::ButtonVariants as _},
    *,
};
use omegaq_core::{customer, update::Release};
use omegaq_net::{
    renewal::{fits, renew, start},
    update::takes_updates,
};

use crate::{
    editor::Editor,
    texts::{t, tw},
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the server hands out, if it is newer than this program.
#[derive(Default)]
pub struct Renewal {
    release: Option<Release>,
    /// It is being fetched and put in its place.
    busy: bool,
}

impl Editor {
    /// Finds out whether the server hands out a newer version. It says nothing if it does not.
    pub fn look_for_update(&mut self, cx: &mut Context<Self>) {
        let Some(server) = self.on_server.server() else {
            return;
        };
        if self.renewal.busy || !takes_updates() {
            return;
        }
        let asked = cx
            .background_executor()
            .spawn(async move { server.update() });
        cx.spawn(async move |this, cx| {
            let asked = asked.await;
            this.update(cx, |this, cx| {
                match asked {
                    Ok(release) => {
                        this.renewal.release =
                            release.filter(|r| r.is_for(customer::id(), VERSION));
                    }
                    // somebody has put something else on the server than whoever makes the programs has made
                    Err(e) if e.key.starts_with("update.") => this.say_bad(e.to_string(), cx),
                    Err(_) => {}
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn renew(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(release), Some(server)) = (&self.renewal.release, self.on_server.server()) else {
            return;
        };
        let release = release.clone();
        self.renewal.busy = true;
        let done = cx
            .background_executor()
            .spawn(async move { renew(&server, &release) });
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            this.update_in(cx, |this, window, cx| {
                this.renewal.busy = false;
                match done {
                    Ok(next) => {
                        // everything is written and closed before the new one opens it
                        this.close_everything(window, cx);
                        match start(next) {
                            Ok(()) => cx.quit(),
                            Err(e) => this.say_bad(e.to_string(), cx),
                        }
                    }
                    Err(e) => this.say_bad(e.to_string(), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The newer version, wherever people see it: nothing if there is none.
    pub fn newer_there(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = self.look;
        let release = self.renewal.release.as_ref()?;
        let fits = fits(release);
        let mut about = release.about.clone();
        if !fits {
            about = t("renewal.by_hand");
        }
        let button = Button::new("renew")
            .small()
            .primary()
            .label(t(if self.renewal.busy {
                "renewal.fetching"
            } else {
                "renewal.now"
            }))
            .disabled(self.renewal.busy)
            .on_click(cx.listener(|this, _, window, cx| this.renew(window, cx)));
        Some(
            div()
                .my_3()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(look.accent)
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tw("renewal.there", &[&release.version, &VERSION])),
                        )
                        .child(div().text_color(look.text2).child(about)),
                )
                .children(fits.then_some(button))
                .into_any_element(),
        )
    }
}
