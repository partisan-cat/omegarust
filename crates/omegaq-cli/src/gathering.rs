// SPDX-License-Identifier: GPL-3.0-or-later
//! What can be had from texts that are there: terms from sources, entries for a TM from an old document and its
//! translation, and what the reviewers changed.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    process::ExitCode,
};

use omegaq_core::{
    align::Alignment,
    project::{Project, compare::Against},
    terms::{
        Base, By,
        extract::{Options, extract, known},
    },
    tm::{Memory, tmx},
    workflow::Role,
};

use crate::{
    args::Args,
    commands::{Done, documents, fail, one_language, role, say, stem, time, write},
    text,
};

/// The words that come back often in the sources, as candidates for the term base.
pub fn terms(project: &mut Project, path: &Path, args: &mut Args) -> Done {
    let language = one_language(project, args)?;
    let mut options = Options::default();
    for (name, number) in [
        ("times", &mut options.times),
        ("words", &mut options.words),
        ("letters", &mut options.letters),
    ] {
        if let Some(value) = args.value(name) {
            *number = value.parse()?;
        }
    }
    options.known = args.flag("known");
    let csv = args.value("csv").map(PathBuf::from);
    let base = args.value("add-to").map(PathBuf::from);
    let no_term = args.value("no-term");
    args.end()?;
    if let Some(term) = no_term {
        project.reject_terms(&[term.trim().to_lowercase()], true)?;
        say(&text("extract.rejected", &[&term]));
        return Ok(ExitCode::SUCCESS);
    }
    let documents: Vec<i64> = documents(project, args)?.iter().map(|d| d.id).collect();
    let texts = project.for_extraction(&documents, &language)?;
    let found = extract(
        &texts,
        [project.source(), &language],
        &options,
        &known(project, path, &language)?,
        &project.rejected_terms()?,
        &|| true,
    )
    .unwrap_or_default();
    if csv.is_none() && base.is_none() {
        for c in &found.candidates {
            let guess = c.guess.as_deref().unwrap_or("-");
            say(&text("extract.line", &[&c.times, &c.term, &guess]));
        }
    }
    say(&text(
        "extract.found",
        &[&found.candidates.len(), &found.known, &found.rejected],
    ));
    if let Some(to) = csv {
        write(&to, found.csv().as_bytes())?;
        say(&text("export.done", &[&to.display()]));
    }
    if let Some(to) = base {
        let entries = found.candidates.iter().filter(|c| !c.known);
        let entries: Vec<_> = entries
            .filter_map(|c| Some(c.entry(c.guess.as_deref()?, project.name())))
            .collect();
        let at = time(Project::time());
        let by = By {
            person: project.person(),
            at: &at,
        };
        let added = Base::open(&to, project.source(), &language)?.add_new(&entries, by)?;
        say(&text("extract.added", &[&added, &to.display()]));
    }
    Ok(ExitCode::SUCCESS)
}

/// A document and its translation become entries of a TM.
pub fn align(args: &mut Args) -> Done {
    let person = crate::commands::person(args);
    let (Some(from), Some(to)) = (args.value("from"), args.value("to")) else {
        return fail("missing", &[&"align", &"--from, --to"]);
    };
    let (from, to) = (from.parse()?, to.parse()?);
    let sentences = !args.flag("paragraphs");
    let all = args.flag("all");
    let tm = args.value("tm").map(PathBuf::from);
    let csv = args.value("csv").map(PathBuf::from);
    args.end()?;
    let files = [args.path("SOURCE")?, args.path("TRANSLATION")?];
    let mut aligned = Alignment::of([&files[0], &files[1]], [&from, &to], sentences)?;
    if all {
        for row in 0..aligned.rows.len() {
            aligned.take(row, true);
        }
    }
    let taken = aligned.rows.iter().filter(|r| r.take).count();
    let doubtful = aligned.rows.iter().filter(|r| r.doubtful).count();
    if tm.is_none() && csv.is_none() {
        for (i, row) in aligned.rows.iter().enumerate() {
            let mark = if row.take { "+" } else { "?" };
            say(&format!(
                "{mark} {:>3}% {}",
                row.confidence,
                aligned.source(i).spelled()
            ));
            say(&format!("       {}", aligned.target(i).spelled()));
        }
    }
    say(&text(
        "align.found",
        &[&aligned.rows.len(), &taken, &doubtful],
    ));
    if let Some(to) = csv {
        write(&to, aligned.csv().as_bytes())?;
        say(&text("export.done", &[&to.display()]));
    }
    if let Some(path) = tm {
        let mut tm = if path.exists() {
            Memory::open(&path)?
        } else {
            Memory::create(&path, &stem(&path), &from, &to)?
        };
        let done = aligned.put(&mut tm, &person, Project::time())?;
        let with: [&dyn std::fmt::Display; 4] =
            [&path.display(), &done.added, &done.replaced, &done.same];
        say(&text("align.written", &with));
    }
    Ok(ExitCode::SUCCESS)
}

/// The translations now, against the translator's last ones or those of a moment.
pub fn compare(project: &Project, args: &mut Args) -> Done {
    let language = one_language(project, args)?;
    let against = match args.value("since") {
        Some(at) => match tmx::time(&at) {
            Some(ms) => Against::Moment(ms),
            None => return fail("compare.since", &[&at]),
        },
        None => match role(args)? {
            Role::Works(step) => Against::Step(step),
            Role::Lqa => return fail("role", &[&"lqa"]),
        },
    };
    let html = args.value("html").map(PathBuf::from);
    let csv = args.value("csv").map(PathBuf::from);
    args.end()?;
    let documents: HashSet<i64> = documents(project, args)?.iter().map(|d| d.id).collect();
    let documents: Vec<i64> = documents.into_iter().collect();
    let done = project.compare(&documents, &language, against)?;
    if html.is_none() && csv.is_none() {
        for l in &done.lines {
            say(&format!("{} {}%", l.segment, l.percent));
            say(&format!(
                "   {}",
                text("compare.was", &[&l.before_by, &l.before.spelled()])
            ));
            say(&format!(
                "   {}",
                text("compare.is", &[&l.after_by, &l.after.spelled()])
            ));
        }
    }
    for line in done.summary() {
        say(&line);
    }
    if let Some(to) = csv {
        write(&to, done.csv().as_bytes())?;
        say(&text("export.done", &[&to.display()]));
    }
    if let Some(to) = html {
        let about = format!("{language} · {}", time(Project::time()));
        write(&to, done.html(&about).as_bytes())?;
        say(&text("export.done", &[&to.display()]));
    }
    Ok(ExitCode::SUCCESS)
}
