// SPDX-License-Identifier: GPL-3.0-or-later
//! A new version of a document.

use std::{path::Path, process::ExitCode};

use omegaq_core::{
    Error,
    actions::When,
    files::write_whole,
    formats::read_file,
    message,
    project::{Choices, Fate, Project, Takes},
};

use crate::{
    actions,
    args::Args,
    commands::{Done, fail, say},
    text,
};

/// Compares the new file with the document, says what would change, and puts it in unless it is only to be tried.
pub fn update(project: &mut Project, path: &Path, args: &mut Args) -> Done {
    let file = args.path("FILE")?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let of = args.value("document").unwrap_or_else(|| name.to_string());
    let takes = match args.value("revision").as_deref() {
        None => None,
        Some("confirmed") => Some(Takes::Confirmed),
        Some("reviewer2") => Some(Takes::Reviewer2),
        Some("all") => Some(Takes::All),
        Some(other) => return fail("update.revision", &[&other]),
    };
    let level = match args.value("status").as_deref() {
        None => 0,
        Some("t") => 1,
        Some("r1") => 2,
        Some("r2") => 3,
        Some(other) => return fail("role", &[&other]),
    };
    let choices = Choices {
        revision: takes.is_some(),
        takes: takes.unwrap_or_default(),
        level,
        lock: args.flag("lock"),
        by_names: args.flag("by-names"),
        keep_old: args.flag("keep-old"),
        from: None,
    };
    let only = args.flag("try");
    let csv = args.value("csv");
    let quiet = args.flag("no-actions");
    args.end()?;

    let Some(document) = project.document(&of)? else {
        return fail("which.document", &[&of]);
    };
    let update = project.read_update(document.id, &name, &read_file(&file)?, None, &choices)?;
    for finding in &update.findings {
        say(&finding.said);
    }
    let targets: Vec<_> = project.targets().cloned().collect();
    for language in &targets {
        let sums = update.sums(language);
        let bands = Fate::ALL.map(|f| {
            let band = sums.of(f);
            let name = message::text(f.key(), &[]);
            text("update.band", &[&name, &band.segments, &band.words])
        });
        say(&format!("[{language}] {}", bands.join(", ")));
    }
    if let Some(to) = csv {
        let report = project.update_report(&[&update])?;
        write_whole(Path::new(&to), report.as_bytes())?;
        say(&text("export.done", &[&to]));
    }
    if !update.is_ready() {
        return Err(Error::new("update.not_ready", &[]).into());
    }
    if only {
        return Ok(ExitCode::SUCCESS);
    }
    project.update_document(&update, &choices)?;
    say(&text("update.done", &[&of]));
    if !quiet {
        actions::run_all(project, path, When::Update, &[document.id], &targets)?;
    }
    Ok(ExitCode::SUCCESS)
}
