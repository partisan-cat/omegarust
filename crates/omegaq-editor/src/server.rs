// SPDX-License-Identifier: GPL-3.0-or-later
//! OmegaQ's server, from the editor: which one it is, signing in, and what the person does there. How it looks is in
//! `serverpage.rs`.

use std::path::Path;

use gpui_kit::{
    component::input::{InputEvent, InputState},
    *,
};
use omegaq_core::{
    Error, Language, Result,
    wire::{
        Assignment, Given, Line, Listed, NewPassword, Opened, Part, Person, Rows, Rules, SignIn,
        SignedIn, Team,
    },
};
use omegaq_net::{Found, Place, Server, look};

use crate::{
    comparison::when,
    editor::Editor,
    texts::{t, tw},
};

/// Where the computer keeps the sign-in.
const STORE: &str = "omegaq:server";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Projects,
    People,
    Book,
}

/// Something that is only done when it is pressed twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sure {
    TakeAway(i64),
    NewPassword(i64),
    Forget,
}

/// The boxes of the page.
pub struct Boxes {
    pub address: Entity<InputState>,
    pub user: Entity<InputState>,
    pub password: Entity<InputState>,
    pub new: Entity<InputState>,
    pub again: Entity<InputState>,
    /// Of a new person.
    pub person: [Entity<InputState>; 3],
    pub deadline: Entity<InputState>,
    /// Enter does what the button beside a box does.
    _entered: Vec<Subscription>,
}

/// The assignment that is being filled in.
#[derive(Clone, Debug, Default)]
pub struct Giving {
    pub person: Option<i64>,
    pub part: Option<Part>,
    pub language: Option<Language>,
    pub document: Option<i64>,
    pub slice: Option<String>,
}

#[derive(Default)]
pub struct OnServer {
    pub boxes: Option<Boxes>,
    /// It has answered for the first time, and the person compares its fingerprint.
    pub found: Option<Found>,
    server: Option<Server>,
    pub person: Option<Person>,
    /// The person chooses another password.
    pub changing: bool,
    /// Something is asked for; nothing else is pressed meanwhile.
    pub busy: bool,
    pub tab: Tab,
    pub projects: Vec<Listed>,
    pub opened: Option<Opened>,
    pub team: Option<Team>,
    pub giving: Giving,
    /// The segments of a document that somebody looks at: its name and its language.
    pub shown: Option<(String, Language, Rows)>,
    pub people: Vec<Person>,
    pub kind: omegaq_core::wire::Kind,
    /// A password that the person has to tell somebody.
    pub given: Option<Given>,
    pub book: Vec<Line>,
    pub sure: Option<Sure>,
}

impl OnServer {
    pub fn person_name(&self, id: i64) -> String {
        let of = |all: &[Person]| all.iter().find(|p| p.id == id).map(|p| p.name.clone());
        let team = self.team.as_ref().and_then(|t| of(&t.people));
        team.or_else(|| of(&self.people))
            .unwrap_or_else(|| id.to_string())
    }
}

