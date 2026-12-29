// SPDX-License-Identifier: GPL-3.0-or-later
//! What the programs and the server say to each other, as JSON. A field that one side does not know is passed over, and
//! one that is missing is empty, so that an older program and a newer server understand each other.

use serde::{Deserialize, Serialize};

use crate::{
    Error, Language,
    formats::{self, Options, moved::Finding},
    library::Pretranslation,
    project::{
        Choices, Cut, Cutting, Mark, Overwrite, Removed, Sent, Setting, Stand, State, Sums,
        TakenOut, Version, Written, slices::Slice,
    },
    screenshots::Picture,
    workflow::Step,
};

/// Goes up with every change that the other side has to know about. Something that is only added is none.
pub const VERSION: u32 = 3;

/// The oldest one that this side still understands. It goes up only when it has to: everybody with an older program
/// has to update it then.
pub const OLDEST: u32 = 3;

/// Every request and every answer says in this header which version its side has. The first programs did not.
pub const SPEAKS: &str = "omegaq-speaks";

/// Which version somebody has who says so, or does not.
#[must_use]
pub fn spoken(said: Option<&str>) -> u32 {
    said.and_then(|v| v.parse().ok()).unwrap_or(3)
}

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
    /// The oldest version of a program that it still understands.
    pub oldest: u32,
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
    /// Nobody knows any more who it was: the names say nothing.
    pub forgotten: bool,
}

/// To forget somebody: the name to sign in with is typed, so that nobody does it by mistake.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Forget {
    pub user: String,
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
    /// Only managers add terms to the project's term base.
    pub terms_are_managers: bool,
    /// Not only managers join and split segments, but all who may change them.
    pub all_cut: bool,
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

/// The disk of a folder, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Disk {
    pub free: u64,
    pub total: u64,
    /// Under this, the server takes nothing large any more.
    pub reserve: u64,
}

/// How the server is, for administrators.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Health {
    /// The version of the program.
    pub program: String,
    /// The version of the editor that it hands out.
    pub editor: Option<String>,
    pub since: i64,
    pub now: i64,
    pub data: String,
    pub disk: Disk,
    /// What the projects and the library take up.
    pub projects: u64,
    pub library: u64,
    /// `None`: it makes no backups.
    pub backups: Option<Stores>,
    /// What somebody should look at: "disk", "backup", "database", "forgetting".
    pub trouble: Vec<String>,
    /// How many people have done something in the last quarter of an hour.
    pub signed_in: usize,
    /// How many projects are open.
    pub open: usize,
    /// What the server uses, in bytes, where the computer says it.
    pub memory: Option<u64>,
}

/// Something that went wrong on the server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Happened {
    pub at: i64,
    pub text: String,
}

/// The backups.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stores {
    pub folder: String,
    /// They are on the disk of everything else.
    pub beside: bool,
    pub disk: Disk,
    pub keep: usize,
    pub next: i64,
    pub making: bool,
    pub checking: bool,
    /// When the last one could not be made, and why.
    pub failed: Option<(i64, No)>,
    /// The newest first.
    pub all: Vec<Backup>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Backup {
    /// When it was made; also what it is called in requests.
    pub made: i64,
    pub size: u64,
    /// So much of it is not in an earlier one.
    pub new: u64,
    pub files: usize,
    pub projects: usize,
    /// What could not be put there.
    pub trouble: Vec<String>,
    pub checked: i64,
    /// What was not as it was written, the last time that it was read.
    pub damaged: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Thing {
    #[default]
    Project,
    Tm,
    Terms,
}

/// Something that was taken away and is still there, or that is in a backup.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gone {
    pub id: i64,
    pub thing: Thing,
    pub name: String,
    /// Codes.
    pub source: String,
    pub targets: Vec<String>,
    /// When it was taken away.
    pub removed: Option<i64>,
    pub size: u64,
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

/// What the library of a server has.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    #[default]
    Tm,
    Terms,
}

impl Sort {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Tm => "tm",
            Self::Terms => "terms",
        }
    }

    /// The formats that one can be brought and fetched in.
    #[must_use]
    pub fn formats(self) -> &'static [&'static str] {
        match self {
            Self::Tm => &["tmx", "omegatm"],
            Self::Terms => &["tsv", "csv", "tbx"],
        }
    }
}

/// A TM or a term base of the server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Resource {
    pub id: i64,
    pub sort: Sort,
    pub name: String,
    /// Codes.
    pub source: String,
    pub target: String,
    pub client: String,
    pub subject: String,
    pub domain: String,
    pub description: String,
    pub added_by: String,
    pub added: i64,
    pub entries: usize,
    /// How many projects use it.
    pub used: usize,
}

/// What came in with a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brought {
    pub added: usize,
    pub replaced: usize,
    /// It had them, or newer ones.
    pub had: usize,
    /// Those without one of the two languages.
    pub left_out: usize,
}

