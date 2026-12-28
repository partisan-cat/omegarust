// SPDX-License-Identifier: GPL-3.0-or-later
//! LQA: its errors and score, the report, and corrections into the client's table.

use std::{path::PathBuf, process::ExitCode};

use omegaq_core::{
    formats::read_file,
    message,
    project::{
        Project, Severity,
        corrections::{Correction, Fit, What},
        lqa::{Answer, Found},
    },
    tm::tmx,
};

use crate::{
    args::Args,
    commands::{Done, documents, fail, one_language, role, say, time, write},
    text,
};

/// Shows the errors and the score, or changes how LQA works.
pub fn show(project: &mut Project, args: &mut Args) -> Done {
    let language = one_language(project, args)?;
    let report = args.value("report").map(PathBuf::from);
    let corrects = match args.value("corrects").as_deref() {
        None => None,
        Some("yes") => Some(true),
        Some("no") => Some(false),
        Some(other) => return fail("lqa.corrects", &[&other]),
    };
    args.end()?;
    if let Some(corrects) = corrects {
        let mut lqa = project.lqa().clone();
        lqa.corrects = corrects;
        project.set_lqa(&lqa)?;
        let key = if corrects { "lqa.may" } else { "lqa.may_not" };
        say(&text(key, &[]));
    }
    let documents: Vec<i64> = documents(project, args)?.iter().map(|d| d.id).collect();
    if let Some(to) = report {
        let made = project.lqa_report(&documents, &language)?;
        write(
            &to,
            &made.excel(&language.to_string(), &time(Project::time()))?,
        )?;
        say(&text("export.done", &[&to.display()]));
        return Ok(ExitCode::SUCCESS);
    }
    let (score, errors) = project.lqa_score(&documents, &language)?;
    for placed in &errors {
        let e = &placed.error;
        let [severity, state] =
            [e.severity.key(), e.state.key()].map(|key| message::text(key, &[]));
        let with: [&dyn std::fmt::Display; 6] =
            [&e.id, &e.segment, &severity, &e.category, &state, &e.note];
        say(&text("lqa.line", &with));
        if let Some(new) = &e.proposal {
            say(&format!("   {}", new.spelled()));
        }
    }
    let percent = (score.score * 1000.0 + 1e-6).floor() / 10.0;
    let with: [&dyn std::fmt::Display; 4] = [&percent, &score.points, &score.words, &score.errors];
    say(&text("lqa.score", &with));
    Ok(ExitCode::SUCCESS)
}

/// Records an error.
pub fn record(project: &mut Project, args: &mut Args) -> Done {
    let language = one_language(project, args)?;
    let role = role(args)?;
    let severity = args.value("severity").unwrap_or_else(|| "minor".to_owned());
    let known = Severity::ALL
        .into_iter()
        .find(|s| s.key().ends_with(&format!(".{severity}")));
    let Some(severity) = known else {
        return fail("lqa.severity", &[&severity]);
    };
    let first = project.lqa().categories.first().map(|c| c.name.clone());
    let category = args.value("category").or(first).unwrap_or_default();
    let note = args.value("note").unwrap_or_default();
    args.end()?;
    let number = args.words("NUMBER")?;
    let Ok(id) = number.parse::<i64>() else {
        return fail("number", &[&number]);
    };
    let segment = project.segment(id, &language)?;
    let proposal = args.next().map(|t| t.to_string_lossy().into_owned());
    let mut known = segment.source.clone();
    if let Some(target) = segment.target() {
        known.push_text(target);
    }
    let found = Found {
        category,
        severity,
        note,
        proposal: proposal.map(|t| omegaq_core::Text::from_spelled(&t, &known)),
    };
    let error = project.record_lqa(id, &language, role, &found)?;
    say(&text("lqa.recorded", &[&error]));
    Ok(ExitCode::SUCCESS)
}

/// Says what becomes of an error.
pub fn answer(project: &mut Project, args: &mut Args) -> Done {
    let language = one_language(project, args)?;
    let role = role(args)?;
    let (accept, open) = (args.flag("accept"), args.flag("open"));
    let reject = args.value("reject");
    args.end()?;
    let number = args.words("ERROR")?;
    let Ok(id) = number.parse::<i64>() else {
        return fail("number", &[&number]);
    };
    let answer = match &reject {
        Some(why) => Answer::Reject(why),
        None if accept => Answer::Accept,
        None if open => Answer::Open,
        None => Answer::Corrected,
    };
    project.answer_lqa(id, &language, role, answer)?;
    say(&text("done", &[]));
    Ok(ExitCode::SUCCESS)
}

/// Puts corrections in a copy of the client's table.
pub fn corrections(project: &mut Project, args: &mut Args) -> Done {
    let language = one_language(project, args)?;
    let what = match args.value("since") {
        Some(at) => match tmx::time(&at) {
            Some(ms) => What::Since(ms),
            None => return fail("compare.since", &[&at]),
        },
        None => What::Lqa,
    };
    let out = args.value("out").map(PathBuf::from);
    let all = args.flag("all");
    args.end()?;
    let file = args.path("TABLE")?;
    let documents: Vec<i64> = documents(project, args)?.iter().map(|d| d.id).collect();
    let client = project.client_table(&file, read_file(&file)?)?;
    if !client.is_ready(&language) {
        return fail("corrections.columns", &[&file.display()]);
    }
    let found = project.corrections(&documents, &language, what, &client)?;
    for c in &found {
        say(&text(
            "corrections.line",
            &[&c.name, &message::text(c.fit.key(), &[]), &c.after],
        ));
    }
    let goes = |c: &&Correction| c.fit == Fit::Ready || all && c.fit.can_go();
    let these: Vec<&Correction> = found.iter().filter(goes).collect();
    say(&text("corrections.count", &[&found.len(), &these.len()]));
    if let Some(to) = out {
        if to.exists() && std::fs::canonicalize(&to)? == std::fs::canonicalize(&file)? {
            return fail("corrections.itself", &[&to.display()]);
        }
        write(&to, &client.with(these)?)?;
        say(&text("export.done", &[&to.display()]));
    }
    Ok(ExitCode::SUCCESS)
}
