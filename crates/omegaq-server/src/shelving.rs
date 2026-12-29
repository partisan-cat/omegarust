// SPDX-License-Identifier: GPL-3.0-or-later
//! The requests for the library, and for what projects use of it: matches, words in the TMs, terms.

use std::{
    path::PathBuf,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

use omegaq_core::{
    Error, Language, Result,
    terms::{self, Term},
    tm::{
        self, From, Memory,
        concordance::{Options, Search, Side},
    },
    wire::{self, Hit, Hits, Linked, Look, Match, NewTerm, Pair, Pairs, Resource, Sort},
};

use crate::{
    Server,
    gate::{InProject, Keeper, Managed, Reading, Said, Speaking},
    http::{Answer, Call, Refusal},
    library::day_and_time,
    routes::{clean, note},
};

/// The most entries in one answer.
const ROWS: usize = 200;
/// The most matches for a segment, and the least that one is worth.
const MATCHES: usize = 10;
const LOWEST: u8 = 50;
/// The most segments whose rates are worked out for one request.
const RATES: usize = 50;
/// A search in the TMs ends after this time, with what it has found.
const LONGEST: Duration = Duration::from_secs(15);

fn no_resource() -> Refusal {
    Refusal::new(404, "server.no_resource")
}

/// The TM or term base of the address.
fn one(server: &Server, call: &Call) -> std::result::Result<Resource, Refusal> {
    let id = call.number("r").ok_or_else(no_resource)?;
    let one = server.store.resources(Some(id))?.into_iter().next();
    one.ok_or_else(no_resource)
}

/// The format of the address, if it is one that this can have.
fn format(r: &Resource, call: &Call) -> std::result::Result<&'static str, Refusal> {
    let asked = call.part("f").unwrap_or_default();
    let known = r.sort.formats().iter().find(|f| **f == asked);
    known.copied().ok_or_else(no_resource)
}

fn say(server: &Server, keeper: &Keeper, call: &Call, what: &str, r: &Resource) -> Result<()> {
    note(server, keeper.me(), call, what, &r.name)
}

pub fn library(server: &Server, keeper: &Keeper, _: &Call) -> Said {
    let mut all = server.store.resources(None)?;
    server.library.count(keeper, &mut all);
    Ok(Answer::json(&all))
}

/// The texts about one, as they are kept.
fn checked(r: Resource) -> Result<Resource> {
    let name = clean(&r.name, 200);
    if name.is_empty() {
        return Err(Error::new("server.no_name", &[]));
    }
    Ok(Resource {
        name,
        client: clean(&r.client, 200),
        subject: clean(&r.subject, 200),
        domain: clean(&r.domain, 200),
        description: clean(&r.description, 2000),
        ..r
    })
}

pub fn create(server: &Server, keeper: &Keeper, call: &Call) -> Said {
    let mut asked = checked(call.json()?)?;
    let code = |code: &str| code.parse::<Language>().map(|l| l.code().to_owned());
    (asked.source, asked.target) = (code(&asked.source)?, code(&asked.target)?);
    let id = server.library.create(server, keeper, &asked)?;
    say(server, keeper, call, "resource_added", &asked)?;
    let new = server.store.resources(Some(id))?.into_iter().next();
    Ok(Answer::json(&new.ok_or_else(no_resource)?))
}

pub fn change(server: &Server, keeper: &Keeper, call: &Call) -> Said {
    let before = one(server, call)?;
    let asked = checked(call.json()?)?;
    let new = Resource {
        name: asked.name,
        client: asked.client,
        subject: asked.subject,
        domain: asked.domain,
        description: asked.description,
        ..before
    };
    server.store.change_resource(&new)?;
    server.library.rename(keeper, &new)?;
    say(server, keeper, call, "resource_changed", &new)?;
    Ok(Answer::json(&new))
}

