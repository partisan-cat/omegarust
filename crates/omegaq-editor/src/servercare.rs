// SPDX-License-Identifier: GPL-3.0-or-later
//! The part of the server's page that is about the server itself, for administrators: its disk, its backups, and what
//! was taken away.

use std::time::Duration;

use gpui_kit::{
    component::{Disableable as _, Sizable as _, button::Button},
    *,
};
use omegaq_core::wire::{Backup, Disk, Gone, Happened, Health, Stores, Thing};
use omegaq_net::Server;

use crate::{
    editor::Editor,
    library::size,
    server::{Sure, Tab},
    texts::{t, tw},
    tmlist::moment,
};

/// How often it looks how far a backup is.
const LOOK: Duration = Duration::from_secs(2);

/// What is known of the server itself.
#[derive(Default)]
pub struct Care {
    pub health: Option<Health>,
    pub gone: Vec<Gone>,
    /// What went wrong lately.
    pub log: Vec<Happened>,
    /// The projects of a backup that somebody looks into.
    pub inside: Option<(i64, Vec<Gone>)>,
    /// It looks again by itself.
    waits: bool,
}

/// What is asked of the server.
fn read(s: &Server) -> omegaq_core::Result<(Health, Vec<Gone>, Vec<Happened>)> {
    Ok((
        s.get("/server")?,
        s.get("/server/taken-away")?,
        s.get("/server/log")?,
    ))
}

fn place_of(gone: &Gone) -> String {
    let sort = match gone.thing {
        Thing::Project => "projects",
        Thing::Tm | Thing::Terms => "library",
    };
    format!("/server/taken-away/{sort}/{}", gone.id)
}

impl Editor {
    pub fn read_care(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let then =
            |this: &mut Self, (health, gone, log), window: &mut Window, cx: &mut Context<Self>| {
                let care = &mut this.on_server.care;
                (care.health, care.gone, care.log) = (Some(health), gone, log);
                this.look_again(window, cx);
            };
        self.with_server(read, then, window, cx);
    }