impl Editor {
    pub fn begin_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.on_server.boxes.is_none() {
            let mut plain = |hint: String, value: &str| {
                let value = value.to_owned();
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(hint)
                        .default_value(value)
                })
            };
            let address = plain(t("server.address.hint"), &self.settings.server.address);
            let user = plain(t("server.user"), &self.settings.server_user);
            let person = [
                plain(t("server.person.name"), ""),
                plain(t("server.user"), ""),
                plain(t("server.person.email"), ""),
            ];
            let deadline = plain(t("server.give.deadline.hint"), "");
            let mut secret = |hint: String| {
                cx.new(|cx| InputState::new(window, cx).placeholder(hint).masked(true))
            };
            let password = secret(t("server.password"));
            let new = secret(t("server.password.new"));
            let again = secret(t("server.password.again"));
            let mut on_enter =
                |of: &Entity<InputState>, does: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                    cx.subscribe_in(of, window, move |this, _, e: &InputEvent, window, cx| {
                        if matches!(e, InputEvent::PressEnter { .. }) && !this.on_server.busy {
                            does(this, window, cx);
                        }
                    })
                };
            let entered = vec![
                on_enter(&address, Self::look_for_server),
                on_enter(&password, |this, window, cx| {
                    if this.on_server.person.is_none() {
                        this.sign_in_at_server(window, cx);
                    }
                }),
                on_enter(&again, Self::choose_password),
            ];
            self.on_server.boxes = Some(Boxes {
                address,
                user,
                password,
                new,
                again,
                _entered: entered,
                person,
                deadline,
            });
        }
        self.on_server.given = None;
        let first = self.settings.server.address.is_empty();
        if let Some(boxes) = &self.on_server.boxes
            && self.on_server.person.is_none()
        {
            let first = if first {
                &boxes.address
            } else {
                &boxes.password
            };
            first.update(cx, |b, cx| b.focus(window, cx));
        }
        if self.on_server.server.is_none() && !self.settings.server.address.is_empty() {
            self.sign_in_again(window, cx);
        } else if self.on_server.person.is_some() {
            self.read_server(window, cx);
        }
    }

    /// Does something with the server beside the window, and then something with the answer.
    pub fn with_server<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&Server) -> Result<T> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self.on_server.server.clone() else {
            return;
        };
        self.beside(move || work(&server), then, window, cx);
    }

    fn beside<T: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        (self.on_server.busy, self.on_server.sure) = (true, None);
        let done = cx.background_executor().spawn(async move { work() });
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            this.update_in(cx, |this, window, cx| {
                this.on_server.busy = false;
                match done {
                    Ok(done) => then(this, done, window, cx),
                    Err(e) => this.server_said_no(e, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn server_said_no(&mut self, e: Error, cx: &mut Context<Self>) {
        match e.key {
            "server.sign_in" => self.leave_server(cx),
            "server.new_password" => self.on_server.changing = true,
            _ => {}
        }
        self.say_bad(e.to_string(), cx);
    }

    // ------------------------------------------------------------------ which server

    /// Asks the server at the address that was typed who it is.
    pub fn look_for_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(boxes) = &self.on_server.boxes else {
            return;
        };
        let typed = boxes.address.read(cx).value().to_string();
        let then = |this: &mut Self, found: Found, window: &mut Window, cx: &mut Context<Self>| {
            if found.0.fingerprint().is_some() {
                this.on_server.found = Some(found);
            } else {
                this.accept_server(found, window, cx);
            }
        };
        self.beside(move || look(&typed), then, window, cx);
    }

    /// The person has compared the fingerprint, or an authority has said who it is.
    pub fn accept_server(&mut self, found: Found, window: &mut Window, cx: &mut Context<Self>) {
        self.on_server.found = None;
        let server = Server::new(found.0.clone(), "");
        let Some(server) = self.tell(server, cx) else {
            return;
        };
        self.on_server.server = Some(server);
        self.settings.server = found.0;
        self.save_settings(cx);
        if let Some(boxes) = &self.on_server.boxes {
            boxes.user.update(cx, |user, cx| user.focus(window, cx));
        }
    }

    /// Forgets the server and who was signed in.
    pub fn forget_server(&mut self, cx: &mut Context<Self>) {
        self.leave_server(cx);
        self.on_server.server = None;
        self.settings.server = Place::default();
        self.save_settings(cx);
    }

    // ------------------------------------------------------------------ signing in

    /// With what the computer has kept of the last time.
    fn sign_in_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.settings.server.clone();
        let kept = cx.read_credentials(STORE);
        self.on_server.busy = true;
        cx.spawn_in(window, async move |this, cx| {
            // a computer without such a store has nothing
            let kept = kept.await.ok().flatten();
            let token = kept.and_then(|(_, token)| String::from_utf8(token).ok());
            let token = token.unwrap_or_default();
            this.update_in(cx, |this, window, cx| {
                this.on_server.busy = false;
                let server = Server::new(place, &token);
                this.on_server.server = this.tell(server, cx);
                if !token.is_empty() {
                    let ask = |s: &Server| s.get::<Person>("/me");
                    this.with_server(ask, Self::is_in, window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn is_in(&mut self, person: Person, window: &mut Window, cx: &mut Context<Self>) {
        self.on_server.changing = person.new_password;
        self.on_server.tab = Tab::default();
        self.on_server.person = Some(person);
        if !self.on_server.changing {
            self.read_server(window, cx);
        }
    }

    pub fn sign_in_at_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(boxes), Some(server)) = (&self.on_server.boxes, &self.on_server.server) else {
            return;
        };
        let mut server = server.clone();
        let asked = SignIn {
            user: boxes.user.read(cx).value().trim().to_owned(),
            password: boxes.password.read(cx).value().to_string(),
            device: tw("server.device", &[&std::env::consts::OS]),
        };
        // a password that was given has to be typed once only
        if let Some(given) = &self.on_server.boxes {
            given
                .password
                .update(cx, |p, cx| p.set_value("", window, cx));
        }
        self.settings.server_user.clone_from(&asked.user);
        self.save_settings(cx);
        let old = asked.password.clone();
        let work = move || {
            let said = server.sign_in(&asked)?;
            Ok((server, said))
        };
        let then = move |this: &mut Self,
                         (server, said): (Server, SignedIn),
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            let person = match said {
                SignedIn::Token { person, .. } => person,
                SignedIn::Needs { what } => {
                    return this.say_bad(tw("server.needs", &[&what]), cx);
                }
            };
            let kept = cx.write_credentials(STORE, &person.user, server.token().as_bytes());
            cx.spawn(async move |this, cx| {
                if kept.await.is_err() {
                    this.update(cx, |this: &mut Self, cx| this.say(t("online.not_kept"), cx))
                        .ok();
                }
            })
            .detach();
            this.on_server.server = Some(server);
            if person.new_password
                && let Some(boxes) = &this.on_server.boxes
            {
                boxes
                    .password
                    .update(cx, |p, cx| p.set_value(old, window, cx));
                boxes.new.update(cx, |p, cx| p.focus(window, cx));
            }
            this.is_in(person, window, cx);
        };
        self.beside(work, then, window, cx);
    }

    pub fn choose_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(boxes) = &self.on_server.boxes else {
            return;
        };
        let read = |b: &Entity<InputState>| b.read(cx).value().to_string();
        let asked = NewPassword {
            old: read(&boxes.password),
            new: read(&boxes.new),
        };
        if asked.new != read(&boxes.again) {
            return self.say_bad(t("server.password.not_same"), cx);
        }
        let work = move |s: &Server| {
            let _: serde_json::Value = s.post("/me/password", &asked)?;
            s.get::<Person>("/me")
        };
        let then = |this: &mut Self, person, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(boxes) = &this.on_server.boxes {
                for one in [&boxes.password, &boxes.new, &boxes.again] {
                    one.update(cx, |p, cx| p.set_value("", window, cx));
                }
            }
            this.is_in(person, window, cx);
            this.say(t("server.password.done"), cx);
        };
        self.with_server(work, then, window, cx);
    }

    /// Nobody is signed in any more, as far as this computer goes.
    fn leave_server(&mut self, cx: &mut Context<Self>) {
        let old = std::mem::take(&mut self.on_server);
        self.on_server = OnServer {
            boxes: old.boxes,
            server: Server::new(self.settings.server.clone(), "").ok(),
            ..OnServer::default()
        };
        let gone = cx.delete_credentials(STORE);
        cx.background_executor()
            .spawn(async move {
                gone.await.ok();
            })
            .detach();
        cx.notify();
    }

    pub fn sign_out_of_server(&mut self, cx: &mut Context<Self>) {
        if let Some(server) = self.on_server.server.clone() {
            // here it is over in any case
            cx.background_executor()
                .spawn(async move {
                    let _: Result<serde_json::Value> = server.post("/sign-out", &());
                })
                .detach();
        }
        self.leave_server(cx);
    }

    // ------------------------------------------------------------------ what is there

    /// Reads the part of the page that is shown.
    pub fn read_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.on_server.tab {
            Tab::Projects => self.with_server(
                |s| s.get::<Vec<Listed>>("/projects"),
                |this, all, window, cx| {
                    let open = this.on_server.opened.as_ref().map(|o| o.about.id);
                    let open = open.filter(|id| all.iter().any(|p| p.id == *id));
                    this.on_server.projects = all;
                    match open {
                        Some(id) => this.open_on_server(id, window, cx),
                        None => (this.on_server.opened, this.on_server.team) = (None, None),
                    }
                },
                window,
                cx,
            ),
            Tab::People => self.with_server(
                |s| s.get::<Vec<Person>>("/people"),
                |this, all, _, _| this.on_server.people = all,
                window,
                cx,
            ),
            Tab::Book => self.with_server(
                |s| {
                    Ok((
                        s.get::<Vec<Line>>("/book")?,
                        s.get::<Vec<Person>>("/people")?,
                    ))
                },
                |this, (book, people), _, _| {
                    (this.on_server.book, this.on_server.people) = (book, people);
                },
                window,
                cx,
            ),
        }
    }

    /// Shows a project: its documents, and for a manager who works in it.
    pub fn open_on_server(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let work = move |s: &Server| {
            let opened: Opened = s.get(&format!("/projects/{id}"))?;
            if !opened.about.manager {
                return Ok((opened, None, Vec::new()));
            }
            let team: Team = s.get(&format!("/projects/{id}/team"))?;
            Ok((opened, Some(team), s.get("/people")?))
        };
        let then = |this: &mut Self,
                    (opened, team, people): (Opened, _, _),
                    _: &mut Window,
                    _: &mut Context<Self>| {
            let page = &mut this.on_server;
            if page
                .opened
                .as_ref()
                .is_none_or(|o| o.about.id != opened.about.id)
            {
                page.giving = Giving::default();
            }
            (page.opened, page.team, page.people) = (Some(opened), team, people);
            page.shown = None;
        };
        self.with_server(work, then, window, cx);
    }

    fn put_there(&mut self, file: &Path, gone: bool, window: &mut Window, cx: &mut Context<Self>) {
        let file = file.to_path_buf();
        let work = move |s: &Server| {
            let sent = s.send_file::<Listed>("/projects", &file);
            if gone {
                let _ = std::fs::remove_file(&file);
            }
            sent
        };
        let then = |this: &mut Self, new: Listed, window: &mut Window, cx: &mut Context<Self>| {
            this.say(tw("server.project.there", &[&new.name]), cx);
            let id = new.id;
            this.on_server.projects.insert(0, new);
            this.open_on_server(id, window, cx);
        };
        self.with_server(work, then, window, cx);
    }

    /// Puts a copy of the open project on the server.
    pub fn put_open_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_typed(cx);
        let Some(o) = &self.open else {
            return;
        };
        let to = std::env::temp_dir().join(format!("omegaq-{}.sent", std::process::id()));
        let _ = std::fs::remove_file(&to);
        let done = o.work.copy_to(&to);
        if self.tell(done, cx).is_some() {
            self.put_there(&to, true, window, cx);
        }
    }

    pub fn put_project_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let then = |this: &mut Self,
                    files: Vec<std::path::PathBuf>,
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            if let Some(file) = files.first() {
                this.put_there(file, false, window, cx);
            }
        };
        self.ask_files(t("server.project.file"), false, then, window, cx);
    }

    /// Fetches a copy of the project that is shown.
    pub fn copy_from_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(about) = self.on_server.opened.as_ref().map(|o| o.about.clone()) else {
            return;
        };
        let name = format!("{}.omegaq", omegaq_core::files::file_name(&about.name));
        let folder = self
            .settings
            .recent
            .first()
            .and_then(|p| p.parent()?.parent());
        let folder = folder.map(Path::to_path_buf).unwrap_or_default();
        let then = move |this: &mut Self,
                         to: std::path::PathBuf,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            let path = format!("/projects/{}/file", about.id);
            let file = to.clone();
            this.with_server(
                move |s| s.fetch_file(&path, &file),
                move |this, (), _, cx| {
                    this.say(tw("server.project.copied", &[&to.display()]), cx);
                },
                window,
                cx,
            );
        };
        self.ask_new_file(&folder, &name, then, window, cx);
    }

    /// Whether somebody has pressed the same thing just before.
    pub fn is_sure(&mut self, of: Sure, cx: &mut Context<Self>) -> bool {
        let sure = self.on_server.sure == Some(of);
        self.on_server.sure = (!sure).then_some(of);
        cx.notify();
        sure
    }

    pub fn take_from_server(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_sure(Sure::TakeAway(id), cx) {
            return;
        }
        let work = move |s: &Server| s.delete(&format!("/projects/{id}"));
        let then = |this: &mut Self, (), window: &mut Window, cx: &mut Context<Self>| {
            this.on_server.opened = None;
            this.read_server(window, cx);
        };
        self.with_server(work, then, window, cx);
    }

    /// Shows the segments of a document that the person may see.
    pub fn look_on_server(
        &mut self,
        document: i64,
        name: String,
        language: Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.on_server.opened.as_ref().map(|o| o.about.id) else {
            return;
        };
        let path = format!("/projects/{id}/documents/{document}/{}", language.code());
        let work = move |s: &Server| s.get::<Rows>(&path);
        let then = |this: &mut Self, rows, _: &mut Window, _: &mut Context<Self>| {
            this.on_server.shown = Some((name, language, rows));
        };
        self.with_server(work, then, window, cx);
    }

    // ------------------------------------------------------------------ who works in a project

    /// Changes who works in the project that is shown, and how.
    pub fn change_team(
        &mut self,
        change: impl FnOnce(&mut Team),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = &self.on_server;
        let (Some(opened), Some(mut team)) = (&page.opened, page.team.clone()) else {
            return;
        };
        let id = opened.about.id;
        change(&mut team);
        let work = move |s: &Server| s.put::<Team>(&format!("/projects/{id}/team"), &team);
        let then = |this: &mut Self, team, _: &mut Window, _: &mut Context<Self>| {
            this.on_server.team = Some(team);
        };
        self.with_server(work, then, window, cx);
    }

    pub fn set_server_rules(
        &mut self,
        change: impl FnOnce(&mut Rules),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_team(|team| change(&mut team.rules), window, cx);
    }

    /// Adds the assignment that was filled in.
    pub fn give_work(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = &self.on_server;
        let deadline = page
            .boxes
            .as_ref()
            .map(|b| b.deadline.read(cx).value().to_string());
        let deadline = deadline.unwrap_or_default();
        let at = when(&deadline);
        if at.is_none() && !deadline.trim().is_empty() {
            return self.say_bad(t("server.give.when"), cx);
        }
        let g = page.giving.clone();
        let (Some(person), Some(part), Some(language)) = (g.person, g.part, g.language) else {
            return self.say_bad(t("server.give.missing"), cx);
        };
        let one = Assignment {
            id: 0,
            person,
            part,
            language,
            document: g.document,
            slice: g.slice,
            deadline: at,
            delivered: None,
        };
        self.change_team(|team| team.assignments.push(one), window, cx);
    }

    // ------------------------------------------------------------------ people

    pub fn add_to_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(boxes) = &self.on_server.boxes else {
            return;
        };
        let [name, user, email] = boxes
            .person
            .each_ref()
            .map(|b| b.read(cx).value().trim().to_owned());
        let person = Person {
            user,
            name,
            email,
            kind: self.on_server.kind,
            ..Person::default()
        };
        let then = |this: &mut Self, given: Given, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(boxes) = &this.on_server.boxes {
                for one in &boxes.person {
                    one.update(cx, |b, cx| b.set_value("", window, cx));
                }
            }
            this.on_server.given = Some(given);
            this.read_server(window, cx);
        };
        self.with_server(move |s| s.post("/people", &person), then, window, cx);
    }

    pub fn change_on_server(
        &mut self,
        person: Person,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work = move |s: &Server| s.put::<Person>(&format!("/people/{}", person.id), &person);
        self.with_server(
            work,
            |this, _, window, cx| this.read_server(window, cx),
            window,
            cx,
        );
    }

    pub fn give_password(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_sure(Sure::NewPassword(id), cx) {
            return;
        }
        let work = move |s: &Server| s.post::<Given>(&format!("/people/{id}/password"), &());
        let then = |this: &mut Self, given, _: &mut Window, _: &mut Context<Self>| {
            this.on_server.given = Some(given);
        };
        self.with_server(work, then, window, cx);
    }
}
