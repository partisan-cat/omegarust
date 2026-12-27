// SPDX-License-Identifier: GPL-3.0-or-later
//! The commands about TMs.

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

use omegaq_core::{
    Language,
    library::Pretranslation,
    project::{Document, Overwrite, Project, SegmentId, contexts, entry},
    tm::{
        From, Memory, Shelf, Wanted,
        analysis::{Analysis, Band, Bands, Weights, csv, number},
        concordance::Options,
        shelf::memories_of,
        tmx,
    },
    workflow::Role,
};

use crate::{
    args::Args,
    commands::{
        Done, Failure, chosen, documents, fail, line, one_language, role, say, stem, write,
    },
    text,
};

pub fn import(args: &mut Args) -> Done {
    let path = args.path("TM")?;
    let (from, to) = (args.value("from"), args.value("to"));
    let name = args.value("name").unwrap_or_else(|| stem(&path));
    args.end()?;
    let mut file = Some(args.path("FILE")?);
    let new = !path.exists();
    let mut memory = if new {
        let (Some(from), Some(to)) = (from, to) else {
            return fail("tm.import.languages", &[&path.display()]);
        };
        Memory::create(&path, &name, &from.parse()?, &to.parse()?)?
    } else {
        Memory::open(&path)?
    };
    while let Some(tmx) = file {
        let done = std::fs::File::open(&tmx)
            .map_err(|e| Failure(format!("{}: {e}", tmx.display())))
            .and_then(|f| tmx::import(f, &mut memory).map_err(Failure::from));
        let done = match done {
            Ok(done) => done,
            Err(e) => {
                // a TM with nothing in it helps nobody
                if new && memory.is_empty()? {
                    drop(memory);
                    std::fs::remove_file(&path)?;
                }
                return Err(e);
            }
        };
        say(&text(
            "tm.import.done",
            &[&tmx.display(), &done.entries, &done.left_out],
        ));
        file = args.next().map(PathBuf::from);
    }
    Ok(ExitCode::SUCCESS)
}

pub fn export(args: &mut Args) -> Done {
    let replace = args.flag("replace");
    args.end()?;
    let memory = Memory::open(&args.path("TM")?)?;
    let path = args.path("FILE")?;
    if path.exists() && !replace {
        return fail("export.exists", &[&path.display()]);
    }
    let mut other = path.as_os_str().to_owned();
    other.push(".new");
    let count = tmx::export(&memory, std::fs::File::create(&other)?)?;
    std::fs::rename(&other, &path)?;
    say(&text("tm.export.done", &[&path.display(), &count]));
    Ok(ExitCode::SUCCESS)
}

