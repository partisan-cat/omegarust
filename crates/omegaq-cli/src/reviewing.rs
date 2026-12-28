// SPDX-License-Identifier: GPL-3.0-or-later
//! Review files: out for somebody who works in Word, Excel or another program, and back.

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

use omegaq_core::{
    formats::read_file,
    project::Project,
    review::{self, Kind, Options},
    tm::shelf::remember,
    workflow::Role,
};

use crate::{
    actions,
    args::Args,
    commands::{Done, chosen, documents, fail, one_language, role, say, write},
    text,
};

pub fn out(project: &Project, path: &Path, args: &mut Args) -> Done {
    let languages = chosen(project, args)?;
    let kind = args.value("kind").unwrap_or_else(|| "docx".to_owned());
    let Some(kind) = Kind::ALL.into_iter().find(|k| k.name() == kind) else {
        return fail("review.kind", &[&kind]);
    };
    let beside = path.parent().unwrap_or(Path::new("")).join("review");
    let folder = args.value("out").map_or(beside, PathBuf::from);
    let options = Options {
        kind,
        names: !args.flag("no-names"),
        protect: !args.flag("open"),
    };
    let replace = args.flag("replace");
    args.end()?;
    for document in documents(project, args)? {
        for language in &languages {
            let file = folder.join(kind.file_name(&document.name, language));
            if file.exists() && !replace {
                return fail("export.exists", &[&file.display()]);
            }
            let bytes = project.review(&document.name, &[document.id], language, None, options)?;
            std::fs::create_dir_all(&folder)?;
            write(&file, &bytes)?;
            say(&text("export.done", &[&file.display()]));
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub fn back(project: &mut Project, path: &Path, args: &mut Args) -> Done {
    let language = one_language(project, args)?;
    let role = role(args)?;
    let by = args.value("by");
    let person = by.unwrap_or_else(|| project.person().to_owned());
    let file = args.path("FILE")?;
    args.end()?;
    let rows = review::read(&read_file(&file)?)?;
    let taken = project.take_review(&language, role, &rows, &person)?;
    say(&text(
        "review.taken",
        &[
            &taken.rows,
            &taken.changed,
            &taken.confirmed,
            &taken.comments,
        ],
    ));
    if taken.left > 0 {
        say(&text("review.left", &[&taken.left]));
    }
    if taken.missing > 0 {
        say(&text("review.missing", &[&taken.missing]));
    }
    for (document, number) in &taken.newer {
        say(&text("review.newer", &[document, number]));
    }
    if let Role::Works(step) = role {
        remember(project, path, &language, &taken.news)?;
        actions::after_confirming(project, path, &taken.news, step, &language)?;
    }
    Ok(ExitCode::SUCCESS)
}