/// A TM or term base that a project uses for a language.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Linked {
    pub id: i64,
    pub sort: Sort,
    pub name: String,
    /// What is confirmed goes into the TM, or new terms into the term base.
    pub writes: bool,
}

/// What somebody looks for in a TM or term base; nothing: all of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub words: String,
    pub from: usize,
}

/// An entry of a TM or term base, as it is shown.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pair {
    pub id: i64,
    pub source: String,
    pub target: String,
    pub note: String,
    pub by: String,
    pub at: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pairs {
    pub rows: Vec<Pair>,
    /// How many there are, with those that are not among the rows.
    pub all: usize,
}

/// A match for a segment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Match {
    pub rate: u8,
    pub source: String,
    /// With the tags and numbers of the segment.
    pub target: String,
    /// The name of the TM; empty: the project itself.
    pub from: String,
    pub document: String,
    pub by: String,
    pub at: i64,
}

/// A search for words in the project and its TMs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)]
pub struct Search {
    pub query: String,
    /// "source" or "target"; empty: both.
    pub side: String,
    /// Also inside longer words.
    pub inside: bool,
    pub endings: bool,
    pub match_case: bool,
}

/// A translation with the words in it. The places are bytes of the texts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hit {
    pub source: String,
    pub target: String,
    pub in_target: bool,
    pub found: Vec<(usize, usize)>,
    /// What the words are probably called on the other side.
    pub guess: Option<(usize, usize)>,
    /// The name of the TM; empty: the project itself.
    pub from: String,
    pub document: String,
    pub by: String,
    pub at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hits {
    pub hits: Vec<Hit>,
    pub more: bool,
    pub translations: Vec<(String, usize)>,
}

/// A term that somebody adds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewTerm {
    pub source: String,
    pub target: String,
    pub note: String,
    pub forbidden: bool,
}

/// Something that somebody has to do, in any project of the server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mine {
    pub project: i64,
    /// The project's name.
    pub name: String,
    #[serde(default)]
    pub source: String,
    pub assignment: Assignment,
    /// The names of its documents.
    #[serde(default)]
    pub documents: Vec<(i64, String)>,
    #[serde(default)]
    pub segments: usize,
    /// How many of them the person's step has confirmed.
    #[serde(default)]
    pub done: usize,
    /// Why nothing can be changed now; `None`: it can.
    #[serde(default)]
    pub closed: Option<No>,
}

/// What a copy knows of its project already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Since {
    /// Both from the last answer; 0: nothing.
    pub epoch: i64,
    pub now: i64,
    /// The segment that the person is in, and whether they have typed something there that was not sent yet.
    pub at: Option<i64>,
    pub typing: bool,
}

impl Since {
    /// With where the person is.
    #[must_use]
    pub fn at(self, segment: Option<i64>, typing: bool) -> Self {
        Self {
            at: segment,
            typing: typing && segment.is_some(),
            ..self
        }
    }
}

/// Somebody else who is in a segment now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Near {
    pub name: String,
    pub segment: i64,
    pub typing: bool,
}

/// What a copy does not know yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct News {
    /// Another one when the server has opened the project again: then these are all the marks.
    pub epoch: i64,
    pub now: i64,
    /// What the copy has to look like: see `Project::shape_of`.
    pub shape: i64,
    /// The same without how the texts are cut: with the same one, the cuts are enough.
    pub ground: i64,
    /// Another one when the settings that the person may know are others: see `Project::settings_number`.
    pub settings: i64,
    /// Who else is where.
    pub near: Vec<Near>,
    /// Goes up when somebody has other work, or has handed it in.
    pub team: i64,
    /// Segments that somebody has touched.
    pub marks: Vec<(i64, Mark)>,
}

/// The most segments in one request.
pub const SEGMENTS: usize = 200;

/// What somebody has done in a copy.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sending {
    /// As what, for somebody who is more than one thing there; otherwise the server finds it.
    pub part: Option<Part>,
    pub all: Vec<Sent>,
}

/// What became of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Took {
    pub segment: i64,
    /// Why the text did not go into the segment.
    pub no: Option<No>,
    /// It waits beside the segment then, until somebody chooses. Otherwise only the copy has it.
    pub kept: bool,
    /// The segment as it is now; nothing if it is not for the person.
    pub state: Option<State>,
}

/// An LQA error as somebody fills it in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Noted {
    pub category: String,
    /// The name of a severity.
    pub severity: String,
    pub note: String,
    pub proposal: Option<Written>,
}

/// What becomes of an LQA error.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    #[default]
    Open,
    Accept,
    Corrected,
    Reject,
}

/// Something that is done on the server at once, and not in a copy first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "do")]
pub enum Deed {
    /// With the next one of its paragraph.
    Join,
    /// At this place of its source.
    Split {
        at: usize,
    },
    /// Takes the last joining or splitting back: what came of it, with the versions.
    Uncut {
        now: Vec<(i64, i64)>,
    },
    Lock {
        on: bool,
    },
    /// Records an LQA error, or changes one.
    Record {
        error: Option<i64>,
        noted: Noted,
    },
    Unrecord {
        error: i64,
    },
    Answer {
        error: i64,
        verdict: Verdict,
        #[serde(default)]
        why: String,
    },
}