pub fn remove(server: &Server, keeper: &Keeper, call: &Call) -> Said {
    let r = one(server, call)?;
    server.library.remove(server, keeper, &r)?;
    say(server, keeper, call, "resource_removed", &r)?;
    Ok(Answer::done())
}

pub fn bring(server: &Server, keeper: &Keeper, call: &Call) -> Said {
    let r = one(server, call)?;
    let format = format(&r, call)?;
    let done = server.library.bring(keeper, &r, call.file()?, format)?;
    say(server, keeper, call, "resource_brought", &r)?;
    Ok(Answer::json(&done))
}

pub fn file(server: &Server, keeper: &Keeper, call: &Call) -> Said {
    let r = one(server, call)?;
    let format = format(&r, call)?;
    let to = server.arriving()?;
    server.library.write(keeper, &r, &to, format)?;
    say(server, keeper, call, "resource_copied", &r)?;
    Ok(Answer::file(to))
}

pub fn versions(server: &Server, keeper: &Keeper, call: &Call) -> Said {
    let r = one(server, call)?;
    Ok(Answer::json(&server.library.versions(keeper, &r)?))
}

pub fn restore(server: &Server, keeper: &Keeper, call: &Call) -> Said {
    let r = one(server, call)?;
    let at = call.number("v").unwrap_or_default();
    server.library.restore(server, keeper, &r, at)?;
    say(server, keeper, call, "resource_restored", &r)?;
    Ok(Answer::done())
}

/// Some entries of one, and how many there are.
pub fn look(server: &Server, keeper: &Keeper, call: &Call) -> Said {
    let r = one(server, call)?;
    let asked: Look = call.json()?;
    let mut out = Pairs::default();
    if r.sort == Sort::Tm {
        let tm = server.library.look(keeper, &r)?;
        let filter = tm::Filter {
            words: asked.words,
            order: tm::Order::Newest,
            ..tm::Filter::default()
        };
        let all = tm.list(&filter, &AtomicBool::new(false))?;
        out.all = all.len();
        for l in all.iter().skip(asked.from).take(ROWS) {
            let Some(m) = tm.get(l.id)? else { continue };
            let (e, at) = (m.entry, l.id);
            out.rows.push(Pair {
                id: at,
                source: e.source.spelled(),
                target: e.target.spelled(),
                note: e.document,
                by: e.changed_by,
                at: if e.changed_at == 0 {
                    String::new()
                } else {
                    day_and_time(e.changed_at)
                },
            });
        }
        return Ok(Answer::json(&out));
    }
    let entries = server.library.terms(keeper, &r)?;
    let filter = terms::Filter {
        words: asked.words,
        ..terms::Filter::default()
    };
    let all = filter.list(&entries);
    out.all = all.len();
    let texts = |all: &[Term]| {
        let all: Vec<&str> = all.iter().map(|t| t.text.as_str()).collect();
        all.join("; ")
    };
    let shown = all.iter().skip(asked.from).take(ROWS);
    out.rows = shown
        .filter_map(|l| {
            let e = entries.get(l.at)?;
            let changed = !e.changed_on.is_empty();
            Some(Pair {
                id: i64::try_from(l.at).unwrap_or_default(),
                source: texts(&e.source),
                target: texts(&e.target),
                note: e.note.clone(),
                by: if changed { &e.changed_by } else { &e.made_by }.clone(),
                at: if changed { &e.changed_on } else { &e.made_on }.clone(),
            })
        })
        .collect();
    Ok(Answer::json(&out))
}

// ----- what a project uses

pub fn uses(server: &Server, speaking: &Speaking, _: &Call) -> Said {
    let all = server.store.uses(speaking.project(), speaking.language())?;
    Ok(Answer::json(&all))
}

/// The language of the address, which the project has.
pub fn target(managed: &Managed, call: &Call) -> std::result::Result<Language, Refusal> {
    let asked = call.part("l").and_then(|l| l.parse().ok());
    let known = |l: &Language| managed.seen().about().targets.contains(l);
    asked
        .filter(known)
        .ok_or_else(|| Refusal::new(404, "server.no_language"))
}

