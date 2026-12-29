// SPDX-License-Identifier: GPL-3.0-or-later
//! A server with people and a project, for the tests. Each test has its own.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use omegaq_core::{
    Language,
    formats::Options as Reading,
    project::{Cutting, Project},
    wire::{
        Assignment, Given, Kind, Linked, Listed, NewPassword, Opened, Part, Person, Resource, Rows,
        SignIn, SignedIn, Sort, Team,
    },
};
use omegaq_net::{Place, Server};
use omegaq_server::{Options, Running, make_admin};

pub const PASSWORD: &str = "seven brown birds";

/// A folder that goes when the test ends.
pub struct Folder(pub PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn folder(name: &str) -> Folder {
    let path = std::env::temp_dir().join(format!("omegaq-server-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    Folder(path)
}

/// Somebody who has signed in.
pub struct Who {
    pub server: Server,
    pub person: Person,
}

/// The people: an administrator, two project managers, three linguists.
pub struct World {
    // stops before its folder goes
    pub running: Running,
    pub folder: Folder,
    pub place: Place,
    pub admin: Who,
    pub pm1: Who,
    pub pm2: Who,
    pub lin1: Who,
    pub lin2: Who,
    pub lin3: Who,
    /// Brought and managed by pm1: a.txt and b.txt, into es-419 and pt-BR. a.txt has the slices 1 and 2.
    pub project: i64,
    pub a: i64,
    pub b: i64,
}

pub fn options(data: &Path) -> Options {
    Options {
        address: "127.0.0.1:0".parse().unwrap(),
        plain: true,
        ..Options::new(data.join("server"))
    }
}

pub fn sign_in(place: &Place, user: &str, password: &str) -> omegaq_core::Result<Who> {
    let mut server = Server::new(place.clone(), "")?;
    let asked = SignIn {
        user: user.into(),
        password: password.into(),
        device: "test".into(),
    };
    let SignedIn::Token { person, .. } = server.sign_in(&asked)? else {
        unreachable!("nothing else is asked for");
    };
    Ok(Who { server, person })
}

/// Signs in with a password that was given, and chooses another one.
pub fn first_time(place: &Place, user: &str, given: &str) -> Who {
    let mut who = sign_in(place, user, given).unwrap();
    assert!(who.person.new_password);
    let new = NewPassword {
        old: given.into(),
        new: PASSWORD.into(),
    };
    let _: serde_json::Value = who.server.post("/me/password", &new).unwrap();
    who.person = who.server.get("/me").unwrap();
    who
}

pub fn es() -> Language {
    "es-419".parse().unwrap()
}

pub fn pt() -> Language {
    "pt-BR".parse().unwrap()
}

/// A project on a computer: a.txt has six paragraphs, b.txt two.
pub fn project(at: &Path) {
    let source: Language = "en".parse().unwrap();
    let mut p = Project::create(at, "Farm", &source, &[es(), pt()], "Somebody else").unwrap();
    let a = "The cow.\n\nThe pig.\n\nThe hen.\n\nThe dog.\n\nThe cat.\n\nThe goat.\n";
    for (name, text) in [("a.txt", a), ("b.txt", "Secret one.\n\nSecret two.\n")] {
        p.add_document(
            name,
            text.as_bytes(),
            &Reading::default(),
            &Cutting::Paragraphs,
        )
        .unwrap();
    }
    let a = p.document("a.txt").unwrap().unwrap().id;
    let mut slicing = p.slicing(a, &es()).unwrap();
    slicing.cut(2, omegaq_core::project::slices::Measure::Segments);
    p.set_slicing(a, &slicing).unwrap();
    p.settle().unwrap();
}

pub fn world(name: &str) -> World {
    let folder = folder(name);
    let options = options(&folder.0);
    let given = make_admin(&options.data, "admin1").unwrap();
    let running = Running::start(&options).unwrap();
    let place = Place {
        address: format!("http://{}", running.address()),
        authority: None,
    };
    let admin = first_time(&place, "admin1", &given);
    let add = |user: &str, name: &str, kind: Kind| {
        let person = Person {
            user: user.into(),
            name: name.into(),
            kind,
            ..Person::default()
        };
        let given: Given = admin.server.post("/people", &person).unwrap();
        first_time(&place, user, &given.password)
    };
    let pm1 = add("pm1", "Manager One", Kind::Manager);
    let pm2 = add("pm2", "Manager Two", Kind::Manager);
    let lin1 = add("lin1", "Linguist One", Kind::Linguist);
    let lin2 = add("lin2", "Linguist Two", Kind::Linguist);
    let lin3 = add("lin3", "Linguist Three", Kind::Linguist);
    let file = folder.0.join("farm.omegaq");
    project(&file);
    let listed: Listed = pm1.server.send_file("/projects", &file).unwrap();
    let opened: Opened = pm1.server.get(&format!("/projects/{}", listed.id)).unwrap();
    let find = |name: &str| {
        opened
            .work
            .iter()
            .find(|w| w.name == name)
            .unwrap()
            .document
    };
    World {
        project: listed.id,
        a: find("a.txt"),
        b: find("b.txt"),
        running,
        folder,
        place,
        admin,
        pm1,
        pm2,
        lin1,
        lin2,
        lin3,
    }
}

impl World {
    pub fn assignment(
        &self,
        who: &Who,
        part: Part,
        document: Option<i64>,
        slice: Option<&str>,
    ) -> Assignment {
        Assignment {
            id: 0,
            person: who.person.id,
            part,
            language: es(),
            document,
            slice: slice.map(Into::into),
            deadline: None,
            delivered: None,
        }
    }

    pub fn team(&self) -> Team {
        self.pm1
            .server
            .get(&format!("/projects/{}/team", self.project))
            .unwrap()
    }

    pub fn set_team(&self, change: impl FnOnce(&mut Team)) -> Team {
        let mut team = self.team();
        change(&mut team);
        let path = format!("/projects/{}/team", self.project);
        self.pm1.server.put(&path, &team).unwrap()
    }

    pub fn document(&self, document: i64, language: &Language) -> String {
        format!(
            "/projects/{}/documents/{document}/{}",
            self.project,
            language.code()
        )
    }

    /// Makes a TM or term base, en to es-419.
    pub fn resource(&self, sort: Sort, name: &str) -> Resource {
        let new = Resource {
            sort,
            name: name.into(),
            source: "en".into(),
            target: "es-419".into(),
            ..Resource::default()
        };
        self.pm1.server.post("/library", &new).unwrap()
    }

    /// Uses it in the project, for es-419.
    pub fn link(&self, r: &Resource, writes: bool) -> Vec<Linked> {
        let path = format!("{}/library/{}", self.language("es-419"), r.id);
        let asked = Linked {
            writes,
            ..Linked::default()
        };
        self.pm1.server.put(&path, &asked).unwrap()
    }

    pub fn language(&self, code: &str) -> String {
        format!("/projects/{}/languages/{code}", self.project)
    }

    pub fn rows(&self, who: &Who, document: i64, language: &Language) -> omegaq_core::Result<Rows> {
        who.server.get(&self.document(document, language))
    }
}

pub fn key<T>(r: omegaq_core::Result<T>) -> &'static str {
    r.err().map_or("done", |e| e.key)
}