pub fn attach(project: &mut Project, path: &Path, args: &mut Args) -> Done {
    let languages = chosen(project, args)?;
    let (off, read_only) = (args.flag("off"), args.flag("read-only"));
    args.end()?;
    if let Some(tm) = args.next().map(PathBuf::from) {
        let tm = std::path::absolute(tm)?;
        for language in &languages {
            if off {
                let all = project.memories(language)?.into_iter();
                let folder = path.parent().unwrap_or(Path::new(""));
                for a in
                    all.filter(|a| std::path::absolute(folder.join(&a.path)).is_ok_and(|p| p == tm))
                {
                    project.detach(a.id)?;
                }
                continue;
            }
            Memory::open(&tm)?.is_for(project.source(), language)?;
            project.attach(language, &tm, !read_only)?;
        }
    }
    for language in &languages {
        let all = memories_of(project, path, language)?;
        if all.is_empty() {
            say(&text("tm.use.none", &[language]));
        }
        for (path, writes) in all {
            let how = if writes {
                "tm.use.writes"
            } else {
                "tm.use.read_only"
            };
            say(&format!(
                "{language}  {} ({})",
                path.display(),
                text(how, &[])
            ));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The project's shelf for a language. TMs that cannot be opened are told, and the others are used.
fn shelf(project: &Project, path: &Path, language: &Language) -> Result<Shelf, Failure> {
    let (shelf, errors) = Shelf::of(project, path, language)?;
    for e in errors {
        eprintln!("{}", text("error", &[&e]));
    }
    Ok(shelf)
}

/// The segments of a document, as things to find matches for.
fn wanted(project: &Project, document: i64, language: &Language) -> Result<Vec<Wanted>, Failure> {
    let segments = project.segments(document, language)?;
    let contexts = contexts(&segments);
    Ok(segments
        .into_iter()
        .zip(contexts)
        .filter(|(s, _)| !s.header)
        .map(|(s, context)| Wanted {
            segment: s.id,
            source: s.source,
            context,
        })
        .collect())
}

/// Puts a segment that was just confirmed in the TMs that take it.
pub fn confirmed(
    project: &Project,
    path: &Path,
    language: &Language,
    id: SegmentId,
) -> Result<(), Failure> {
    let writes = memories_of(project, path, language)?;
    if !writes.iter().any(|(_, writes)| *writes) {
        return Ok(());
    }
    for document in project.documents()? {
        let segments = project.segments(document.id, language)?;
        let Some(at) = segments.iter().position(|s| s.id == id) else {
            continue;
        };
        let context = contexts(&segments).swap_remove(at);
        let Some(entry) = entry(&segments[at], &context, &document.name) else {
            break;
        };
        for (path, _) in writes.iter().filter(|(_, writes)| *writes) {
            Memory::open(path)?.replace(&entry)?;
        }
        break;
    }
    Ok(())
}

fn rate(args: &mut Args, name: &str) -> Result<Option<u8>, Failure> {
    let Some(given) = args.value(name) else {
        return Ok(None);
    };
    match given.trim_end_matches('%').parse() {
        Ok(rate @ 50..=102) => Ok(Some(rate)),
        _ => fail("rate.wrong", &[&given]),
    }
}

fn source_of(from: &From) -> String {
    match from {
        From::Project => text("match.project", &[]),
        From::Memory(name) => name.clone(),
    }
}

pub fn matches(project: &Project, path: &Path, args: &mut Args) -> Done {
    let language = one_language(project, args)?;
    let lowest = rate(args, "lowest")?.unwrap_or(60);
    args.end()?;
    let number = args.words("NUMBER")?;
    let mut shelf = shelf(project, path, &language)?;
    for document in project.documents()? {
        let all = wanted(project, document.id, &language)?;
        let Some(wanted) = all.iter().find(|w| w.segment.to_string() == number) else {
            continue;
        };
        say(&line(&wanted.source));
        let offers = shelf.find(wanted, lowest, 9)?;
        if offers.is_empty() {
            say(&text("match.none", &[&lowest]));
        }
        for o in &offers {
            let e = &o.found.entry;
            say(&text("match.line", &[&o.found.rate, &line(&e.source)]));
            say(&format!("   = {}", line(&o.fitted(&wanted.source))));
            let by = format!("     {}  {}", source_of(&o.from), e.changed_by);
            say(by.trim_end());
        }
        return Ok(ExitCode::SUCCESS);
    }
    fail("number", &[&number])
}

pub fn concordance(project: &Project, path: &Path, args: &mut Args) -> Done {
    let language = one_language(project, args)?;
    let mut options = Options {
        endings: args.flag("endings"),
        whole_words: !args.flag("parts"),
        match_case: args.flag("case"),
        ..Options::default()
    };
    args.end()?;
    options.query = args.words("WORDS")?;
    let shelf = shelf(project, path, &language)?;
    let found = shelf.concordance(&options)?;
    if found.hits.is_empty() {
        say(&text("concordance.none", &[]));
        return Ok(ExitCode::SUCCESS);
    }
    let probably: Vec<String> = found
        .translations
        .iter()
        .take(5)
        .map(|(t, n)| format!("{t} ({n})"))
        .collect();
    if !probably.is_empty() {
        say(&text("concordance.translations", &[&probably.join(", ")]));
    }
    for hit in found.hits.iter().take(25) {
        say(&hit.source.replace('\n', "⏎"));
        say(&format!("   = {}", hit.target.replace('\n', "⏎")));
    }
    if found.more || found.hits.len() > 25 {
        say(&text("concordance.more", &[]));
    }
    Ok(ExitCode::SUCCESS)
}

pub fn analyse(project: &Project, path: &Path, args: &mut Args) -> Done {
    let languages = chosen(project, args)?;
    let file = args.value("csv").map(PathBuf::from);
    let mut weights = Weights::default();
    if let Some(typed) = args.value("weights") {
        let all: Result<Vec<u32>, _> = typed.split(',').map(|n| n.trim().parse()).collect();
        weights.percent = all
            .ok()
            .filter(|all| all.iter().all(|&n| n <= Weights::MOST_PERCENT))
            .and_then(|all| all.try_into().ok())
            .ok_or_else(|| Failure(text("analyse.weights", &[])))?;
    }
    args.end()?;
    if file.is_some() && languages.len() > 1 {
        one_language(project, args)?;
    }
    let documents = documents(project, args)?;
    for language in &languages {
        let mut shelf = shelf(project, path, language)?;
        let mut analysis = Analysis::default();
        let mut all = Vec::new();
        for document in &documents {
            let mut bands = Bands::default();
            for w in wanted(project, document.id, language)? {
                shelf.analyse(&mut analysis, &mut bands, &w, &document.name)?;
            }
            all.push((document.name.clone(), bands));
        }
        let mut total = Bands::default();
        all.iter().for_each(|(_, b)| total.add(b));
        for (name, bands) in &all {
            table(&text("analyse.head", &[name, language]), bands, &weights);
        }
        if all.len() > 1 {
            let name = text("analyse.total", &[]);
            table(&text("analyse.head", &[&name, language]), &total, &weights);
        }
        if let Some(file) = &file {
            let word = |key: &str| text(&format!("analyse.{key}"), &[]);
            write(file, csv(&all, &weights, &word).as_bytes())?;
            say(&text("export.done", &[&file.display()]));
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn table(head: &str, bands: &Bands, weights: &Weights) {
    say(head);
    let columns = ["segments", "words", "characters", "tags"];
    let heads: Vec<String> = columns
        .iter()
        .map(|c| format!("{:>11}", text(&format!("analyse.{c}"), &[])))
        .collect();
    say(&format!("  {:<12}{}", "", heads.concat()));
    let total = bands.total();
    let name = |band| match band {
        Band::Repetition => text("analyse.repetitions", &[]),
        Band::NoMatch => text("analyse.no_match", &[]),
        band => band.range().to_owned(),
    };
    let rows = Band::ALL.map(|b| (name(b), *bands.get(b)));
    for (name, l) in rows
        .into_iter()
        .chain([(text("analyse.total", &[]), total)])
    {
        say(&format!(
            "  {name:<12}{:>11}{:>11}{:>11}{:>11}",
            l.segments, l.size.words, l.size.characters, l.size.tags
        ));
    }
    let w = total.words;
    if w.all() > 0 {
        say(&format!(
            "  {}",
            text("analyse.fuzzy", &[&w.added, &w.replaced, &w.deleted])
        ));
    }
    let words = number(weights.words(bands));
    say(&format!("  {}: {words}", text("analyse.weighted", &[])));
}

pub fn pretranslate(project: &mut Project, path: &Path, args: &mut Args) -> Done {
    let languages = chosen(project, args)?;
    let role = role(args)?;
    let confirm = rate(args, "confirm")?;
    let lock = args.flag("lock");
    let how = Pretranslation {
        lowest: rate(args, "lowest")?.unwrap_or(100),
        confirm_from: confirm.unwrap_or(0),
        lock,
    };
    let overwrite = match args.value("overwrite").as_deref() {
        None | Some("nothing") => Overwrite::Nothing,
        Some("filled") => Overwrite::Filled,
        Some("unconfirmed") => Overwrite::Unconfirmed,
        Some(other) => return fail("overwrite.wrong", &[&other]),
    };
    args.end()?;
    let documents = documents(project, args)?;
    fill(project, path, &languages, &documents, role, how, overwrite)?;
    Ok(ExitCode::SUCCESS)
}

/// Pre-translates documents, and says what came of it.
pub fn fill(
    project: &mut Project,
    path: &Path,
    languages: &[Language],
    documents: &[Document],
    role: Role,
    how: Pretranslation,
    overwrite: Overwrite,
) -> Result<(), Failure> {
    let filling = how.filling();
    for language in languages {
        let mut shelf = shelf(project, path, language)?;
        for document in documents {
            let segments = project.segments(document.id, language)?;
            let free: Vec<SegmentId> = segments
                .iter()
                .filter(|s| overwrite.takes(s))
                .map(|s| s.id)
                .collect();
            let (mut fills, mut left) = (Vec::new(), 0);
            for w in wanted(project, document.id, language)? {
                if free.binary_search(&w.segment).is_err() && !free.contains(&w.segment) {
                    continue;
                }
                match shelf.fill(&w, &filling)? {
                    Some(fill) => fills.push(fill),
                    None => left += 1,
                }
            }
            project.fill(language, role, &fills, how.confirms(), how.lock)?;
            let sure = if how.confirms() {
                fills.iter().filter(|f| f.sure).count()
            } else {
                0
            };
            let unclear = fills.iter().filter(|f| f.unclear).count();
            say(&text(
                "pretranslate.done",
                &[&document.name, language, &fills.len(), &sure, &left],
            ));
            if unclear > 0 && (how.confirms() || how.lock) {
                say(&text("pretranslate.unclear", &[&unclear]));
            }
        }
    }
    Ok(())
}
