// SPDX-License-Identifier: GPL-3.0-or-later
//! What a manager does to the documents and languages of a project that is on the server: files wait here until it is
//! said what becomes of them. And pre-translation, for managers and for everybody else.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use omegaq_core::{
    Error, Language, Result,
    files::write_whole,
    project::{Files, Written},
    tm::{Fill, Filling as How, Shelf, Wanted},
    wire::{
        Arrived, Build, FillFound, Filled, Filling, FillsFound, Looked, No, Reached, ToFill,
        Updates,
    },
    workflow::{Role, Step},
};

use crate::{
    Server,
    gate::{InProject, Managed, Said, Speaking},
    http::{Answer, Call, Refusal},
    passwords,
    projects::Desk,
    routes::{clean, note},
    searching::Books,
};

/// A file that nobody has asked for in this time goes.
const WAITS: Duration = Duration::from_hours(1);
/// The most files of one person that wait.
const FILES: usize = 200;
/// The largest document, and all of one request together.
const LARGEST: u64 = 200 * 1024 * 1024;
const TOGETHER: u64 = 400 * 1024 * 1024;
/// A step of pre-translation ends after this time, so that the others in the project can work meanwhile.
const STEP: Duration = Duration::from_millis(1500);
/// So many segments are read from the project at once, and filled at once.
const HANDFUL: usize = 100;
/// The most segments in a request of somebody who fills their copy.
const FILLS: usize = 1000;

struct Arrival {
    path: PathBuf,
    project: i64,
    person: i64,
    asked: Instant,
}

impl Drop for Arrival {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Files that somebody has sent for a project. Only they get at them, and only there.
#[derive(Default)]
pub struct Arrivals(Mutex<HashMap<String, Arrival>>);

impl Arrivals {
    fn all(&self) -> MutexGuard<'_, HashMap<String, Arrival>> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, a| a.asked.elapsed() < WAITS);
        all
    }

    fn put(&self, managed: &Managed, path: PathBuf) -> Result<String> {
        let name = format!("{:032x}", u128::from_le_bytes(passwords::random()?));
        let new = Arrival {
            path,
            project: managed.project(),
            person: managed.person().id,
            asked: Instant::now(),
        };
        let mut all = self.all();
        if all.values().filter(|a| a.person == new.person).count() >= FILES {
            return Err(Error::new("server.too_many_files", &[&FILES]));
        }
        all.insert(name.clone(), new);
        Ok(name)
    }

    fn read<'a>(&self, managed: &Managed, names: impl Iterator<Item = &'a str>) -> Result<Files> {
        let mut paths = Vec::new();
        {
            let mut all = self.all();
            for name in names {
                let own = all
                    .get_mut(name)
                    .filter(|a| a.project == managed.project() && a.person == managed.person().id);
                let own = own.ok_or_else(|| Error::new("server.no_arrival", &[]))?;
                own.asked = Instant::now();
                paths.push((name.to_owned(), own.path.clone()));
            }
        }
        let gone = |_| Error::new("server.no_arrival", &[]);
        let mut size = 0;
        let mut out = Files::new();
        for (name, path) in paths {
            size += std::fs::metadata(&path).map_err(gone)?.len();
            if size > TOGETHER {
                return Err(Error::new("server.too_large", &[]));
            }
            out.insert(name, std::fs::read(&path).map_err(gone)?);
        }
        Ok(out)
    }

    fn drop_these<'a>(&self, names: impl Iterator<Item = &'a String>) {
        let mut all = self.all();
        names.for_each(|n| drop(all.remove(n)));
    }
}

/// What is wrong with a file that a manager has sent is told as it is. What is wrong with the server's own is not.
pub fn told(error: Error) -> Refusal {
    let own = ["project.database", "server.trouble"].contains(&error.key)
        || error.key.starts_with("file.");
    let known = Refusal::from(error.clone());
    if own || known.status != 500 {
        return known;
    }
    Refusal::of(400, error.clone()).with(error)
}

