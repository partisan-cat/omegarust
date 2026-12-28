// SPDX-License-Identifier: GPL-3.0-or-later
//! Translation kits, and the segments that have two versions when one came back.

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

use omegaq_core::{
    files::file_name,
    formats::read_file,
    kit::{self, Part, Wish},
    message,
    project::{Project, SegmentId, waiting::Waiting},
    review::Kind,
    tm::shelf::remember,
    workflow::Role,
};

use crate::{
    actions,
    args::Args,
    commands::{Done, chosen, documents, fail, one_language, role, say, time, write},
    text,
};

/// Makes a kit.
pub fn make(project: &mut Project, path: &Path, args: &mut Args) -> Done {
    let language = one_language(project, args)?;
    let Role::Works(step) = role(args)? else {
        return fail("role", &[&"lqa"]);
    };
    let Some(person) = args.value("for") else {
        return fail("missing", &[&"kit", &"--for"]);
    };
    let kind = args.value("kind").unwrap_or_else(|| "xliff-1.2".to_owned());
    let kinds = [Kind::Xliff12, Kind::Xliff20, Kind::Xliff22];
    let Some(kind) = kinds.into_iter().find(|k| k.name() == kind) else {
        return fail("review.kind", &[&kind]);
    };
    let lowest = args.value("lowest").map_or(Ok(75), |n| n.parse())?;
    let slice = args.value("slice");
    let out = args.value("out").map(PathBuf::from);
    let replace = args.flag("replace");
    args.end()?;
    let parts = documents(project, args)?.into_iter().map(|d| Part {
        document: d.id,
        name: d.name,
        slice: slice.clone(),
    });
    let wish = Wish {
        person,
        step,
        language,
        parts: parts.collect(),
        kind,
        lowest,
    };
    let to = out.unwrap_or_else(|| {
        let with: [&dyn std::fmt::Display; 3] = [&project.name(), &wish.language, &wish.person];
        path.with_file_name(file_name(&text("kit.file", &with)))
    });
    if to.exists() && !replace {
        return fail("export.exists", &[&to.display()]);
    }
    let Some(made) = project.prepare_kit(path, &wish)?.run(&|| true)? else {
        return Ok(ExitCode::FAILURE);
    };
    write(&to, &made.bytes)?;
    project.keep_kit(&made.kit)?;
    say(&text(
        "kit.made",
        &[
            &to.display(),
            &made.kit.segments,
            &made.matches,
            &made.terms,
        ],
    ));
    Ok(ExitCode::SUCCESS)
}

pub fn list(project: &Project, args: &Args) -> Done {
    args.end()?;
    let all = project.kits()?;
    if all.is_empty() {
        say(&text("kit.none", &[]));
    }
    for k in all {
        let parts: Vec<String> = k.parts.iter().map(Part::label).collect();
        let step = message::text(k.step.key(), &[]);
        let with: [&dyn std::fmt::Display; 6] = [
            &k.id,
            &k.person,
            &step,
            &k.language,
            &k.segments,
            &parts.join(", "),
        ];
        say(&text("kit.line", &with));
        if let Some(b) = k.back {
            say(&text(
                "kit.line.back",
                &[&time(b.at), &b.changed, &b.confirmed, &b.aside],
            ));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Takes one that came back.
pub fn back(project: &mut Project, path: &Path, args: &mut Args) -> Done {
    let id = args.value("kit");
    let file = args.path("FILE")?;
    args.end()?;
    let files = kit::read(&read_file(&file)?)?;
    let id = id.or(files.kit).unwrap_or_default();
    let Some(kit) = project.kits()?.into_iter().find(|k| k.id == id) else {
        return fail("kit.unknown", &[&id]);
    };
    let (kit, taken) = project.take_kit(&kit, &files.rows)?;
    say(&text(
        "kit.taken",
        &[&kit.person, &taken.rows, &taken.changed, &taken.confirmed],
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
    remember(project, path, &kit.language, &taken.news)?;
    actions::after_confirming(project, path, &taken.news, kit.step, &kit.language)?;
    Ok(ExitCode::SUCCESS)
}

/// Shows the segments with two versions, or chooses.
pub fn versions(project: &mut Project, args: &mut Args) -> Done {
    let languages = chosen(project, args)?;
    let (theirs, ours) = (args.flag("theirs"), args.flag("ours"));
    args.end()?;
    let only: Option<SegmentId> = match args.next() {
        Some(word) => Some(word.to_string_lossy().parse()?),
        None => None,
    };
    let mut all: Vec<Waiting> = Vec::new();
    for language in &languages {
        for two in project.two_versions(language)? {
            let w = two.waiting;
            if only.is_some_and(|id| id != w.segment) {
                continue;
            }
            if !theirs && !ours {
                let here = two.here.and_then(|(s, _)| Some(s.target()?.spelled()));
                let here = here.unwrap_or_else(|| text("versions.gone", &[]));
                say(&text("versions.source", &[&w.segment, language, &w.source]));
                say(&format!("   {}", text("versions.here", &[&here])));
                let with: [&dyn std::fmt::Display; 3] = [&w.by, &time(w.at), &w.text.spelled()];
                say(&format!("   {}", text("versions.theirs", &with)));
            }
            all.push(w);
        }
    }
    if all.is_empty() {
        say(&text("versions.none", &[]));
    } else if theirs || ours {
        let (left, why) = project.choose(&all, theirs)?;
        say(&text("versions.chosen", &[&(all.len() - left)]));
        if let Some(why) = why {
            say(&text("versions.left", &[&left, &why]));
            return Ok(ExitCode::FAILURE);
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// How far the project is, and who has what.
pub fn progress(project: &Project, args: &mut Args) -> Done {
    let html = args.value("html").map(PathBuf::from);
    let csv = args.value("csv").map(PathBuf::from);
    args.end()?;
    let day = |ms: i64| time(ms).split(' ').next().unwrap_or_default().to_owned();
    let report = project.progress_report(&day)?;
    let name = |l: &omegaq_core::Language| l.to_string();
    if html.is_none() && csv.is_none() {
        for l in &report.lines {
            let percents = report.heads().into_iter().zip(report.percents(&l.words));
            let percents: Vec<String> = percents.map(|(h, p)| format!("{h} {p}%")).collect();
            let stage = message::text(l.stage.name(), &[]);
            let with: [&dyn std::fmt::Display; 5] = [
                &l.document,
                &l.language,
                &stage,
                &l.words.all,
                &percents.join(", "),
            ];
            say(&text("progress.line", &with));
            if !l.people.is_empty() {
                say(&format!("   {}", l.people.join("; ")));
            }
        }
    }
    if let Some(to) = csv {
        write(&to, report.csv(&name).as_bytes())?;
        say(&text("export.done", &[&to.display()]));
    }
    if let Some(to) = html {
        let deadline = report.deadline.map(time).unwrap_or_default();
        let page = report.html(&time(Project::time()), &deadline, &name);
        write(&to, page.as_bytes())?;
        say(&text("export.done", &[&to.display()]));
    }
    Ok(ExitCode::SUCCESS)
}
