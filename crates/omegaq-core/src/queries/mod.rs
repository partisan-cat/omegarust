// SPDX-License-Identifier: GPL-3.0-or-later
//! Query sheets: tables in which translators ask and others answer. Every team has its own; nothing here knows how one
//! looks but by the [`Format`] that a person made for it.

pub(crate) mod connect;
mod dates;
mod write;

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

use serde::{Deserialize, Serialize};

pub use connect::{Place, connect};
pub use dates::{date_of, is_date};
pub use write::{Asked, add, ask, cells, is_open_elsewhere};

use crate::{
    Error, Language, Result,
    formats::{
        Format as Kind, Options,
        headers::{matches, said},
        pictures::{Pictures, in_excel},
        read_file,
        table::{Grid, Row, Sheet, letters},
    },
    screenshots::{Inside, Listed, Picture, pictures_of},
};

/// How many rows are looked at to find the headings.
const TOP: usize = 40;

macro_rules! fields {
    ($($(#[$one:meta])* $name:ident = $key:literal,)*) => {
        /// What a column of a query sheet has.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum Field { $($(#[$one])* #[serde(rename = $key)] $name,)* }

        impl Field {
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            /// Its name among the texts.
            #[must_use]
            pub fn name(self) -> &'static str {
                match self { $(Self::$name => $key,)* }
            }
        }
    };
}

fields! {
    /// Nothing that this program reads or writes.
    #[default]
    Ignore = "ignore",
    /// The string IDs that the query is about; one cell may have several.
    Id = "id",
    Source = "source",
    Question = "question",
    /// There may be several: the client's, the developers'...
    Answer = "answer",
    Status = "status",
    /// Whose translator asks.
    Language = "language",
    /// The document.
    File = "file",
    Project = "project",
    /// The translation as it is while somebody asks.
    Translation = "translation",
    AskedBy = "asked_by",
    AskedOn = "asked_on",
    AnsweredBy = "answered_by",
    AnsweredOn = "answered_on",
    /// Its link, or the name of its file.
    Screenshot = "screenshot",
    /// Goes up by one with each row.
    Number = "number",
    /// A new row gets what the row above has.
    Above = "above",
}

/// A column of the sheet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Column {
    /// It is found by it, wherever it is.
    pub heading: String,
    /// Where it was in the sheet that was looked at; without headings, where it is. 0 is A.
    pub index: u32,
    pub field: Field,
}

/// How a team's query sheets are made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Format {
    pub headings: bool,
    pub columns: Vec<Column>,
    /// Only these sheets of the file; empty: all that have the columns.
    pub sheets: Vec<String>,
    /// The name of a sheet says the language of its queries.
    pub by_sheet: bool,
    /// Words of the status column.
    pub open: Vec<String>,
    pub answered: Vec<String>,
    pub closed: Vec<String>,
    /// The status of a new query.
    pub new: String,
}

impl Default for Format {
    fn default() -> Self {
        Self {
            headings: true,
            columns: Vec::new(),
            sheets: Vec::new(),
            by_sheet: false,
            open: Vec::new(),
            answered: Vec::new(),
            closed: Vec::new(),
            new: String::new(),
        }
    }
}

/// How far a query is.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub enum State {
    #[default]
    Open,
    Answered,
    /// Nobody has to look at it any more.
    Closed,
}

/// A row of a query sheet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub sheet: String,
    /// 0 is the first of the sheet.
    pub row: u32,
    pub id: String,
    pub source: String,
    pub question: String,
    /// Each answer, with the heading of its column.
    pub answers: Vec<(String, String)>,
    /// As the sheet says it.
    pub status: String,
    pub state: State,
    /// As the sheet says it; empty: nobody said one.
    pub language: String,
    pub file: String,
    pub asked_by: String,
    pub asked_on: String,
    pub answered_by: String,
    pub answered_on: String,
    /// Those that somebody put in its row, and those that its cells name.
    pub pictures: Vec<Picture>,
}

/// FNV-1a over texts, which are kept apart. The numbers are kept in projects, so this must stay as it is.
fn digest<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    let mut n = 0xCBF2_9CE4_8422_2325_u64;
    for text in texts {
        for b in text.bytes().chain([0xFF]) {
            n = (n ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3);
        }
    }
    format!("{n:016x}")
}