    /// Looks again in a moment, as long as the server makes or reads a backup and the page is there.
    fn look_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let care = &mut self.on_server.care;
        let backups = care.health.as_ref().and_then(|h| h.backups.as_ref());
        let works = backups.is_some_and(|b| b.making || b.checking);
        let Some(server) = self.on_server.way_in() else {
            return;
        };
        let care = &mut self.on_server.care;
        if !works || care.waits || self.on_server.tab != Tab::Care {
            return;
        }
        care.waits = true;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(LOOK).await;
            let read = cx.background_executor().spawn(async move { read(&server) });
            let read = read.await;
            this.update_in(cx, |this, window, cx| {
                let care = &mut this.on_server.care;
                care.waits = false;
                // if the server is away, the next thing that somebody presses says so
                if let Ok((health, gone, log)) = read {
                    (care.health, care.gone, care.log) = (Some(health), gone, log);
                    this.look_again(window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Asks for something and shows how it is then.
    fn ask_care(
        &mut self,
        work: impl FnOnce(&Server) -> omegaq_core::Result<()> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let then = |this: &mut Self, (), window: &mut Window, cx: &mut Context<Self>| {
            this.read_care(window, cx);
        };
        self.with_server(work, then, window, cx);
    }

    fn look_into_backup(&mut self, made: i64, window: &mut Window, cx: &mut Context<Self>) {
        let care = &mut self.on_server.care;
        if care.inside.take().is_some_and(|(open, _)| open == made) {
            cx.notify();
            return;
        }
        self.with_server(
            move |s| s.get(&format!("/server/backups/{made}")),
            move |this, all, _, _| this.on_server.care.inside = Some((made, all)),
            window,
            cx,
        );
    }

    /// Puts a project of a backup beside those that are there.
    fn take_from_backup(
        &mut self,
        made: i64,
        id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_server(
            move |s| {
                let path = format!("/server/backups/{made}/projects/{id}");
                s.post::<omegaq_core::wire::Listed>(&path, &())
            },
            |this, new, _, cx| this.say(tw("care.is_back", &[&new.name]), cx),
            window,
            cx,
        );
    }

    fn delete_for_good(&mut self, gone: &Gone, window: &mut Window, cx: &mut Context<Self>) {
        let sure = Sure::ForGood(gone.thing != Thing::Project, gone.id);
        if self.is_sure(sure, cx) {
            let path = place_of(gone);
            self.ask_care(move |s| s.delete(&path), window, cx);
        }
    }

    pub fn care_there(&self, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let look = self.look;
        let Some(health) = &self.on_server.care.health else {
            return;
        };
        let fact = |name: String, said: String, bad: bool| {
            let color = if bad { look.warning } else { look.text };
            self.line()
                .child(
                    div()
                        .w(px(180.))
                        .flex_none()
                        .text_color(look.text2)
                        .child(name),
                )
                .child(div().flex_1().min_w_0().text_color(color).child(said))
                .into_any_element()
        };
        out.push(self.heading(t("care.server")).into_any_element());
        out.push(fact(
            t("care.program"),
            tw("care.program.is", &[&health.program, &moment(health.since)]),
            false,
        ));
        let bad: Vec<String> = health.trouble.iter().map(|w| trouble(w)).collect();
        let all_well = bad.is_empty();
        let said = if all_well {
            t("care.well")
        } else {
            bad.join(" ")
        };
        out.push(fact(t("care.state"), said, !all_well));
        let mut now = tw("care.now.is", &[&health.signed_in, &health.open]);
        if let Some(memory) = health.memory {
            now = format!("{now} {}", tw("care.memory", &[&size(memory)]));
        }
        out.push(fact(t("care.now"), now, false));
        self.editor_there(health.editor.as_deref(), out, cx);
        out.push(fact(t("care.folder"), health.data.clone(), false));
        let sizes = tw(
            "care.sizes",
            &[&size(health.projects), &size(health.library)],
        );
        out.push(fact(t("care.has"), sizes, false));
        let full = health.disk.total > 0 && health.disk.free <= health.disk.reserve;
        out.push(fact(t("care.disk"), room(health.disk), full));
        if full {
            out.push(self.warned(t("care.full")));
        }
        self.backups_there(health.backups.as_ref(), out, cx);
        self.gone_there(out, cx);
        self.log_there(out);
    }

    /// What went wrong lately, for whoever is asked what is the matter.
    fn log_there(&self, out: &mut Vec<AnyElement>) {
        let look = self.look;
        let log = &self.on_server.care.log;
        out.push(self.heading(t("care.log")).into_any_element());
        let help = if log.is_empty() {
            "care.log.none"
        } else {
            "care.log.help"
        };
        out.push(self.hint(t(help)).pb_2().into_any_element());
        for one in log {
            let when = div().w(px(130.)).flex_none().text_color(look.text2);
            let line = self.line().child(when.child(moment(one.at)));
            let said = div().flex_1().min_w_0().child(one.text.clone());
            out.push(line.child(said).into_any_element());
        }
    }

    /// The version of the editor that the server hands out.
    fn editor_there(&self, now: Option<&str>, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let look = self.look;
        let page = &self.on_server;
        let sure = page.sure == Some(Sure::NoUpdate);
        let said = match now {
            Some(version) => tw("care.editor.is", &[&version]),
            None => t("care.editor.none"),
        };
        out.push(
            self.line()
                .child(
                    div()
                        .w(px(180.))
                        .flex_none()
                        .text_color(look.text2)
                        .child(t("care.editor")),
                )
                .child(div().flex_1().min_w_0().child(said))
                .children(now.map(|_| {
                    Button::new("care-no-editor")
                        .xsmall()
                        .label(t(if sure {
                            "care.editor.stop.sure"
                        } else {
                            "care.editor.stop"
                        }))
                        .disabled(page.busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            if this.is_sure(Sure::NoUpdate, cx) {
                                this.ask_care(|s| s.delete("/update"), window, cx);
                            }
                        }))
                }))
                .child(
                    Button::new("care-editor")
                        .xsmall()
                        .label(t("care.editor.put"))
                        .tooltip(t("care.editor.put.help"))
                        .disabled(page.busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.put_editor_there(window, cx);
                        })),
                )
                .into_any_element(),
        );
    }