/// Something to do with a segment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doing {
    pub segment: i64,
    pub deed: Deed,
}

/// All of it is done, or nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Doings {
    pub part: Option<Part>,
    pub all: Vec<Doing>,
}

/// What came of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outcome {
    /// Units that are cut another way now.
    pub cuts: Vec<Cut>,
    pub states: Vec<State>,
    pub shape: i64,
    pub ground: i64,
}

// ----- documents and languages of a project that is there

/// The name under which a file waits on the server, for the one who has sent it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Arrived {
    pub arrival: String,
}

/// A file that becomes a document.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewFile {
    pub arrival: String,
    pub name: String,
    pub options: Options,
    pub cutting: Cutting,
}

/// A new version of a document: a file that was sent, or an earlier version that the project has kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewVersion {
    pub document: i64,
    pub arrival: String,
    pub name: String,
    pub version: Option<i64>,
    /// How somebody said that it is read.
    pub how: Option<Options>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Updates {
    pub files: Vec<NewVersion>,
    pub choices: Choices,
}

/// What a new version would change.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looked {
    pub document: i64,
    pub findings: Vec<Finding>,
    /// Nothing says that it cannot be taken.
    pub ready: bool,
    /// It is the same file.
    pub same: bool,
    pub options: Options,
    pub sums: Vec<(Language, Sums)>,
}

/// Something that a manager does to a project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Build {
    Add {
        files: Vec<NewFile>,
    },
    Update(Updates),
    Languages {
        all: Vec<Language>,
    },
    Rename {
        document: i64,
        name: String,
    },
    Remove {
        document: i64,
    },
    PutBack {
        document: i64,
    },
    /// For good, after it was removed.
    Delete {
        document: i64,
    },
    DeleteVersion {
        document: i64,
        version: i64,
    },
    /// One slice or none: the document is whole.
    Slices {
        document: i64,
        slices: Vec<Slice>,
    },
    /// Other rules for the tags in the texts.
    Marks {
        documents: Vec<i64>,
        rules: Vec<formats::Mark>,
    },
    /// Takes what the rules have marked out of the translations, or only counts it.
    TakeOut {
        documents: Vec<i64>,
        #[serde(default)]
        only_count: bool,
    },
}

/// The settings of a project, as its file has them.
pub type Settings = Vec<Setting>;

/// The pictures in the documents, by the segments that they are about.
pub type Pictured = Vec<(i64, Vec<Picture>)>;

/// What came of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Built {
    /// The new ones, or those with a new version.
    pub documents: Vec<i64>,
    /// The new and the changed segments of each language.
    pub to_do: Vec<(Language, Vec<i64>)>,
    /// The new languages, and how many translations the documents had for each.
    pub languages: Vec<(Language, usize)>,
    /// Work on these documents that was handed in already: somebody has to open it again.
    pub delivered: usize,
    /// What was taken out of translations, or would be.
    pub taken_out: TakenOut,
}

/// How far the documents are in a language.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InLanguage {
    pub language: Language,
    pub stands: Vec<(i64, Stand)>,
    pub words: Vec<(i64, usize)>,
}

/// What a manager sees of the documents.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Inventory {
    pub documents: Vec<(i64, String)>,
    pub languages: Vec<InLanguage>,
    pub removed: Vec<Removed>,
    pub versions: Vec<(i64, Vec<Version>)>,
    pub slices: Vec<(i64, Vec<Slice>)>,
}

// ----- pre-translation

/// Segments that somebody wants to fill in their copy.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToFill {
    pub segments: Vec<i64>,
    /// 50 to 102.
    pub lowest: u8,
    pub sure_from: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FillFound {
    pub segment: i64,
    pub text: Written,
    pub rate: u8,
    pub sure: bool,
    pub unclear: bool,
}

/// What was found for them. The server answers after a moment, also when it is not done: the first `looked` ones are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FillsFound {
    pub looked: usize,
    pub found: Vec<FillFound>,
}

/// Pre-translation of a language on the server, by a manager. Also this in steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filling {
    /// Nothing: all of them.
    pub document: Option<i64>,
    pub how: Pretranslation,
    pub overwrite: Overwrite,
    /// Where the last step ended.
    pub from: Option<Reached>,
}

/// A document, and how many of its segments are done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reached {
    pub document: i64,
    pub at: usize,
}

/// What a step did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filled {
    /// Where the next one begins; nothing: that was all.
    pub next: Option<Reached>,
    /// Segments that could have been filled, and those that were.
    pub wanted: usize,
    pub filled: usize,
    pub sure: usize,
    pub unclear: usize,
}
