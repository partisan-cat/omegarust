// SPDX-License-Identifier: GPL-3.0-or-later
//! The commands about term bases and QA.

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

use omegaq_core::{
    Language,
    files::person_folder,
    grammar,
    limits::{Limits, Measurer},
    project::Project,
    qa::{Check, Checker, Profile, Severity, report},
    spelling::Speller,
    terms::{Base, Glossary, bases_of},
};

use omegaq_net::{LanguageTool, Program};

use crate::{
    args::Args,
    commands::{Done, Failure, chosen, documents, line, one_language, say, write},
    text,
};

/// The term bases of a project; one that cannot be read is told and left out.
fn glossary(project: &Project, path: &Path, language: &Language) -> Result<Glossary, Failure> {
    let files = bases_of(project, path, language)?;
    let (glossary, errors) = Glossary::open(project.source(), language, &files);
    for e in errors {
        eprintln!("{}", text("error", &[&e]));
    }
    Ok(glossary.with_platforms(&project.platforms()?))
}

pub fn attach(project: &mut Project, path: &Path, args: &mut Args) -> Done {
    let languages = chosen(project, args)?;
    let (off, read_only) = (args.flag("off"), args.flag("read-only"));
    args.end()?;
    if let Some(base) = args.next().map(PathBuf::from) {
        let base = std::path::absolute(base)?;
        for language in &languages {
            if off {
                let folder = path.parent().unwrap_or(Path::new(""));
                let is_it =
                    |p: &PathBuf| std::path::absolute(folder.join(p)).is_ok_and(|p| p == base);
                for a in project
                    .term_bases(language)?
                    .into_iter()
                    .filter(|a| is_it(&a.path))
                {
                    project.detach_terms(a.id)?;
                }
                continue;
            }
            Base::open(&base, project.source(), language)?;
            project.attach_terms(language, &base, !read_only)?;
        }
    }
    for language in &languages {
        let all = bases_of(project, path, language)?;
        if all.is_empty() {
            say(&text("terms.none", &[language]));
        }
        for (path, writes) in all {
            let how = if writes {
                "terms.writes"
            } else {
                "tm.use.read_only"
            };
            let shown = path.display();
            say(&format!("{language}  {shown} ({})", text(how, &[])));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The terms of a segment.
pub fn terms(project: &Project, path: &Path, args: &mut Args) -> Done {
    let language = one_language(project, args)?;
    args.end()?;
    let number = args.words("NUMBER")?;
    let Ok(id) = number.parse::<i64>() else {
        return crate::commands::fail("number", &[&number]);
    };
    let segment = project.segment(id, &language)?;
    let glossary = glossary(project, path, &language)?;
    say(&line(&segment.source));
    for hit in glossary.of(&segment) {
        let of = |forbidden: bool| {
            let own = hit.targets.iter().filter(|t| t.forbidden == forbidden);
            own.map(|t| t.text.as_str()).collect::<Vec<_>>().join(", ")
        };
        say(&format!("  {} = {}", hit.term, of(false)));
        let forbidden = of(true);
        if !forbidden.is_empty() {
            say(&format!("    {}", text("terms.forbidden", &[&forbidden])));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The folder where the fonts of a project may be.
fn beside(path: &Path) -> Vec<PathBuf> {
    path.parent().map(Path::to_path_buf).into_iter().collect()
}

/// Shows the text styles and rules of a project, or takes others from a file.
pub fn limits(project: &mut Project, path: &Path, args: &mut Args) -> Done {
    let none = args.flag("none");
    let out = args.value("out").map(PathBuf::from);
    args.end()?;
    if none {
        project.set_limits(&Limits::default())?;
    } else if let Some(file) = args.next().map(PathBuf::from) {
        let limits = Limits::read(&std::path::absolute(file)?)?;
        limits.check()?;
        project.set_limits(&limits)?;
    }
    let limits = project.limits()?;
    if let Some(out) = out {
        write(&out, limits.written().as_bytes())?;
        say(&text("export.done", &[&out.display()]));
    } else if limits.is_empty() {
        say(&text("limits.none", &[]));
    } else {
        say(&limits.written());
    }
    for language in project.targets() {
        let measurer = Measurer::open(&limits, language, &beside(path));
        for (style, font) in measurer.without_font() {
            say(&text("limits.no_font", &[&language, &style, &font]));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Looks for mistakes. It ends with an error if there are any errors, so that a script can stop there.
pub fn qa(project: &Project, path: &Path, args: &mut Args) -> Done {
    let languages = chosen(project, args)?;
    let file = args.value("csv").map(PathBuf::from);
    let own = args.value("profile").map(|p| {
        let json = std::fs::read_to_string(&p).map_err(|e| Failure(format!("{p}: {e}")))?;
        Profile::read(&json).map_err(Failure::from)
    });
    let own = own.transpose()?;
    let all = args.flag("all");
    let tool = args.value("languagetool");
    args.end()?;
    // the program ends when this is gone
    let program = Program::default();
    let tool = match tool {
        Some(jar) if jar.to_lowercase().ends_with(".jar") => {
            Some(program.start(&std::path::absolute(jar)?)?)
        }
        Some(address) => Some(LanguageTool::connect(&address)?),
        None => None,
    };
    if file.is_some() && languages.len() > 1 {
        one_language(project, args)?;
    }
    let documents = documents(project, args)?;
    let names: Vec<String> = documents.iter().map(|d| d.name.clone()).collect();
    let profiles = project.profiles()?;
    let mut errors = 0;
    for language in &languages {
        let mut items = Vec::new();
        for (number, document) in documents.iter().enumerate() {
            items.extend(project.to_check(document.id, number, language)?);
        }
        let glossary = glossary(project, path, language)?;
        let profile = own.as_ref().unwrap_or_else(|| profiles.of(language));
        let folder = person_folder();
        let speller = Speller::open(language, folder.as_deref())?;
        if let Some(speller) = &speller {
            speller.set_terms(&glossary);
        }
        let measurer = Measurer::open(&project.limits()?, language, &beside(path));
        let checker = Checker::new(profile, language)
            .with_speller(speller.as_ref())
            .with_measurer(Some(&measurer));
        let mut findings = checker.all(&items, &glossary, |_| true).unwrap_or_default();
        let known = tool
            .as_ref()
            .and_then(|t| t.knows(project.source(), language, speller.is_none()));
        if let (Some(tool), Some(known)) = (&tool, known) {
            let there: Vec<_> = items
                .iter()
                .filter_map(|i| Some((i, i.target.as_ref()?)))
                .collect();
            let targets: Vec<_> = there.iter().map(|(_, t)| *t).collect();
            let problems = tool.check_all(&targets, &known)?;
            for ((item, _), problems) in there.iter().zip(&problems) {
                findings.extend(grammar::findings(item, problems, profile));
            }
            findings.sort_by_key(|f| (f.document, f.row));
        } else if tool.is_some() {
            say(&text("qa.no_grammar", &[language]));
        }
        let ignored = project.ignored(language)?;
        let targets: std::collections::HashMap<_, _> = items
            .iter()
            .map(|i| (i.segment, i.target.as_ref()))
            .collect();
        let findings: Vec<_> = findings
            .iter()
            .map(|f| {
                (
                    f,
                    ignored.has(f, targets.get(&f.segment).copied().flatten()),
                )
            })
            .collect();
        let count = |s: Severity| {
            let open = findings.iter().filter(|(f, i)| !i && f.severity == s);
            open.count()
        };
        let (bad, warnings) = (count(Severity::Error), count(Severity::Warning));
        errors += bad;
        say(&text("qa.head", &[language, &bad, &warnings]));
        if speller.is_none() && profile.is_on(Check::Spelling) {
            say(&text("qa.no_dictionary", &[language]));
        }
        let most = if all { usize::MAX } else { 40 };
        let mut kinds: Vec<(String, usize)> = Vec::new();
        for (f, _) in findings.iter().filter(|(_, i)| !i) {
            let label = f.label();
            match kinds.iter_mut().find(|(k, _)| *k == label) {
                Some((_, n)) => *n += 1,
                None => kinds.push((label, 1)),
            }
        }
        for (kind, n) in &kinds {
            say(&format!("{n:>7}  {kind}"));
        }
        for (f, _) in findings.iter().filter(|(_, i)| !i).take(most) {
            let name = names.get(f.document).map_or("", String::as_str);
            say(&format!("  {name} {}: {}", f.row + 1, f.message));
        }
        if bad + warnings > most {
            say(&text("list.more", &[&(bad + warnings - most)]));
        }
        if let Some(file) = &file {
            write(file, report(&findings, &items, &names).as_bytes())?;
            say(&text("export.done", &[&file.display()]));
        }
    }
    Ok(if errors > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}