pub fn link(server: &Server, managed: &Managed, call: &Call) -> Said {
    let (language, r) = (target(managed, call)?, one(server, call)?);
    let asked: Linked = call.json()?;
    let source: Option<Language> = managed.seen().about().source.parse().ok();
    let fits = |code: &str, l: &Language| code.parse::<Language>().is_ok_and(|c| c.same_base(l));
    if !source.is_some_and(|s| fits(&r.source, &s)) || !fits(&r.target, &language) {
        return Err(Error::new("server.other_languages", &[&r.name, &r.source, &r.target]).into());
    }
    let project = managed.project();
    server.store.link(project, &language, &r, asked.writes)?;
    linked(server, managed, call, &language, &r)
}

pub fn unlink(server: &Server, managed: &Managed, call: &Call) -> Said {
    let (language, r) = (target(managed, call)?, one(server, call)?);
    server.store.unlink(managed.project(), &language, r.id)?;
    linked(server, managed, call, &language, &r)
}

fn linked(
    server: &Server,
    managed: &Managed,
    call: &Call,
    language: &Language,
    r: &Resource,
) -> Said {
    server.library.linked();
    let about = format!(
        "{}, {}: {}",
        managed.seen().about().name,
        language.code(),
        r.name
    );
    note(server, managed.seen().me(), call, "resource_used", &about)?;
    let all = server.store.uses(managed.project(), language)?;
    Ok(Answer::json(&all))
}

/// A copy of a term base that the project uses.
pub fn terms(server: &Server, speaking: &Speaking, call: &Call) -> Said {
    let id = call.number("r").ok_or_else(no_resource)?;
    let to: PathBuf = server.arriving()?;
    server.library.copy_terms(server, speaking, id, &to)?;
    Ok(Answer::file(to))
}

pub fn add_term(server: &Server, speaking: &Speaking, call: &Call) -> Said {
    let asked: NewTerm = call.json()?;
    server.library.add_term(server, speaking, &asked)?;
    Ok(Answer::done())
}

/// Searches again if the project was built anew just then.
fn searched<T>(mut once: impl FnMut() -> Result<Option<T>>) -> Result<T> {
    for _ in 0..3 {
        if let Some(found) = once()? {
            return Ok(found);
        }
    }
    Err(Error::new("server.trouble", &[&"search"]))
}

/// The matches for a segment that the person may read.
pub fn matches(server: &Server, reading: &Reading, call: &Call) -> Said {
    let none = || Error::new("server.no_segment", &[]);
    let id = call.number("s").ok_or_else(none)?;
    let (document, language) = (reading.document(), reading.language().clone());
    let reach = reading.reach().clone();
    let tms = server.library.tms(server, reading, &language)?;
    let (source, offers) = searched(|| {
        let (language, reach) = (language.clone(), reach.clone());
        let (books, wanted) = server.projects.with_desk(reading, move |desk| {
            let plan = desk.plan(document, &language)?;
            if !plan.places.contains_key(&id) || !reach.has(plan.slice(id)) {
                return Err(none());
            }
            let wanted = desk.wanted(document, &language, id)?;
            Ok((desk.books(&language)?, wanted))
        })?;
        let source = wanted.source.clone();
        let offers = books.ask(&tms, move |shelf| shelf.find(&wanted, LOWEST, MATCHES))?;
        Ok(offers.map(|o| (source, o)))
    })?;
    let found = offers.into_iter().map(|o| Match {
        rate: o.found.rate,
        source: o.found.entry.source.spelled(),
        target: o.fitted(&source).spelled(),
        from: match o.from {
            From::Project => String::new(),
            From::Memory(name) => name,
        },
        document: o.found.entry.document,
        by: o.found.entry.changed_by,
        at: o.found.entry.changed_at,
    });
    Ok(Answer::json(&found.collect::<Vec<_>>()))
}

