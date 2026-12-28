// SPDX-License-Identifier: GPL-3.0-or-later
//! What a project does by itself.

use std::{path::Path, process::ExitCode};

use omegaq_core::{
    Language,
    actions::{Around, When},
    message,
    project::{DocumentId, Project, SegmentId, Unconfirmed},
    tm::analysis::Weights,
    workflow::Step,
};

use crate::{
    args::Args,
    commands::{Done, Failure, chosen, documents, fail, say, time},
    text,
};

const NAMES: [(&str, When); 5] = [
    ("import", When::Import),
    ("update", When::Update),
    ("t", When::Translator),
    ("r1", When::Reviewer1),
    ("r2", When::Reviewer2),
];

/// Shows the actions, or does those of `--run`.
pub fn actions(project: &mut Project, path: &Path, args: &mut Args) -> Done {
    let run = args.value("run");
    let languages = chosen(project, args)?;
    args.end()?;
    let documents = documents(project, args)?;
    let Some(run) = run else {
        let all = project.actions()?;
        if all.is_empty() {
            say(&text("actions.none", &[]));
        }
        for (i, a) in all.iter().enumerate() {
            let when = message::text(a.when.name(), &[]);
            say(&text("actions.line", &[&(i + 1), &when, &a.describe()]));
        }
        return Ok(ExitCode::SUCCESS);
    };
    let Some((_, when)) = NAMES.iter().find(|(name, _)| *name == run) else {
        return fail("actions.when", &[&run]);
    };
    let ids: Vec<DocumentId> = documents.iter().map(|d| d.id).collect();
    if run_all(project, path, *when, &ids, &languages)? {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::FAILURE)
    }
}

/// Does what the project does by itself then. One that fails does not stop the others. Whether all went well.
pub fn run_all(
    project: &mut Project,
    path: &Path,
    when: When,
    documents: &[DocumentId],
    languages: &[Language],
) -> Result<bool, Failure> {
    let actions = project.actions_for(when)?;
    if documents.is_empty() {
        return Ok(true);
    }
    let moment = time(Project::time()).replace(':', ".");
    let around = Around {
        moment: &moment,
        weights: Weights::default(),
        word: |key| text(&format!("analyse.{key}"), &[]),
    };
    let mut good = true;
    for action in actions {
        for language in languages {
            let unconfirmed = Unconfirmed::default();
            let done = project
                .prepare(path, action, documents, language, unconfirmed)
                .and_then(|ready| ready.run(around, &|| true));
            let line = match done {
                Ok(Some(outcome)) => project.finish(outcome)?,
                Ok(None) => continue,
                Err(e) => project.not_done(&action.describe(), &e)?,
            };
            good &= !line.failed;
            say(&line.said);
            if let Some(file) = &line.file {
                say(&format!("   {}", file.display()));
            }
        }
    }
    Ok(good)
}

/// After somebody has confirmed segments: is a document finished with them?
pub fn after_confirming(
    project: &mut Project,
    path: &Path,
    segments: &[SegmentId],
    step: Step,
    language: &Language,
) -> Result<(), Failure> {
    let when = When::done(step);
    if project.actions_for(when)?.is_empty() {
        return Ok(());
    }
    let documents = project.done_with(segments, language, step)?;
    run_all(
        project,
        path,
        when,
        &documents,
        std::slice::from_ref(language),
    )?;
    Ok(())
}