impl Query {
    /// Tells it from the others, wherever its row goes.
    #[must_use]
    pub fn key(&self) -> String {
        digest([
            self.sheet.as_str(),
            &self.id,
            &self.source,
            &self.language,
            &self.question,
        ])
    }

    /// Another one when somebody has answered or changed how far it is.
    #[must_use]
    pub fn news(&self) -> String {
        let state = match self.state {
            State::Open => "open",
            State::Answered => "answered",
            State::Closed => "closed",
        };
        let answers = self.answers.iter().map(|(_, a)| a.as_str());
        // Excel may give pictures other names each time, so only how many there are counts
        let pictures = self.pictures.len();
        let pictures = (pictures > 0).then(|| format!("{pictures} pictures"));
        digest(
            [state]
                .into_iter()
                .chain(answers)
                .chain(pictures.as_deref()),
        )
    }

    /// Whether it is of somebody who translates into this language, or nobody said a language.
    #[must_use]
    pub fn is_for(&self, language: &Language) -> bool {
        // "All" is no language either
        said(&self.language, &[language.code().to_owned()]).is_empty()
            || is_language(&self.language, language)
    }
}

/// Whether a name or code in a sheet is this language.
fn is_language(name: &str, language: &Language) -> bool {
    let code = said(name, &[language.code().to_owned()]);
    // the Spanish of Latin America is that of each of its countries
    let american =
        code == "es-419" && language.code().starts_with("es-") && language.code() != "es-ES";
    !code.is_empty() && (american || matches(&code, language.code()))
}