/// The rate of the best match for each of some segments; 0: there is none.
pub fn rates(server: &Server, speaking: &Speaking, call: &Call) -> Said {
    let mut ids: Vec<i64> = call.json()?;
    let eyes = speaking.eyes();
    let tms = server.library.tms(server, speaking, speaking.language())?;
    let (books, wanted) = server.projects.with_desk(speaking, move |desk| {
        let documents = eyes.documents(&desk.project)?;
        let sight = desk.sight(eyes.language(), documents)?;
        ids.retain(|id| sight.among.contains(id));
        ids.truncate(RATES);
        let mut wanted = Vec::with_capacity(ids.len());
        for id in ids {
            let of = desk.project.documents_of(&[id])?;
            for document in of {
                wanted.push(desk.wanted(document, eyes.language(), id)?);
            }
        }
        Ok((desk.books(eyes.language())?, wanted))
    })?;
    // one by one, so that those who look at a single segment get in between
    let mut rates: Vec<(i64, u8)> = Vec::with_capacity(wanted.len());
    for w in wanted {
        let id = w.segment;
        let Some(rate) = books.ask(&tms, move |shelf| shelf.rate(&w))? else {
            break;
        };
        rates.push((id, rate.unwrap_or_default()));
    }
    Ok(Answer::json(&rates))
}

/// Looks for words in the whole project for a language, and in its TMs, as in the Java version: whoever translates a
/// slice wants to know how the others have said it.
pub fn concordance(server: &Server, speaking: &Speaking, call: &Call) -> Said {
    let asked: wire::Search = call.json()?;
    let language = speaking.language().clone();
    let options = Options {
        query: asked.query,
        side: match asked.side.as_str() {
            "source" => Side::Source,
            "target" => Side::Target,
            _ => Side::Both,
        },
        whole_words: !asked.inside,
        endings: asked.endings,
        match_case: asked.match_case,
    };
    let tms = server.library.tms(server, speaking, &language)?;
    let begun = Instant::now();
    // the project's own first; its TMs then without it, so that others go on meanwhile
    let (mut search, mut goes_on) = searched(|| {
        let (language, options) = (language.clone(), options.clone());
        let (books, mut search) = server.projects.with_desk(speaking, move |desk| {
            let words = [desk.project.source(), &language].map(tm::words::Words::of);
            let search = Search::new(&options, words[0], words[1])?;
            Ok((desk.books(&language)?, search))
        })?;
        books.ask(&tms, move |shelf| {
            let goes_on = shelf.look(&mut search)?;
            Ok((search, goes_on))
        })
    })?;
    let mut late = false;
    for (n, (file, _)) in tms.files.iter().enumerate() {
        if !goes_on || late {
            break;
        }
        let mut seen = 0_usize;
        Memory::open(file)?.each(|m| {
            seen += 1;
            late = seen.is_multiple_of(1000) && begun.elapsed() > LONGEST;
            goes_on = search.look(n + 1, m.id, &m.entry);
            Ok(goes_on && !late)
        })?;
    }
    let found = search.finish();
    let pair = |r: std::ops::Range<usize>| (r.start, r.end);
    let hits = found.hits.into_iter().map(|h| Hit {
        from: match h.from.checked_sub(1) {
            None => String::new(),
            Some(n) => tms.names.get(n).cloned().unwrap_or_default(),
        },
        source: h.source,
        target: h.target,
        in_target: h.in_target,
        found: h.found.into_iter().map(pair).collect(),
        guess: h.guess.map(pair),
        document: h.document,
        by: h.changed_by,
        at: h.changed_at,
    });
    Ok(Answer::json(&Hits {
        hits: hits.collect(),
        more: found.more || late,
        translations: found.translations,
    }))
}