pub fn arrive(server: &Server, managed: &Managed, call: &Call) -> Said {
    let file = call.file()?;
    let trouble = |_| Error::new("server.trouble", &[&"move"]);
    if std::fs::metadata(file).map_err(trouble)?.len() > LARGEST {
        return Err(Refusal::new(413, "server.too_large"));
    }
    let to = server.arriving()?;
    std::fs::rename(file, &to).map_err(trouble)?;
    let arrival = server.arrivals.put(managed, to)?;
    Ok(Answer::json(&Arrived { arrival }))
}

fn arrivals(updates: &Updates) -> impl Iterator<Item = &str> {
    let sent = updates.files.iter().filter(|f| f.version.is_none());
    sent.map(|f| f.arrival.as_str())
}

/// What new versions would change.
pub fn look(server: &Server, managed: &Managed, call: &Call) -> Said {
    let asked: Updates = call.json()?;
    let files = server.arrivals.read(managed, arrivals(&asked))?;
    let looked = server
        .projects
        .with(managed, move |p| Ok(p.look_at_updates(&asked, &files)))?;
    let one = |l: Result<Looked>| l.map_err(|e| No::from(told(e).error));
    let looked: Vec<std::result::Result<Looked, No>> = looked.into_iter().map(one).collect();
    Ok(Answer::json(&looked))
}

pub fn report(server: &Server, managed: &Managed, call: &Call) -> Said {
    let asked: Updates = call.json()?;
    let files = server.arrivals.read(managed, arrivals(&asked))?;
    let done = server
        .projects
        .with(managed, move |p| p.report_on_updates(&asked, &files));
    Ok(Answer::json(&done.map_err(told)?))
}

pub fn build(server: &Server, managed: &Managed, call: &Call) -> Said {
    let asked: Build = call.json()?;
    let names: Vec<String> = match &asked {
        Build::Add { files } => files.iter().map(|f| f.arrival.clone()).collect(),
        Build::Update(updates) => arrivals(updates).map(str::to_owned).collect(),
        _ => Vec::new(),
    };
    let files = server
        .arrivals
        .read(managed, names.iter().map(String::as_str))?;
    let what = match &asked {
        Build::Add { .. } => "documents_added",
        Build::Update(_) => "documents_updated",
        Build::Languages { .. } => "languages_added",
        Build::Rename { .. } => "document_renamed",
        Build::Remove { .. } => "document_removed",
        Build::PutBack { .. } => "document_put_back",
        Build::Delete { .. } => "document_deleted",
        Build::DeleteVersion { .. } => "version_deleted",
        Build::Slices { .. } => "document_sliced",
        Build::Marks { .. } => "tags_marked",
        Build::TakeOut { .. } => "tags_taken_out",
    };
    let about = match &asked {
        Build::Remove { document }
        | Build::PutBack { document }
        | Build::Delete { document }
        | Build::DeleteVersion { document, .. }
        | Build::Slices { document, .. }
        | Build::Rename { document, .. } => vec![*document],
        Build::Update(updates) => updates.files.iter().map(|f| f.document).collect(),
        Build::Marks { documents, .. } | Build::TakeOut { documents, .. } => documents.clone(),
        _ => Vec::new(),
    };
    let only_asks = matches!(
        &asked,
        Build::TakeOut {
            only_count: true,
            ..
        }
    );
    let done = server.projects.with_desk(managed, move |desk| {
        // the names are asked for before one of them is deleted
        let names = |p: &omegaq_core::project::Project, ids: &[i64]| -> Result<Vec<String>> {
            let there = p.documents()?.into_iter().map(|d| (d.id, d.name));
            let gone = p.removed_documents()?.into_iter().map(|d| (d.id, d.name));
            let all = there.chain(gone).filter(|(id, _)| ids.contains(id));
            Ok(all.map(|(_, name)| name).collect())
        };
        let mut told = names(&desk.project, &about)?;
        let built = desk.project.build(&asked, &files);
        if !only_asks {
            desk.rebuilt();
        }
        let built = built?;
        told.extend(match &asked {
            Build::Add { .. } => names(&desk.project, &built.documents)?,
            Build::Rename { name, .. } => vec![name.clone()],
            Build::Languages { all } => all.iter().map(|l| l.code().to_owned()).collect(),
            _ => Vec::new(),
        });
        let targets: Vec<Language> = desk.project.targets().cloned().collect();
        Ok((built, told, targets))
    });
    let (mut built, told, targets) = done.map_err(self::told)?;
    let seen = managed.seen();
    if seen.about().targets != targets {
        server.store.set_targets(managed.project(), &targets)?;
    }
    if !built.to_do.is_empty() {
        let handed_in = seen.team().assignments.iter().filter(|a| {
            let new = built.to_do.iter().find(|(l, _)| *l == a.language);
            a.delivered.is_some()
                && new.is_some_and(|(_, all)| !all.is_empty())
                && a.document.is_none_or(|d| built.documents.contains(&d))
        });
        built.delivered = handed_in.count();
    }
    server.arrivals.drop_these(names.iter());
    if only_asks {
        return Ok(Answer::json(&built));
    }
    let about = clean(&format!("{}: {}", seen.about().name, told.join(", ")), 500);
    note(server, seen.me(), call, what, &about)?;
    Ok(Answer::json(&built))
}

