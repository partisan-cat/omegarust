// SPDX-License-Identifier: GPL-3.0-or-later
//! What each command does.

use std::{
    ffi::OsString,
    fmt,
    io::Write as _,
    path::{Path, PathBuf},
    process::ExitCode,
};

use omegaq_core::{
    Language, Text,
    actions::When,
    formats::{
        Format, Mark, Options,
        detect::detect,
        marks::{Found, READY, add_rule, count, read_rules},
        read_file,
    },
    library::{Library, Making, Template},
    project::{Cutting, Document, DocumentId, Origin, Overwrite, Project, Segment, Unconfirmed},
    pseudo::Pseudo,
    segmentation::{After, OwnRules, SplitRule, own},
    tm::{shelf::remember, tmx::date},
    workflow::{Order, Role, Step},
};

use crate::{
    actions,
    args::Args,
    gathering, kits, lqa, memories, quality,
    reading::{self, Reading},
    reviewing, text, updating,
};

/// Why a command stopped, as it is told.
#[derive(Debug)]
pub struct Failure(pub String);

impl<E: std::error::Error> From<E> for Failure {
    fn from(e: E) -> Self {
        Self(e.to_string())
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub type Done = Result<ExitCode, Failure>;

pub fn fail<T>(key: &str, with: &[&dyn fmt::Display]) -> Result<T, Failure> {
    Err(Failure(text(key, with)))
}

/// A line for the person. When nobody reads any more (`omegaq list | head`), that is no error.
pub fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

pub fn run(words: impl Iterator<Item = OsString>) -> Done {
    let mut args = Args::new(words)?;
    let command = args.command().to_owned();
    match command.as_str() {
        "" | "help" | "--help" | "-h" => {
            let usage = include_str!("../data/usage-en.txt");
            say(&usage.replace("{0}", env!("CARGO_PKG_VERSION")));
            return Ok(ExitCode::SUCCESS);
        }
        "--version" | "-V" => {
            say(&format!("omegaq {}", env!("CARGO_PKG_VERSION")));
            return Ok(ExitCode::SUCCESS);
        }
        "new" => return new(&mut args),
        "try" => return try_file(&mut args),
        "look" => return reading::look(&mut args),
        "align" => return gathering::align(&mut args),
        "tm-import" => return memories::import(&mut args),
        "tm-export" => return memories::export(&mut args),
        "tags" | "tm-use" | "matches" | "concordance" | "analyse" | "pretranslate" | "import"
        | "info" | "list" | "confirm" | "join" | "split" | "lock" | "unlock" | "history"
        | "pseudo" | "export" | "check" | "terms-use" | "terms" | "qa" | "limits"
        | "review-out" | "review-in" | "add-language" | "save-template" | "update" | "actions"
        | "kit" | "kits" | "kit-back" | "versions" | "progress" | "extract" | "compare" | "lqa"
        | "lqa-add" | "lqa-answer" | "corrections" => {}
        _ => return fail("unknown", &[&command]),
    }
    let person = person(&mut args);
    let path = args.path("PROJECT")?;
    let mut project = Project::open(&path, &person)?;
    match command.as_str() {
        "import" => import(&mut project, &path, &mut args),
        "update" => updating::update(&mut project, &path, &mut args),
        "kit" => kits::make(&mut project, &path, &mut args),
        "kits" => kits::list(&project, &args),
        "kit-back" => kits::back(&mut project, &path, &mut args),
        "lqa" => lqa::show(&mut project, &mut args),
        "lqa-add" => lqa::record(&mut project, &mut args),
        "lqa-answer" => lqa::answer(&mut project, &mut args),
        "corrections" => lqa::corrections(&mut project, &mut args),
        "extract" => gathering::terms(&mut project, &path, &mut args),
        "compare" => gathering::compare(&project, &mut args),
        "progress" => kits::progress(&project, &mut args),
        "versions" => kits::versions(&mut project, &mut args),
        "actions" => actions::actions(&mut project, &path, &mut args),
        "save-template" => save_template(&project, &path, &mut args),
        "add-language" => add_language(&mut project, &mut args),
        "tags" => tags(&mut project, &mut args),
        "tm-use" => memories::attach(&mut project, &path, &mut args),
        "matches" => memories::matches(&project, &path, &mut args),
        "concordance" => memories::concordance(&project, &path, &mut args),
        "analyse" => memories::analyse(&project, &path, &mut args),
        "pretranslate" => memories::pretranslate(&mut project, &path, &mut args),
        "terms-use" => quality::attach(&mut project, &path, &mut args),
        "terms" => quality::terms(&project, &path, &mut args),
        "qa" => quality::qa(&project, &path, &mut args),
        "limits" => quality::limits(&mut project, &path, &mut args),
        "review-out" => reviewing::out(&project, &path, &mut args),
        "review-in" => reviewing::back(&mut project, &path, &mut args),
        "info" => info(&project, &args),
        "list" => list(&project, &mut args),
        "pseudo" => pseudo(&project, &path, &mut args),
        "export" => export(&project, &path, &mut args),
        "check" => {
            args.end()?;
            project.check()?;
            say(&text("check.done", &[]));
            Ok(ExitCode::SUCCESS)
        }
        _ => on_segment(&mut project, &path, &command, &mut args),
    }
}

/// Who works: `--person`, or the computer's user.
pub fn person(args: &mut Args) -> String {
    args.value("person")
        .or_else(|| std::env::var("USERNAME").ok())
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_else(|| "?".to_owned())
}

fn add_language(project: &mut Project, args: &mut Args) -> Done {
    let all = languages(&args.words("LANGUAGE")?)?;
    args.end()?;
    let added = project.together(|p| {
        all.iter()
            .map(|l| p.add_language(l))
            .collect::<Result<Vec<_>, _>>()
    })?;
    for new in added {
        say(&text("language.added", &[&new.language, &new.translations]));
    }
    Ok(ExitCode::SUCCESS)
}

fn languages(codes: &str) -> Result<Vec<Language>, Failure> {
    codes
        .split(',')
        .map(|c| c.parse().map_err(Into::into))
        .collect()
}

fn joined<'a>(languages: impl Iterator<Item = &'a Language>) -> String {
    languages.map(Language::code).collect::<Vec<_>>().join(", ")
}

/// The languages of `--to`, or all.
pub fn chosen(project: &Project, args: &mut Args) -> Result<Vec<Language>, Failure> {
    match args.value("to") {
        Some(codes) => languages(&codes),
        None => Ok(project.targets().cloned().collect()),
    }
}

/// The language of `--to`, or the only one.
pub fn one_language(project: &Project, args: &mut Args) -> Result<Language, Failure> {
    let mut all = chosen(project, args)?;
    match (all.len(), all.pop()) {
        (1, Some(l)) => Ok(l),
        _ => fail("which.language", &[&joined(project.targets())]),
    }
}

/// The document named next, or all.
pub fn documents(project: &Project, args: &mut Args) -> Result<Vec<Document>, Failure> {
    let all = project.documents()?;
    let Some(name) = args.next() else {
        return Ok(all);
    };
    let name = name.to_string_lossy();
    match all.into_iter().find(|d| d.name == name) {
        Some(d) => Ok(vec![d]),
        None => fail("which.document", &[&name]),
    }
}

/// The library in a folder. A project finds its TMs from anywhere, so the folder must not start at the open one.
fn library(folder: String) -> Library {
    let folder = PathBuf::from(folder);
    Library::new(std::path::absolute(&folder).unwrap_or(folder))
}

fn new(args: &mut Args) -> Done {
    let person = person(args);
    let path = args.path("PROJECT")?;
    let place = args.value("library").map(library);
    let template = args.value("template").map(PathBuf::from);
    let with = template.is_some();
    let template = match template {
        Some(file) => Template::read(&file)?,
        // without one, nothing more than what is asked for
        None => Template {
            tms: Making {
                new: false,
                ..Template::default().tms
            },
            terms: Making {
                new: false,
                ..Template::default().terms
            },
            ..Template::default()
        },
    };
    let from = args
        .value("from")
        .unwrap_or_else(|| template.source.clone());
    if from.is_empty() {
        return fail("missing", &[&"new", &"--from"]);
    }
    let to = args
        .value("to")
        .unwrap_or_else(|| template.targets.join(","));
    if to.is_empty() {
        return fail("missing", &[&"new", &"--to"]);
    }
    let name = args.value("name").unwrap_or_else(|| stem(&path));
    let mut files = Vec::new();
    while let Some(file) = args.next() {
        files.push(PathBuf::from(file));
    }
    args.end()?;
    if with && place.is_none() {
        return fail("missing", &[&"new --template", &"--library"]);
    }
    let mut project = Project::create(&path, &name, &from.parse()?, &languages(&to)?, &person)?;
    for file in &files {
        let bytes = read_file(file)?;
        project.add_document(
            &file_name(file),
            &bytes,
            &template.options(),
            &template.cutting(),
        )?;
    }
    let to = joined(project.targets());
    say(&text("new.done", &[&path.display(), project.source(), &to]));
    if let Some(library) = place {
        let done = template.set_up(&mut project, &library)?;
        for made in &done.made {
            let key = if made.was_there {
                "new.used"
            } else {
                "new.made"
            };
            say(&text(key, &[&made.name]));
        }
        for wrong in &done.wrong {
            say(&wrong.to_string());
        }
        if let Some(how) = template.pretranslate {
            let languages: Vec<Language> = project.targets().cloned().collect();
            let documents = project.documents()?;
            memories::fill(
                &mut project,
                &path,
                &languages,
                &documents,
                Role::Works(Step::Translator),
                how,
                Overwrite::Nothing,
            )?;
        }
        let languages: Vec<Language> = project.targets().cloned().collect();
        let ids: Vec<DocumentId> = project.documents()?.iter().map(|d| d.id).collect();
        actions::run_all(&mut project, &path, When::Import, &ids, &languages)?;
    }
    Ok(ExitCode::SUCCESS)
}

/// Keeps what a project has as a template.
fn save_template(project: &Project, path: &Path, args: &mut Args) -> Done {
    let name = args.words("NAME")?;
    let Some(library) = args.value("library") else {
        return fail("missing", &[&"save-template", &"--library"]);
    };
    args.end()?;
    let library = self::library(library);
    let template = Template {
        name,
        ..Template::of(project, path, &library)?
    };
    library.save_template(&template)?;
    say(&text("template.saved", &[&template.name]));
    Ok(ExitCode::SUCCESS)
}

pub fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn import(project: &mut Project, project_file: &Path, args: &mut Args) -> Done {
    let cutting = if args.flag("paragraphs") {
        Cutting::Paragraphs
    } else if let Some(rules) = args.value("rules") {
        let path = PathBuf::from(rules);
        Cutting::Rules {
            name: file_name(&path),
            srx: String::from_utf8(read_file(&path)?)?,
        }
    } else {
        Cutting::Own(own_rules(args)?)
    };
    let marks = marks(args)?.unwrap_or_default();
    let header = !args.flag("no-header");
    let breaks_as_tags = args.flag("breaks-as-tags");
    let forms = !args.flag("whole-messages");
    let reading = Reading::new(args)?;
    let quiet = args.flag("no-actions");
    args.end()?;
    let mut code = ExitCode::SUCCESS;
    let mut new = Vec::new();
    let mut file = Some(args.path("FILE")?);
    while let Some(path) = file {
        // one that cannot be read does not stop the others
        let done = read_file(&path).map_err(Failure::from).and_then(|bytes| {
            let options = Options {
                po_header: header,
                breaks_as_tags,
                forms,
                marks: marks.clone(),
                ..Options::default()
            };
            let to: Vec<Language> = project.targets().cloned().collect();
            let options = reading.options(&path, &bytes, options, project.source(), &to)?;
            import_one(project, &path, &options, &cutting)
        });
        match done {
            Ok(id) => new.push(id),
            Err(e) => {
                eprintln!("{}", text("error", &[&e]));
                code = ExitCode::FAILURE;
            }
        }
        file = args.next().map(PathBuf::from);
    }
    if !quiet {
        let languages: Vec<Language> = project.targets().cloned().collect();
        actions::run_all(project, project_file, When::Import, &new, &languages)?;
    }
    Ok(code)
}

/// The rules of `--split`, `--split-after`, `--never-after` and `--no-sentences`.
fn own_rules(args: &mut Args) -> Result<OwnRules, Failure> {
    let mut out = OwnRules {
        alone: args.flag("no-sentences"),
        ..OwnRules::default()
    };
    if let Some(names) = args.value("split") {
        for name in names.split(',').map(str::trim) {
            let rule = SplitRule::ready(name).ok_or_else(|| {
                let known: Vec<&str> = own::READY.iter().map(|r| r.name).collect();
                Failure(text("split.unknown", &[&name, &known.join(", ")]))
            })?;
            out.rules.push(rule);
        }
    }
    for (option, split) in [("split-after", true), ("never-after", false)] {
        if let Some(typed) = args.value(option) {
            let after = After::Typed(typed);
            out.rules.push(SplitRule { split, after });
        }
    }
    Ok(out)
}

/// The rules of `--tags`, `--tag` and `--tag-rules`; `None` if none of them is there.
fn marks(args: &mut Args) -> Result<Option<Vec<Mark>>, Failure> {
    let (ready, own) = (args.value("tags"), args.value("tag"));
    let file = args.value("tag-rules");
    if ready.is_none() && own.is_none() && file.is_none() {
        return Ok(None);
    }
    let mut out = match file {
        Some(file) => read_rules(&read_file(Path::new(&file))?)?,
        None => Vec::new(),
    };
    for name in ready.as_deref().unwrap_or("none").split(',') {
        match name {
            "none" => {}
            "all" => {
                for r in READY.iter().filter(|r| r.sure) {
                    add_rule(&mut out, r.into());
                }
            }
            name => {
                add_rule(&mut out, Mark::ready(name)?);
            }
        }
    }
    if let Some(own) = own {
        out.push(Mark::own(&own)?);
    }
    Ok(Some(out))
}

fn tags(project: &mut Project, args: &mut Args) -> Done {
    let marks = marks(args)?;
    args.end()?;
    let line = |on: bool, found: &Found, name: &str| {
        let on = if on { "*" } else { " " };
        let examples = found.examples.join("  ").replace('\n', "\\n");
        say(&format!("  {on} {name:<18} {:>6}   {examples}", found.tags));
    };
    for document in documents(project, args)? {
        if let Some(marks) = &marks {
            project.set_marks(document.id, marks)?;
        }
        let Some(language) = project.targets().next().cloned() else {
            continue;
        };
        let segments = project.segments(document.id, &language)?;
        let texts = || segments.iter().filter(|s| !s.header).map(|s| &s.source);
        let all = texts().map(|t| t.tags().len()).sum::<usize>();
        say(&text("tags.done", &[&document.name, &all]));
        let used = project.options(document.id)?.marks;
        for (rule, found) in used.iter().zip(count(&used, texts())) {
            let name = if rule.name.is_empty() {
                &rule.pattern
            } else {
                &rule.name
            };
            line(rule.on, &found, name);
        }
        for s in detect(texts()) {
            if !used.iter().any(|m| m.pattern == s.mark.pattern) {
                line(false, &s.found, &s.mark.name);
                if !s.known {
                    say(&format!("      {}", s.mark.pattern));
                }
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn import_one(
    project: &mut Project,
    path: &Path,
    options: &Options,
    cutting: &Cutting,
) -> Result<DocumentId, Failure> {
    let name = file_name(path);
    let added = project.add_document(&name, &read_file(path)?, options, cutting)?;
    say(&text(
        "import.done",
        &[&name, &added.segments, &added.units],
    ));
    for language in project.targets() {
        let segments = project.segments(added.id, language)?;
        let translated = segments.iter().filter(|s| s.translation.is_some()).count();
        let drafts = segments.iter().filter(|s| s.draft.is_some()).count();
        if translated + drafts > 0 {
            say(&text(
                "import.translated",
                &[language, &translated, &drafts],
            ));
        }
    }
    if let Some(other) = &added.other_source {
        say(&text("import.language", &[&name, other, project.source()]));
    }
    Ok(added.id)
}

fn info(project: &Project, args: &Args) -> Done {
    args.end()?;
    say(&format!(
        "{}: {} > {}",
        project.name(),
        project.source(),
        joined(project.targets())
    ));
    for document in project.documents()? {
        say(&document.name);
        for language in project.targets() {
            let segments = project.segments(document.id, language)?;
            let count = |f: &dyn Fn(&Segment) -> bool| segments.iter().filter(|s| f(s)).count();
            say(&text(
                "info.language",
                &[
                    &format!("  {language}"),
                    &segments.len(),
                    &count(&|s| s.translation.is_some()),
                    &count(&|s| s.draft.is_some()),
                    &count(&|s| s.confirmed[0].is_some()),
                    &count(&|s| s.confirmed[1].is_some()),
                    &count(&|s| s.confirmed[2].is_some()),
                    &count(&|s| s.locked),
                ],
            ));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// A text on one line.
pub fn line(t: &Text) -> String {
    t.spelled().replace('\n', "⏎").replace('\t', "⇥")
}

fn list(project: &Project, args: &mut Args) -> Done {
    let languages = chosen(project, args)?;
    let most = if args.flag("all") { usize::MAX } else { 20 };
    args.end()?;
    for document in documents(project, args)? {
        for language in &languages {
            say(&format!("{} [{language}]", document.name));
            let segments = project.segments(document.id, language)?;
            for s in segments.iter().take(most) {
                let mark = |on: bool, c: char| if on { c } else { '.' };
                let state: String = [
                    mark(s.confirmed[0].is_some(), 'T'),
                    mark(s.confirmed[1].is_some(), '1'),
                    mark(s.confirmed[2].is_some(), '2'),
                    mark(s.draft.is_some(), 'd'),
                    mark(s.locked, 'L'),
                ]
                .iter()
                .collect();
                say(&format!("{:>7} {state} {}", s.id, line(&s.source)));
                if let Some(t) = s.target() {
                    say(&format!("{:>13} {}", "=", line(t)));
                }
            }
            if segments.len() > most {
                say(&text("list.more", &[&(segments.len() - most)]));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub fn role(args: &mut Args) -> Result<Role, Failure> {
    Ok(match args.value("as").as_deref() {
        None | Some("t") => Role::Works(Step::Translator),
        Some("r1") => Role::Works(Step::Reviewer1),
        Some("r2") => Role::Works(Step::Reviewer2),
        Some("lqa") => Role::Lqa,
        Some(other) => return fail("role", &[&other]),
    })
}

fn on_segment(project: &mut Project, path: &Path, command: &str, args: &mut Args) -> Done {
    let language = one_language(project, args)?;
    let role = role(args)?;
    args.end()?;
    let number = args.words("NUMBER")?;
    let Ok(id) = number.parse::<i64>() else {
        return fail("number", &[&number]);
    };
    match command {
        "confirm" => {
            let given = args.next().map(|w| w.to_string_lossy().into_owned());
            let source = project.segment(id, &language)?.source;
            let given = given.map(|t| Text::from_spelled(&t, &source));
            project.confirm(id, &language, role, Order::SameTime, given.as_ref())?;
            remember(project, path, &language, &[id])?;
            say(&text("done", &[]));
            if let Role::Works(step) = role {
                actions::after_confirming(project, path, &[id], step, &language)?;
            }
        }
        "join" => {
            let new = project.join(id, &language, role)?;
            say(&text("join.done", &[&new]));
        }
        "split" => {
            let before = args.words("TEXT")?;
            let source = project.segment(id, &language)?.source;
            let before = Text::from_spelled(&before, &source);
            if !source.chars().starts_with(before.chars()) {
                return fail("split.where", &[&before.spelled()]);
            }
            let [a, b] = project.split(id, &language, role, before.chars().len())?;
            say(&text("split.done", &[&a, &b]));
        }
        "lock" | "unlock" => {
            project.set_locked(id, &language, command == "lock")?;
            say(&text("done", &[]));
        }
        _ => {
            for e in project.history(id, &language)? {
                let said = e.text.as_ref().map(line).unwrap_or_default();
                let step = e
                    .step
                    .map_or(String::new(), |s| omegaq_core::message::text(s.key(), &[]));
                say(&text(
                    "history.line",
                    &[&time(e.at), &e.by, &e.what, &step, &said],
                ));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Milliseconds since 1970 as "2026-12-24 18:05" (UTC).
#[must_use]
pub fn time(ms: i64) -> String {
    let (year, month, day, seconds) = date(ms);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60
    )
}

/// The source between marks, with letters that show whether an alphabet is missing.
fn marked(source: &Text) -> Text {
    let mut out = Text::from("«ñ ");
    out.push_text(source);
    out.push_str(" 字»");
    out
}

/// Fills in what has no translation. How many.
fn fill(
    project: &mut Project,
    document: &Document,
    language: &Language,
    all: bool,
) -> Result<usize, Failure> {
    // programs read the header of a PO file: marks would break it
    let header = |s: &Segment| document.format == Format::Po && !s.name.is_empty();
    let texts: Vec<_> = project
        .segments(document.id, language)?
        .iter()
        .filter(|s| !s.locked && !header(s) && (all || s.target().is_none()))
        .map(|s| (s.id, Some(marked(&s.source))))
        .collect();
    let count = texts.len();
    let role = Role::Works(Step::Translator);
    project.register_all(language, role, Origin::Program, texts)?;
    Ok(count)
}

/// Files with made-up translations. The project stays as it is.
fn pseudo(project: &Project, path: &Path, args: &mut Args) -> Done {
    let languages = chosen(project, args)?;
    let beside = path.parent().unwrap_or(Path::new("")).join("pseudo");
    let out = args.value("out").map_or(beside, PathBuf::from);
    let mut how = Pseudo {
        accents: !args.flag("no-accents"),
        brackets: !args.flag("no-brackets"),
        ..Pseudo::default()
    };
    if let Some(longer) = args.value("longer") {
        let Ok(longer) = longer.trim_end_matches('%').parse() else {
            return fail("pseudo.longer", &[&longer]);
        };
        how.longer = longer;
    }
    args.end()?;
    for document in documents(project, args)? {
        // a table takes all languages at once
        let together = languages.len() > 1 && project.holds_all(document.id)?;
        let size = if together { languages.len() } else { 1 };
        for set in languages.chunks(size) {
            let (bytes, too_long) = project.pseudo(document.id, set, how)?;
            let folder = match set {
                [one] => out.join(one.code()),
                _ => out.clone(),
            };
            std::fs::create_dir_all(&folder)?;
            let file = folder.join(&document.name);
            write(&file, &bytes)?;
            say(&text("export.done", &[&file.display()]));
            for l in too_long {
                let source = line(&l.source);
                say(&text(
                    "pseudo.too_long",
                    &[&l.number, &l.language, &l.length, &l.most, &source],
                ));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Writes a file whole or not at all: under another name first.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), Failure> {
    let said = |e: std::io::Error| Failure(format!("{}: {e}", path.display()));
    let mut other = path.as_os_str().to_owned();
    other.push(".new");
    let mut file = std::fs::File::create(&other).map_err(said)?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(said)?;
    drop(file);
    std::fs::rename(&other, path).map_err(said)
}

fn export(project: &Project, path: &Path, args: &mut Args) -> Done {
    let languages = chosen(project, args)?;
    let beside = path.parent().unwrap_or(Path::new("")).to_owned();
    let out = args.value("out").map_or(beside, PathBuf::from);
    let replace = args.flag("replace");
    let together = args.flag("together");
    let unconfirmed = if args.flag("only-confirmed") {
        Unconfirmed::Source
    } else {
        Unconfirmed::Translation
    };
    args.end()?;
    for document in documents(project, args)? {
        // one file with all languages, beside the project
        if together && project.holds_all(document.id)? {
            let name = Path::new(&document.name);
            let codes: Vec<&str> = languages.iter().map(Language::code).collect();
            let file = out.join(format!(
                "{} - {}.{}",
                stem(name),
                codes.join(" "),
                name.extension().unwrap_or_default().to_string_lossy()
            ));
            if file.exists() && !replace {
                return fail("export.exists", &[&file.display()]);
            }
            let bytes = project.export_together(document.id, &languages, unconfirmed)?;
            std::fs::create_dir_all(&out)?;
            write(&file, &bytes)?;
            say(&text("export.done", &[&file.display()]));
            continue;
        }
        for language in &languages {
            let folder = out.join(language.code());
            let file = folder.join(&document.name);
            if file.exists() && !replace {
                return fail("export.exists", &[&file.display()]);
            }
            let bytes = project.export(document.id, language, unconfirmed)?;
            std::fs::create_dir_all(&folder)?;
            write(&file, &bytes)?;
            say(&text("export.done", &[&file.display()]));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// A project that lasts as long as the command.
struct Passing(PathBuf);

impl Drop for Passing {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn try_file(args: &mut Args) -> Done {
    let person = person(args);
    let to = args.value("to").unwrap_or_else(|| "es-AR".to_owned());
    let out = args.value("out").map(PathBuf::from);
    args.end()?;
    let path = args.path("FILE")?;
    let language: Language = to.parse()?;
    let from = if language.base() == "en" { "es" } else { "en" };
    let bytes = read_file(&path)?;
    let name = file_name(&path);

    let passing =
        Passing(std::env::temp_dir().join(format!("omegaq-try-{}.omegaq", std::process::id())));
    let mut project = Project::create(
        &passing.0,
        &name,
        &from.parse()?,
        std::slice::from_ref(&language),
        &person,
    )?;
    let options = Options::default();
    import_one(&mut project, &path, &options, &Cutting::Sentences)?;
    let Some(document) = project.document(&name)? else {
        return fail("which.document", &[&name]);
    };
    let as_it_is = Unconfirmed::Translation;
    let same = project.export(document.id, &language, as_it_is)? == bytes;
    say(&text(if same { "try.same" } else { "try.different" }, &[]));

    let count = fill(&mut project, &document, &language, true)?;
    let copy = project.export(document.id, &language, as_it_is)?;
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let copy_name = format!("{} - {language} marked.{extension}", stem(&path));
    let folder = out.unwrap_or_else(|| path.with_file_name(""));
    let copy_path = folder.join(copy_name);
    write(&copy_path, &copy)?;
    say(&text("try.pseudo", &[&copy_path.display()]));

    let name = format!("again.{extension}");
    project.add_document(&name, &copy, &options, &Cutting::Paragraphs)?;
    let again = project
        .document(&name)?
        .map(|d| project.segments(d.id, &language))
        .transpose()?
        .unwrap_or_default();
    let marks: usize = again
        .iter()
        .filter_map(|s| s.target().or(Some(&s.source)))
        .map(|t| t.chars().matches("字»").count())
        .sum();
    let good = marks == count;
    let verdict = text(if good { "ok" } else { "not_ok" }, &[]);
    say(&text("try.again", &[&marks, &count, &verdict]));
    drop(project);
    Ok(if same && good {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_dates() {
        assert_eq!(time(0), "1970-01-01 00:00");
        assert_eq!(time(951_782_400_000), "2000-02-29 00:00");
        assert_eq!(time(1_798_149_900_000), "2026-12-24 22:05");
        assert_eq!(time(-60_000), "1969-12-31 23:59");
    }
}