/// A text as it is compared with others: small letters, single spaces.
pub(crate) fn plain(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// The columns of a sheet that a format fits, and the first row with a query.
#[derive(Clone, Debug)]
struct Found {
    sheet: usize,
    first: usize,
    /// The column, what it has, and its heading.
    columns: Vec<(u32, Field, String)>,
}

/// Columns, what they have, and their headings.
pub(crate) type Columns = [(u32, Field, String)];

impl Found {
    fn of(&self, field: Field) -> impl Iterator<Item = &(u32, Field, String)> {
        self.columns.iter().filter(move |(_, f, _)| *f == field)
    }

    fn first(&self, field: Field) -> Option<u32> {
        self.of(field).next().map(|(c, ..)| *c)
    }
}

pub(crate) fn value(row: &Row, column: u32) -> &str {
    let cell = row.cells.iter().find(|c| c.column == column);
    cell.and_then(|c| c.value.as_deref()).unwrap_or_default()
}

/// The cells of a query sheet: an Excel file, or CSV or TSV.
///
/// # Errors
/// When it is another kind of file, or cannot be read.
pub fn open_sheet(file: &Path) -> Result<Grid> {
    grid(file, &read_file(file)?)
}

/// The same with its pictures and links, if it is an Excel file.
///
/// # Errors
/// As [`open_sheet`].
pub fn open_with_pictures(file: &Path) -> Result<(Grid, Pictures)> {
    read_with_pictures(file, &read_file(file)?)
}

/// The same for a file that came from somewhere else; its name says what it is.
///
/// # Errors
/// When it is no table that can be read.
pub fn read_with_pictures(name: &Path, bytes: &[u8]) -> Result<(Grid, Pictures)> {
    let placed = if kind_of(name, bytes)? == Kind::Excel {
        in_excel(bytes).unwrap_or_default()
    } else {
        Pictures::default()
    };
    Ok((grid(name, bytes)?, placed))
}

fn kind_of(file: &Path, bytes: &[u8]) -> Result<Kind> {
    match Kind::of(file, bytes) {
        Some(kind @ (Kind::Excel | Kind::Csv)) => Ok(kind),
        _ => Err(Error::new("queries.kind", &[&file.display()])),
    }
}

/// How a file is read whose encoding nobody said.
fn options(kind: Kind, bytes: &[u8]) -> Result<Options> {
    // only the encoding is wanted: the columns are the format's
    let english: Language = "en".parse()?;
    let mut options = kind.settled(bytes, &Options::default(), &english, &[])?;
    options.table = None;
    Ok(options)
}

fn grid(file: &Path, bytes: &[u8]) -> Result<Grid> {
    let kind = kind_of(file, bytes)?;
    kind.grid(bytes, &options(kind, bytes)?)
}

/// Words that headings of these columns have, in small letters; the first field that fits is taken. In English,
/// Spanish, French, German, Italian and Portuguese.
const HEADINGS: &[(Field, &[&str])] = &[
    (
        Field::AnsweredBy,
        &["answered by", "answer by", "respondido por", "replied by"],
    ),
    (
        Field::AnsweredOn,
        &[
            "answered on",
            "answer date",
            "date answered",
            "fecha de respuesta",
            "reply date",
        ],
    ),
    (
        Field::AskedBy,
        &[
            "asked by",
            "requester",
            "requested by",
            "reporter",
            "raised by",
            "query by",
            "created by",
            "translator",
            "preguntado por",
            "autor",
            "author",
            "name",
            "nombre",
            "linguist",
        ],
    ),
    (
        Field::AskedOn,
        &[
            "asked on",
            "date",
            "query date",
            "created",
            "fecha",
            "datum",
            "data",
        ],
    ),
    (
        Field::Screenshot,
        &[
            "screenshot",
            "screenshots",
            "screenshot link",
            "screen",
            "image",
            "images",
            "picture",
            "pictures",
            "visual reference",
            "captura",
            "captura de pantalla",
            "capturas",
            "imagen",
            "imágenes",
            "capture d'écran",
            "bild",
            "immagine",
            "imagem",
        ],
    ),
    (
        Field::Status,
        &[
            "status", "state", "estado", "statut", "stato", "resolved", "solved", "resuelto",
            "resuelta", "cerrado", "cerrada", "closed", "done",
        ],
    ),
    (
        Field::Translation,
        &[
            "translation",
            "target",
            "current translation",
            "traducción",
            "traduccion",
            "traduction",
            "übersetzung",
            "traduzione",
            "tradução",
        ],
    ),
    (
        Field::Language,
        &[
            "language",
            "lang",
            "locale",
            "idioma",
            "langue",
            "sprache",
            "lingua",
            "languages",
        ],
    ),
    (
        Field::File,
        &[
            "file",
            "file name",
            "filename",
            "document",
            "archivo",
            "fichero",
            "fichier",
            "datei",
            "documento",
        ],
    ),
    (
        Field::Project,
        &[
            "project", "game", "title", "proyecto", "juego", "projet", "projekt", "progetto",
        ],
    ),
    (
        Field::Id,
        &[
            "id",
            "string id",
            "stringid",
            "key",
            "string key",
            "context id",
            "text id",
            "loc id",
            "ids",
            "clave",
            "identifier",
            "string name",
            "resource id",
            "segment id",
        ],
    ),
    (
        Field::Source,
        &[
            "source",
            "source text",
            "english",
            "string",
            "original",
            "text",
            "en",
            "source string",
            "texto",
            "texto original",
            "source english",
            "term",
        ],
    ),
    (
        Field::Question,
        &[
            "question",
            "query",
            "queries",
            "questions",
            "pregunta",
            "consulta",
            "duda",
            "issue",
            "description",
            "frage",
            "domanda",
            "pergunta",
            "comment",
            "question/issue",
            "linguist query",
            "doubt",
        ],
    ),
    (
        Field::Answer,
        &[
            "answer",
            "answers",
            "reply",
            "response",
            "respuesta",
            "réponse",
            "antwort",
            "risposta",
            "resposta",
            "client",
            "client answer",
            "client comment",
            "developer",
            "dev",
            "feedback",
            "solution",
            "clarification",
        ],
    ),
    (
        Field::Number,
        &[
            "#", "no", "no.", "nr", "nr.", "number", "n", "nº", "n.º", "query id", "query no",
            "ticket",
        ],
    ),
];

impl Format {
    /// What the columns of a sheet seem to be. `heading`: the place of the row with the headings among the sheet's rows;
    /// `None`: it has none.
    #[must_use]
    pub fn guess(sheet: &Sheet, heading: Option<usize>) -> Self {
        let width = sheet.width();
        let row = heading.and_then(|h| sheet.rows.get(h));
        let mut columns: Vec<Column> = (0..width)
            .map(|index| Column {
                index,
                heading: row.map_or("", |r| value(r, index)).trim().to_owned(),
                field: Field::Ignore,
            })
            .collect();
        let mut taken: Vec<Field> = Vec::new();
        // a heading that is just the word first, then one that has it
        for whole in [true, false] {
            for (field, words) in HEADINGS {
                for c in columns.iter_mut().filter(|c| c.field == Field::Ignore) {
                    let heading = plain(&c.heading);
                    let fits = |w: &&str| {
                        if whole {
                            heading == **w
                        } else {
                            // "translator's comment" is not who asks
                            let vague = *field == Field::AskedBy && !w.contains(' ');
                            let only_words = heading.replace(|c: char| !c.is_alphanumeric(), " ");
                            w.chars().count() > 3
                                && !vague
                                && format!(" {} ", plain(&only_words)).contains(&format!(" {w} "))
                        }
                    };
                    let again = taken.contains(field)
                        && !matches!(field, Field::Answer | Field::Screenshot);
                    if !again && !heading.is_empty() && words.iter().any(fits) {
                        c.field = *field;
                        taken.push(*field);
                    }
                }
            }
        }
        let mut out = Self {
            headings: heading.is_some(),
            columns,
            ..Self::default()
        };
        // what is said about these: a column of answers was taken for the question when there is no other
        if !taken.contains(&Field::Question)
            && let Some(c) = out.columns.iter_mut().find(|c| c.field == Field::Answer)
            && taken.iter().filter(|f| **f == Field::Answer).count() > 1
        {
            c.field = Field::Question;
        }
        out
    }

    /// The row that seems to have the headings: the one with the most words that such sheets have.
    #[must_use]
    pub fn heading_row(sheet: &Sheet) -> Option<usize> {
        let known = |text: &str| {
            let text = plain(text);
            HEADINGS
                .iter()
                .any(|(_, words)| words.contains(&text.as_str()))
        };
        let count = |r: &Row| {
            let values = r.cells.iter().filter_map(|c| c.value.as_deref());
            values.filter(|v| known(v)).count()
        };
        let rows = sheet.rows.iter().take(TOP).enumerate();
        let best = rows
            .map(|(i, r)| (count(r), i))
            .max_by_key(|(n, i)| (*n, std::cmp::Reverse(*i)))?;
        if best.0 > 1 {
            return Some(best.1);
        }
        // else the first with something in most columns
        let width = sheet.width();
        let full = |r: &Row| {
            (0..width)
                .filter(|c| !value(r, *c).trim().is_empty())
                .count()
        };
        let wanted = usize::try_from(width).unwrap_or(0).div_ceil(2).max(1);
        sheet.rows.iter().take(TOP).position(|r| full(r) >= wanted)
    }

    fn has(&self, field: Field) -> bool {
        self.columns.iter().any(|c| c.field == field)
    }

    /// Whether it says where the question is, and what it is about.
    #[must_use]
    pub fn is_enough(&self) -> bool {
        self.has(Field::Question) && (self.has(Field::Id) || self.has(Field::Source))
    }

    /// Whether a sheet has the columns of this format, and those without which it is of no use.
    fn in_sheet(&self, sheet: &Sheet, at: usize, needs: &[Field]) -> Option<Found> {
        let used: Vec<&Column> = (self.columns.iter())
            .filter(|c| c.field != Field::Ignore)
            .collect();
        if !self.headings {
            return Some(Found {
                sheet: at,
                first: 0,
                columns: used
                    .iter()
                    .map(|c| (c.index, c.field, String::new()))
                    .collect(),
            });
        }
        let mut best: Option<Found> = None;
        for (i, row) in sheet.rows.iter().take(TOP).enumerate() {
            let cells: Vec<(u32, String)> = (row.cells.iter())
                .filter_map(|c| Some((c.column, plain(c.value.as_deref()?))))
                .collect();
            let mut free: Vec<bool> = vec![true; cells.len()];
            let mut columns = Vec::new();
            for c in &used {
                let name = plain(&c.heading);
                // of two with the same heading each has its own
                let found = (0..cells.len()).find(|&i| free[i] && cells[i].1 == name);
                if let Some(found) = found.filter(|_| !name.is_empty()) {
                    free[found] = false;
                    columns.push((cells[found].0, c.field, c.heading.clone()));
                }
            }
            let new = Found {
                sheet: at,
                first: i + 1,
                columns,
            };
            let enough = needs.iter().all(|f| new.first(*f).is_some())
                && (new.first(Field::Id).is_some() || new.first(Field::Source).is_some());
            if enough
                && best
                    .as_ref()
                    .is_none_or(|b| b.columns.len() < new.columns.len())
            {
                best = Some(new);
            }
        }
        best
    }

    fn sheets_of(&self, grid: &Grid) -> Vec<Found> {
        self.sheets_with(grid, &[Field::Question])
    }

    fn sheets_with(&self, grid: &Grid, needs: &[Field]) -> Vec<Found> {
        let all = grid.sheets.iter().enumerate();
        let wanted = all.filter(|(_, s)| {
            if self.sheets.is_empty() {
                !s.hidden
            } else {
                self.sheets.contains(&s.name)
            }
        });
        wanted
            .filter_map(|(i, s)| self.in_sheet(s, i, needs))
            .collect()
    }

    /// Whether a file has a sheet with the columns of this format.
    #[must_use]
    pub fn fits(&self, grid: &Grid) -> bool {
        !self.sheets_of(grid).is_empty()
    }

    /// The headings that this format has and the file does not.
    #[must_use]
    pub fn missing(&self, grid: &Grid) -> Vec<String> {
        let sheets = self.sheets_of(grid);
        let best = sheets.iter().max_by_key(|f| f.columns.len());
        let used = self.columns.iter().filter(|c| c.field != Field::Ignore);
        used.filter(|c| best.is_none_or(|b| !b.columns.iter().any(|(_, _, h)| *h == c.heading)))
            .map(|c| c.heading.clone())
            .filter(|_| self.headings)
            .collect()
    }

    /// The words of the status column with how often each is there, the most frequent first.
    #[must_use]
    pub fn words(&self, grid: &Grid) -> Vec<(String, usize)> {
        let mut times: BTreeMap<String, usize> = BTreeMap::new();
        for q in self.read(grid) {
            if !q.status.is_empty() {
                *times.entry(q.status).or_default() += 1;
            }
        }
        let mut out: Vec<_> = times.into_iter().collect();
        out.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        out
    }

    /// What a word of the status column says.
    #[must_use]
    pub fn state_of(&self, word: &str) -> Option<State> {
        let word = plain(word);
        let is = |all: &[String]| all.iter().any(|w| plain(w) == word);
        if word.is_empty() {
            None
        } else if is(&self.open) {
            Some(State::Open)
        } else if is(&self.answered) {
            Some(State::Answered)
        } else if is(&self.closed) {
            Some(State::Closed)
        } else {
            None
        }
    }

    /// Says what a word of the status column means; `None`: only whether there is an answer counts.
    pub fn set_state(&mut self, word: &str, state: Option<State>) {
        let name = plain(word);
        for all in [&mut self.open, &mut self.answered, &mut self.closed] {
            all.retain(|w| plain(w) != name);
        }
        let to = match state {
            Some(State::Open) => &mut self.open,
            Some(State::Answered) => &mut self.answered,
            Some(State::Closed) => &mut self.closed,
            None => return,
        };
        to.push(word.trim().to_owned());
    }

    /// What the words of the status column seem to say.
    pub fn guess_states(&mut self, grid: &Grid) {
        const OPEN: [&str; 14] = [
            "open",
            "new",
            "pending",
            "abierta",
            "abierto",
            "nueva",
            "pendiente",
            "to do",
            "todo",
            "waiting",
            "no",
            "false",
            "unanswered",
            "offen",
        ];
        const ANSWERED: [&str; 8] = [
            "answered",
            "respondida",
            "respondido",
            "replied",
            "beantwortet",
            "contestada",
            "to review",
            "in review",
        ];
        const CLOSED: [&str; 16] = [
            "closed",
            "done",
            "resolved",
            "solved",
            "cerrada",
            "cerrado",
            "resuelta",
            "resuelto",
            "implemented",
            "yes",
            "true",
            "ok",
            "fixed",
            "sí",
            "completed",
            "geschlossen",
        ];
        for (word, _) in self.words(grid) {
            if self.state_of(&word).is_some() {
                continue;
            }
            let name = plain(&word);
            let name = name.as_str();
            let state = if OPEN.contains(&name) {
                State::Open
            } else if ANSWERED.contains(&name) {
                State::Answered
            } else if CLOSED.contains(&name) {
                State::Closed
            } else {
                continue;
            };
            self.set_state(&word, Some(state));
        }
        if self.new.is_empty() {
            self.new = self.open.first().cloned().unwrap_or_default();
        }
    }

    /// The queries of a file. Rows without a question are none.
    #[must_use]
    pub fn read(&self, grid: &Grid) -> Vec<Query> {
        self.read_with(grid, &Pictures::default())
    }

    /// The same, with the pictures of the file.
    #[must_use]
    pub fn read_with(&self, grid: &Grid, placed: &Pictures) -> Vec<Query> {
        let mut out = Vec::new();
        for found in self.sheets_of(grid) {
            let sheet = &grid.sheets[found.sheet];
            for row in sheet.rows.iter().skip(found.first) {
                let one = |field: Field| {
                    let mut all = found.of(field).map(|(c, ..)| value(row, *c).trim());
                    all.find(|v| !v.is_empty()).unwrap_or_default().to_owned()
                };
                let question = one(Field::Question);
                if question.is_empty() {
                    continue;
                }
                let answers = found.of(Field::Answer).filter_map(|(c, _, heading)| {
                    let text = value(row, *c).trim();
                    (!text.is_empty()).then(|| (heading.clone(), text.to_owned()))
                });
                let answers: Vec<(String, String)> = answers.collect();
                let status = one(Field::Status);
                let state = self.state_of(&status).unwrap_or(if answers.is_empty() {
                    State::Open
                } else {
                    State::Answered
                });
                let mut language = one(Field::Language);
                if language.is_empty() && self.by_sheet {
                    language.clone_from(&sheet.name);
                }
                out.push(Query {
                    sheet: sheet.name.clone(),
                    row: row.index,
                    id: one(Field::Id),
                    source: one(Field::Source),
                    question,
                    answers,
                    status,
                    state,
                    language,
                    file: one(Field::File),
                    asked_by: one(Field::AskedBy),
                    asked_on: date_of(&one(Field::AskedOn)),
                    answered_by: one(Field::AnsweredBy),
                    answered_on: date_of(&one(Field::AnsweredOn)),
                    pictures: pictures_of(&Inside::Queries, sheet, row, &found.columns, placed),
                });
            }
        }
        out
    }

    /// Whether it says what the pictures of a list are about.
    #[must_use]
    pub fn is_enough_for_list(&self) -> bool {
        self.has(Field::Id) || self.has(Field::Source)
    }

    /// The rows of a list of screenshots that have one.
    #[must_use]
    pub fn read_list(&self, grid: &Grid, placed: &Pictures) -> Vec<Listed> {
        let mut out = Vec::new();
        for found in self.sheets_with(grid, &[]) {
            let sheet = &grid.sheets[found.sheet];
            let rows = sheet.rows.iter().skip(found.first);
            out.extend(
                rows.filter_map(|r| Listed::of(&Inside::List, sheet, r, &found.columns, placed)),
            );
        }
        out
    }

    /// How a column is called on the screen: its heading, or its letter.
    #[must_use]
    pub fn name_of(column: &Column) -> String {
        let letter = letters(column.index);
        if column.heading.is_empty() {
            letter
        } else {
            format!("{letter} · {}", column.heading)
        }
    }
}

/// Somebody who keeps files for others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    Google,
    /// SharePoint and OneDrive.
    Microsoft,
    Dropbox,
    /// A newer version of the program knows it.
    #[default]
    #[serde(other)]
    Unknown,
}

impl Service {
    /// Those that can be chosen.
    pub const ALL: [Self; 3] = [Self::Google, Self::Microsoft, Self::Dropbox];

    /// Its own name, the same in every language.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::Microsoft => "Microsoft",
            Self::Dropbox => "Dropbox",
            Self::Unknown => "?",
        }
    }
}

/// A file that a service has. Who may open it is said there; nothing about signing in is ever in a project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cloud {
    pub service: Service,
    pub id: String,
    /// To show it; it may have another one now.
    pub name: String,
    /// The link that led to it, by which others may get at it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub link: String,
}

/// The query sheet of a project, or of the projects of a template.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuerySheet {
    /// Where it is; beside the project if it is only a name. Empty: nobody has said it yet.
    pub file: String,
    /// It is there, and not in a file of a folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloud: Option<Cloud>,
    /// Its own format; `None`: the one of all projects, which the library has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own: Option<Format>,
}

/// What a person has seen of the queries: [`Query::key`] and [`Query::news`].
pub type Seen = HashMap<String, String>;