    /// Puts a version of the editor on the server, after looking whether everybody's editor would take it.
    fn put_editor_there(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let then = |this: &mut Self,
                    files: Vec<std::path::PathBuf>,
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            let Some(file) = files.into_iter().next() else {
                return;
            };
            let work = move |s: &Server| {
                omegaq_net::update::look_at(&file)?;
                s.send_file::<serde_json::Value>("/update", &file)
                    .map(|_| ())
            };
            let then = |this: &mut Self, (), window: &mut Window, cx: &mut Context<Self>| {
                this.say(t("care.editor.done"), cx);
                this.look_for_update(cx);
                this.read_care(window, cx);
            };
            this.with_server(work, then, window, cx);
        };
        self.ask_files(t("care.editor.put"), false, then, window, cx);
    }

    fn warned(&self, text: String) -> AnyElement {
        div()
            .py_1()
            .text_color(self.look.warning)
            .child(text)
            .into_any_element()
    }

    fn backups_there(
        &self,
        stores: Option<&Stores>,
        out: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let look = self.look;
        let page = &self.on_server;
        out.push(self.heading(t("care.backups")).into_any_element());
        let Some(stores) = stores else {
            out.push(self.warned(t("care.backups.none")));
            return;
        };
        out.push(
            div()
                .pb_2()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(self.hint(tw(
                    "care.backups.help",
                    &[&moment(stores.next), &stores.keep, &stores.folder],
                ))))
                .child(
                    Button::new("care-back-up")
                        .small()
                        .label(t(if stores.making {
                            "care.making"
                        } else {
                            "care.back_up"
                        }))
                        .disabled(page.busy || stores.making)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.ask_care(
                                |s| {
                                    s.post::<serde_json::Value>("/server/backups", &())
                                        .map(|_| ())
                                },
                                window,
                                cx,
                            );
                        })),
                )
                .into_any_element(),
        );
        if stores.beside {
            out.push(self.warned(t("care.beside")));
        }
        if let Some((at, no)) = &stores.failed {
            let why = omegaq_core::Error::from(no.clone());
            out.push(self.warned(tw("care.failed", &[&moment(*at), &why])));
        }
        if stores.all.is_empty() {
            let none = div()
                .text_color(look.text2)
                .child(t("care.backups.not_yet"));
            out.push(none.into_any_element());
        }
        for (i, one) in stores.all.iter().enumerate() {
            out.push(self.one_backup(i, one, stores.checking, cx));
            if let Some((_, all)) = page.care.inside.as_ref().filter(|(m, _)| *m == one.made) {
                for (n, project) in all.iter().enumerate() {
                    out.push(self.in_backup(n, one.made, project, cx));
                }
            }
        }
    }

    fn one_backup(
        &self,
        i: usize,
        one: &Backup,
        checking: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look;
        let made = one.made;
        let bad = !one.damaged.is_empty() || !one.trouble.is_empty();
        let state = if !one.damaged.is_empty() {
            tw("care.damaged", &[&one.damaged.join(", ")])
        } else if !one.trouble.is_empty() {
            tw("care.trouble", &[&one.trouble.join(", ")])
        } else {
            tw("care.good", &[&moment(one.checked)])
        };
        let has = tw("care.backup.has", &[&size(one.size), &size(one.new)]);
        let has = format!("{} · {has}", tw("care.projects", &[&one.projects]));
        self.line()
            .child(div().w(px(130.)).flex_none().child(moment(made)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_color(look.text2).child(has))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(if bad { look.warning } else { look.text3 })
                            .child(state),
                    ),
            )
            .child(
                Button::new(("care-check", i))
                    .xsmall()
                    .label(t(if checking {
                        "care.checking"
                    } else {
                        "care.check"
                    }))
                    .disabled(self.on_server.busy || checking)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let path = format!("/server/backups/{made}/check");
                        this.ask_care(
                            move |s| s.post::<serde_json::Value>(&path, &()).map(|_| ()),
                            window,
                            cx,
                        );
                    })),
            )
            .child(
                Button::new(("care-inside", i))
                    .xsmall()
                    .label(t("care.inside"))
                    .disabled(self.on_server.busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.look_into_backup(made, window, cx);
                    })),
            )
            .into_any_element()
    }

    fn in_backup(&self, n: usize, made: i64, project: &Gone, cx: &mut Context<Self>) -> AnyElement {
        let id = project.id;
        self.line()
            .pl(px(138.))
            .child(div().flex_1().min_w_0().child(self.named(project)))
            .child(
                Button::new(("care-from", n))
                    .xsmall()
                    .label(t("care.from"))
                    .tooltip(t("care.from.help"))
                    .disabled(self.on_server.busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.take_from_backup(made, id, window, cx);
                    })),
            )
            .into_any_element()
    }

    /// The name of something, with its languages and size.
    fn named(&self, one: &Gone) -> Div {
        let sort = t(match one.thing {
            Thing::Project => "care.project",
            Thing::Tm => "server.tm",
            Thing::Terms => "server.terms",
        });
        let codes = format!("{} > {}", one.source, one.targets.join(", "));
        let mut more = vec![sort, codes, size(one.size)];
        more.extend(one.removed.map(|at| tw("care.gone.at", &[&moment(at)])));
        div().child(one.name.clone()).child(
            div()
                .text_size(px(11.))
                .text_color(self.look.text3)
                .child(more.join(" · ")),
        )
    }

    fn gone_there(&self, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let page = &self.on_server;
        out.push(self.heading(t("care.gone")).into_any_element());
        let help = if page.care.gone.is_empty() {
            "care.gone.none"
        } else {
            "care.gone.help"
        };
        out.push(self.hint(t(help)).pb_2().into_any_element());
        for (i, one) in page.care.gone.iter().enumerate() {
            let sure = page.sure == Some(Sure::ForGood(one.thing != Thing::Project, one.id));
            let (back, good) = (place_of(one), one.clone());
            out.push(
                self.line()
                    .child(div().flex_1().min_w_0().child(self.named(one)))
                    .child(
                        Button::new(("care-back", i))
                            .xsmall()
                            .label(t("care.put_back"))
                            .disabled(page.busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let back = back.clone();
                                this.ask_care(
                                    move |s| s.post::<serde_json::Value>(&back, &()).map(|_| ()),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new(("care-delete", i))
                            .xsmall()
                            .label(t(if sure {
                                "care.delete.sure"
                            } else {
                                "care.delete"
                            }))
                            .disabled(page.busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.delete_for_good(&good, window, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
    }
}

/// What somebody should look at, in words.
fn trouble(what: &str) -> String {
    match what {
        "disk" => t("care.trouble.disk"),
        "backup" => t("care.trouble.backup"),
        "database" => t("care.trouble.database"),
        "forgetting" => t("care.trouble.forgetting"),
        // of a newer server
        _ => what.to_owned(),
    }
}

fn room(disk: Disk) -> String {
    if disk.total == 0 {
        t("care.disk.unknown")
    } else {
        tw(
            "care.disk.is",
            &[&size(disk.free), &size(disk.total), &size(disk.reserve)],
        )
    }
}