/// What there is to know about the documents.
pub fn inventory(server: &Server, managed: &Managed, _: &Call) -> Said {
    let all = server.projects.with(managed, |p| p.inventory())?;
    Ok(Answer::json(&all))
}

/// The file of an earlier version.
pub fn version(server: &Server, managed: &Managed, call: &Call) -> Said {
    let none = || Refusal::new(404, "server.no_document");
    let document = call.number("d").ok_or_else(none)?;
    let version = call.number("v").ok_or_else(none)?;
    let to = server.arriving()?;
    let place = to.clone();
    server.projects.with(managed, move |p| {
        // only of this document
        let file = p.version_file(document, version);
        write_whole(
            &place,
            &file.map_err(|_| Error::new("server.no_document", &[]))?,
        )
    })?;
    Ok(Answer::file(to))
}

// ----- pre-translation

/// What the matches would fill in, for segments that somebody may read. Their editor fills them in, and what they may
/// not change comes back from there as always.
pub fn fills(server: &Server, speaking: &Speaking, call: &Call) -> Said {
    let mut asked: ToFill = call.json()?;
    asked.segments.truncate(FILLS);
    let how = How {
        lowest: asked.lowest.clamp(50, 102),
        sure_from: asked.sure_from,
        only_clear: true,
    };
    let tms = server.library.tms(server, speaking, speaking.language())?;
    let begun = Instant::now();
    let mut out = FillsFound::default();
    // the project is only held to read a handful of segments, and not while the TMs are searched
    for ids in asked.segments.chunks(HANDFUL) {
        let (ids, eyes) = (ids.to_vec(), speaking.eyes());
        let (books, wanted) = server.projects.with_desk(speaking, move |desk| {
            let documents = eyes.documents(&desk.project)?;
            let sight = desk.sight(eyes.language(), documents)?;
            let mut wanted = Vec::with_capacity(ids.len());
            for id in ids {
                let there = sight.among.contains(&id);
                let of = desk.project.documents_of(&[id])?.into_iter().next();
                wanted.push(match of.filter(|_| there) {
                    Some(document) => Some(desk.wanted(document, eyes.language(), id)?),
                    None => None,
                });
            }
            Ok((desk.books(eyes.language())?, wanted))
        })?;
        for wanted in wanted {
            if out.looked > 0 && begun.elapsed() > STEP {
                return Ok(Answer::json(&out));
            }
            if let Some(wanted) = wanted {
                let id = wanted.segment;
                let Some(found) = books.ask(&tms, move |shelf| shelf.fill(&wanted, &how))? else {
                    // built anew: whoever asks goes on with the next request
                    return if out.looked > 0 {
                        Ok(Answer::json(&out))
                    } else {
                        Err(Error::new("server.trouble", &[&"search"]).into())
                    };
                };
                out.found.extend(found.map(|f| FillFound {
                    segment: id,
                    text: Written::of(&f.text),
                    rate: f.rate,
                    sure: f.sure,
                    unclear: f.unclear,
                }));
            }
            out.looked += 1;
        }
    }
    Ok(Answer::json(&out))
}

