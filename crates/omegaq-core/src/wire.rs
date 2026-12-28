// SPDX-License-Identifier: GPL-3.0-or-later
//! What the programs and the server say to each other, as JSON. A field that one side does not know is passed over, and
//! one that is missing is empty, so that an older program and a newer server understand each other.

use serde::{Deserialize, Serialize};

use crate::{Error, Language, workflow::Step};

/// Goes up when an older program could not understand the answers any more.
pub const VERSION: u32 = 1;

/// Where a server is, unless somebody says something else.
pub const PORT: u16 = 7443;

/// Everything is asked for under this.
pub const PLACE: &str = "/api/v1";

/// What a server says to anybody.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hello {
    /// `OmegaQ`: it is one.
    pub program: String,
    pub version: u32,
    /// The certificate (DER, in Base64) that its own is signed by, if it has made both itself.
    pub certificate: Option<String>,
}

/// Why something was not done. Each program says it in its own words.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct No {
    pub key: String,
    pub with: Vec<String>,
}

impl From<Error> for No {
    fn from(e: Error) -> Self {
        Self {
            key: e.key.to_owned(),
            with: e.with,
        }
    }
}

impl From<No> for Error {
    fn from(no: No) -> Self {
        crate::message::told(&no.key, no.with)
    }
}

/// What an account may do on the server.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Works in projects where somebody has given them something to do.
    #[default]
    Linguist,
    /// Brings projects, and manages those where they are named a manager.
    Manager,
    /// Everything.
    Admin,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Linguist, Self::Manager, Self::Admin];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Linguist => "linguist",
            Self::Manager => "manager",
            Self::Admin => "admin",
        }
    }
}

/// Somebody with an account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Person {
    pub id: i64,
    /// The name to sign in with.
    pub user: String,
    /// The name that others see.
    pub name: String,
    pub email: String,
    pub kind: Kind,
    /// Otherwise nobody can sign in with it.
    pub active: bool,
    /// The password was given by somebody else, and has to be changed first.
    pub new_password: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SignIn {
    pub user: String,
    pub password: String,
    /// What the person calls it by, to know it again: "OmegaQ Editor on LAPTOP".
    pub device: String,
}

/// What comes after a name and a password.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignedIn {
    /// The way in, and who it is.
    Token { token: String, person: Person },
    /// Something else is needed first: a code from another device, or the company's own page. No server asks for that
    /// yet, but the programs know that it can.
    Needs { what: String },
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NewPassword {
    pub old: String,
    pub new: String,
}

/// A password that was made for somebody, who has to change it. It is said once.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Given {
    pub person: Person,
    pub password: String,
}

/// Where somebody is signed in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub id: i64,
    pub person: i64,
    pub device: String,
    pub address: String,
    pub since: i64,
    pub used: i64,
    /// The one that asks.
    pub this: bool,
}

/// What somebody does in a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Translator,
    Reviewer1,
    Reviewer2,
    Lqa,
}

impl Part {
    pub const ALL: [Self; 4] = [
        Self::Translator,
        Self::Reviewer1,
        Self::Reviewer2,
        Self::Lqa,
    ];

    /// The step that it confirms; LQA confirms none.
    #[must_use]
    pub fn step(self) -> Option<Step> {
        match self {
            Self::Translator => Some(Step::Translator),
            Self::Reviewer1 => Some(Step::Reviewer1),
            Self::Reviewer2 => Some(Step::Reviewer2),
            Self::Lqa => None,
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Translator => "translator",
            Self::Reviewer1 => "reviewer1",
            Self::Reviewer2 => "reviewer2",
            Self::Lqa => "lqa",
        }
    }
}

/// Who does what.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    #[serde(default)]
    pub id: i64,
    pub person: i64,
    pub part: Part,
    pub language: Language,
    /// `None`: every document, also those that come later.
    #[serde(default)]
    pub document: Option<i64>,
    /// The name of a slice of the document; `None`: all of it.
    #[serde(default)]
    pub slice: Option<String>,
    /// Milliseconds since 1970.
    #[serde(default)]
    pub deadline: Option<i64>,
    /// When the work was handed in.
    #[serde(default)]
    pub delivered: Option<i64>,
}

/// How people work in a project of the server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// Reviewer 1 waits until the translator has delivered, and so on. Otherwise all work at the same time.
    pub in_turn: bool,
    /// Nobody gets at a document any more once their deadline is over.
    pub ends_at_deadline: bool,
}

/// Who works in a project, and how.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Team {
    pub managers: Vec<i64>,
    pub assignments: Vec<Assignment>,
    pub rules: Rules,
    /// Those it names.
    pub people: Vec<Person>,
    /// Goes up with each change: nobody writes over what they have not seen.
    pub version: i64,
}

/// A project in the list of somebody.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Listed {
    pub id: i64,
    pub name: String,
    pub source: String,
    /// Those that the person may see.
    pub targets: Vec<Language>,
    /// The person manages it.
    pub manager: bool,
    pub added: i64,
}

/// A document in one language, as far as somebody may see it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Work {
    pub document: i64,
    pub name: String,
    pub language: String,
    /// The slices that the person may see; empty: all of it.
    pub slices: Vec<String>,
    /// What the person is there; empty for a manager.
    pub parts: Vec<Part>,
    /// Why the person cannot change anything now; `None`: they can.
    pub closed: Option<No>,
    pub deadline: Option<i64>,
    pub segments: usize,
    pub translated: usize,
    pub confirmed: [usize; 3],
}

/// A project, as far as somebody may see it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opened {
    pub about: Listed,
    pub work: Vec<Work>,
    /// The slices of each document, for whoever manages it.
    pub slices: Vec<(i64, Vec<String>)>,
}

/// A segment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    pub id: i64,
    /// Its place in the document, from 1.
    pub number: usize,
    pub name: String,
    pub context: String,
    /// With its tags as text.
    pub source: String,
    pub target: Option<String>,
    /// What is in `target` is typed and not registered.
    pub draft: bool,
    pub confirmed: [bool; 3],
    pub locked: bool,
    /// Goes up with each change.
    pub version: i64,
}

/// Some segments of a document.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rows {
    pub rows: Vec<Row>,
    /// There are more, from this place on.
    pub next: Option<usize>,
}

/// What is to happen with a segment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    /// Keep what was typed.
    #[default]
    Draft,
    Confirm,
    /// Take back one's own confirmation.
    Reopen,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Change {
    pub what: What,
    pub text: Option<String>,
    /// The version of the segment that the person had in front of them.
    pub version: i64,
    /// As what, for somebody who is more than one thing there; otherwise the server finds it.
    pub part: Option<Part>,
}

/// A line of the server's own book.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub at: i64,
    pub person: Option<i64>,
    pub address: String,
    /// What was done, as one word: "signed_in". The programs have the texts.
    pub what: String,
    /// Whom or what it was about.
    pub about: String,
}

/// A fingerprint, as people read and compare it: "3F2A 9C01 …".
#[must_use]
pub fn fingerprint(hash: &[u8]) -> String {
    let groups: Vec<String> = hash
        .chunks(2)
        .map(|two| two.iter().map(|b| format!("{b:02X}")).collect())
        .collect();
    groups.join(" ")
}