/// Some segments that could be filled, all of one document.
struct Handful {
    document: i64,
    /// Where each is in its document, and which version of it was read.
    wanted: Vec<(usize, i64, Wanted)>,
    /// Where the next one begins.
    next: Option<Reached>,
    books: Books,
}

/// The next segments that could be filled, from a place on.
fn handful(
    desk: &mut Desk,
    language: &Language,
    asked: &Filling,
    from: Reached,
) -> Result<Handful> {
    let documents = desk.project.documents()?.into_iter().map(|d| d.id);
    let mut documents = documents
        .filter(|d| asked.document.is_none_or(|a| a == *d))
        .filter(|d| *d >= from.document);
    let mut out = Handful {
        document: documents.next().unwrap_or_default(),
        wanted: Vec::new(),
        next: None,
        books: desk.books(language)?,
    };
    if out.document == 0 {
        return Ok(out);
    }
    let plan = desk.plan(out.document, language)?;
    let mut at = if out.document == from.document {
        from.at
    } else {
        0
    };
    // those that are done already are only looked at, but that takes time as well
    let last = at.saturating_add(HANDFUL * 5);
    while let Some((id, _)) = plan.all.get(at)
        && out.wanted.len() < HANDFUL
        && at < last
    {
        let segment = desk.project.segment(*id, language)?;
        if asked.overwrite.takes(&segment) {
            let wanted = desk.wanted(out.document, language, *id)?;
            out.wanted.push((at, segment.version, wanted));
        }
        at += 1;
    }
    out.next = if at < plan.all.len() {
        let document = out.document;
        Some(Reached { document, at })
    } else {
        documents.next().map(|document| Reached { document, at: 0 })
    };
    Ok(out)
}

/// A step of pre-translation.
pub fn pretranslate(server: &Server, managed: &Managed, call: &Call) -> Said {
    let language = crate::shelving::target(managed, call)?;
    let asked: Filling = call.json()?;
    let tms = server.library.tms(server, managed, &language)?;
    let how = How {
        lowest: asked.how.lowest.clamp(50, 102),
        ..asked.how.filling()
    };
    let (confirm, lock) = (asked.how.confirms(), asked.how.lock);
    let role = Role::Works(Step::Translator);
    let begun = Instant::now();
    let mut out = Filled::default();
    let (mut from, mut first) = (Some(asked.from.unwrap_or_default()), true);
    while let Some(place) = from.take().filter(|_| first || begun.elapsed() <= STEP) {
        first = false;
        let of = language.clone();
        let some = server
            .projects
            .with_desk(managed, move |desk| handful(desk, &of, &asked, place))?;
        let (document, mut next) = (some.document, some.next);
        let mut fills: Vec<(i64, Fill)> = Vec::new();
        for (at, version, wanted) in some.wanted {
            let late = out.wanted > 0 && begun.elapsed() > STEP;
            let work = move |shelf: &mut Shelf| shelf.fill(&wanted, &how);
            let found = if late {
                None
            } else {
                some.books.ask(&tms, work)?
            };
            let Some(found) = found else {
                if out.wanted == 0 {
                    return Err(Error::new("server.trouble", &[&"search"]).into());
                }
                next = Some(Reached { document, at });
                break;
            };
            out.wanted += 1;
            fills.extend(found.map(|f| (version, f)));
        }
        let (of, tms) = (language.clone(), tms.clone());
        let filled = server.projects.with_desk(managed, move |desk| {
            // somebody can have been faster while the TMs were searched
            let mut now = Vec::with_capacity(fills.len());
            for (version, fill) in fills {
                let there = desk.project.segment(fill.segment, &of);
                if there.is_ok_and(|s| s.version == version && asked.overwrite.takes(&s)) {
                    now.push(fill);
                }
            }
            desk.project.fill(&of, role, &now, confirm, lock)?;
            let these: Vec<_> = (now.iter())
                .map(|f| (f.segment, f.sure && confirm))
                .collect();
            desk.changed(document, &of, &these, &tms)?;
            Ok(now)
        })?;
        out.filled += filled.len();
        out.sure += filled.iter().filter(|f| f.sure).count();
        out.unclear += filled.iter().filter(|f| f.unclear).count();
        from = next;
        out.next = next;
    }
    Ok(Answer::json(&out))
}
