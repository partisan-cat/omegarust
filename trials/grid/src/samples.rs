// SPDX-License-Identifier: GPL-3.0-or-later
//! 50,000 segments for the trial: a few lines that say what to try, then real texts from `samples/`.
//! These readers are only good enough for the trial; the real ones come with modules 1 and 4.

use std::{
    fs,
    io::Read as _,
    path::{Path, PathBuf},
};

use calamine::{Data, Reader as _};
use quick_xml::{Reader, events::Event};

pub const HOW_MANY: usize = 50_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Empty,
    Draft,
    Confirmed,
}

#[derive(Clone)]
pub struct Segment {
    pub source: String,
    pub target: String,
    pub limit: Option<usize>,
    pub state: State,
    pub from: u8,
}

pub struct Loaded {
    pub segments: Vec<Segment>,
    /// Where each segment is from (`Segment::from` counts in this).
    pub files: Vec<String>,
}

/// What to try, as segments: (source, translation, limit).
const TRY: &[(&str, &str, Option<usize>)] = &[
    (
        "Start here. Type a translation, then press <b>Ctrl+Enter</b> to confirm it.",
        "",
        None,
    ),
    (
        "Press <b>Enter</b> instead: your text is kept as a draft and the next segment opens.",
        "",
        None,
    ),
    (
        "Japanese or Chinese: switch the keyboard and type. Tags: <b>{0}</b>",
        "日本語の<b>{0}</b>を入力してください。",
        None,
    ),
    (
        "Hebrew with tags: click between the words, and use the arrow keys. <b>{0}</b> items",
        "נמצאו <b>{0}</b> פריטים בתיק שלך.",
        None,
    ),
    (
        "Arabic with tags and an English name: {player} opened <i>OmegaQ</i> 3 times.",
        "فتح {player} برنامج <i>OmegaQ</i> ثلاث مرات (3).",
        None,
    ),
    (
        "The arrow keys, Backspace and Delete treat a tag as one piece: <b>try it</b> on {0}.",
        "Las teclas tratan la etiqueta como una pieza: <b>probalo</b> con {0}.",
        None,
    ),
    (
        "This one lacks tags: press <b>F9</b> to insert each missing one, or click it below. {0}",
        "Faltan las etiquetas acá.",
        None,
    ),
    (
        "Length limit of 20",
        "Este texto se pasa del límite",
        Some(20),
    ),
    (
        "Accents and symbols: á é í ó ú ü ñ ¿ ¡ « » — … € ™",
        "",
        None,
    ),
    (
        "Spanish dead keys: type á, ñ, ü and ¿ here, then undo with Ctrl+Z and redo with Ctrl+Y.",
        "",
        None,
    ),
    (
        "Emoji and joined ones: 👍🏽 👩‍👩‍👧 🇦🇷. Move over them with the arrow keys.",
        "👍🏽 👩‍👩‍👧 🇦🇷 un emoji es un solo paso.",
        None,
    ),
    (
        "Copy a tag <b>with its text</b> from here (Tab goes to the source) and paste it below.",
        "",
        None,
    ),
];

pub fn load() -> Loaded {
    let mut files = vec!["What to try".to_string()];
    let mut segments: Vec<Segment> = TRY
        .iter()
        .map(|(s, t, limit)| segment(s, t, *limit, 0))
        .collect();
    let first = segments.len();
    if let Some(folder) = folder() {
        let mut add = |name: &str, texts: Vec<(String, String, Option<usize>)>| {
            if texts.is_empty() {
                return;
            }
            let from = u8::try_from(files.len()).unwrap_or(u8::MAX);
            files.push(name.to_string());
            segments.extend(
                texts
                    .into_iter()
                    .filter(|(s, _, _)| !s.trim().is_empty())
                    .map(|(s, t, l)| segment(&s, &t, l, from)),
            );
        };
        let docs = folder.join("documents");
        add(
            "Lockit template",
            lockit(&docs.join("Lockit Template - LocQuest.xlsx")),
        );
        add("ASVS (Arabic)", docx(&docs.join("02-asvs-arabic.docx")));
        add(
            "Firefox for iOS, es-AR",
            pairs(
                &docs.join("05-firefox-ios-es-AR.xliff"),
                "trans-unit",
                "source",
                "target",
            ),
        );
        add(
            "Godot editor, es-AR",
            po(&docs.join("06-godot-editor-es_AR.po")),
        );
        add(
            "Keycloak",
            properties(&docs.join("09-keycloak-admin-en.properties")),
        );
        add(
            "TICO-19 TM",
            pairs(&folder.join("tm/tico19-en-es-LA.tmx"), "tu", "seg", "seg"),
        );
    }
    // the real texts again and again, up to 50,000
    let real = segments.len() - first;
    if real == 0 {
        segments.extend((0..500).map(|i| {
            segment(
                &format!(
                    "Sample text <b>{i}</b>: no samples folder was found, so this line stands in."
                ),
                "",
                None,
                0,
            )
        }));
    }
    let block = segments.len() - first;
    while segments.len() < HOW_MANY {
        let again = segments[segments.len() - block].clone();
        segments.push(again);
    }
    segments.truncate(HOW_MANY);
    Loaded { segments, files }
}

fn segment(source: &str, target: &str, limit: Option<usize>, from: u8) -> Segment {
    Segment {
        source: source.to_string(),
        state: if target.is_empty() {
            State::Empty
        } else {
            State::Draft
        },
        target: target.to_string(),
        limit,
        from,
    }
}

/// `samples/`, looked for from the working folder and from the program upwards.
fn folder() -> Option<PathBuf> {
    let starts = [std::env::current_dir().ok(), std::env::current_exe().ok()];
    starts.into_iter().flatten().find_map(|s| {
        s.ancestors()
            .map(|a| a.join("samples"))
            .find(|p| p.join("documents").is_dir())
    })
}

type Texts = Vec<(String, String, Option<usize>)>;

/// The text pairs of an XLIFF or TMX file: the first `source` and the last `target` element of each unit.
fn pairs(path: &Path, unit: &str, source: &str, target: &str) -> Texts {
    let Ok(mut r) = Reader::from_file(path) else {
        return Vec::new();
    };
    let (mut out, mut buf) = (Texts::new(), Vec::new());
    let (mut s, mut t, mut text, mut on): (Option<String>, String, String, bool) =
        (None, String::new(), String::new(), false);
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.name();
                if name.as_ref() == unit {
                    (s, t) = (None, String::new());
                } else if name.as_ref() == source || name.as_ref() == target {
                    text.clear();
                    on = true;
                }
            }
            Ok(Event::Text(e)) if on => text.push_str(&e),
            Ok(Event::GeneralRef(e)) if on => text.push_str(entity(e.as_ref())),
            Ok(Event::End(e)) => {
                let name = e.name();
                if on && s.is_none() && name.as_ref() == source {
                    s = Some(std::mem::take(&mut text));
                    on = false;
                } else if on && name.as_ref() == target {
                    t = std::mem::take(&mut text);
                    on = false;
                } else if name.as_ref() == unit
                    && let Some(s) = s.take()
                {
                    out.push((s, std::mem::take(&mut t), None));
                }
            }
            Ok(Event::Eof) | Err(_) => return out,
            _ => {}
        }
        buf.clear();
    }
}

fn entity(name: &str) -> &'static str {
    match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        _ => "",
    }
}

/// The paragraphs of a Word file.
fn docx(path: &Path) -> Texts {
    let mut xml = String::new();
    let read = fs::File::open(path)
        .ok()
        .and_then(|f| zip::ZipArchive::new(f).ok())
        .and_then(|mut z| {
            z.by_name("word/document.xml")
                .ok()?
                .take(100_000_000)
                .read_to_string(&mut xml)
                .ok()
        });
    if read.is_none() {
        return Vec::new();
    }
    let (mut r, mut out) = (Reader::from_str(&xml), Texts::new());
    let (mut text, mut on) = (String::new(), false);
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) if e.name().as_ref() == "w:t" => on = true,
            Ok(Event::End(e)) if e.name().as_ref() == "w:t" => on = false,
            Ok(Event::Text(e)) if on => text.push_str(&e),
            Ok(Event::GeneralRef(e)) if on => text.push_str(entity(e.as_ref())),
            Ok(Event::End(e)) if e.name().as_ref() == "w:p" => {
                let t = std::mem::take(&mut text);
                if t.chars().filter(|c| c.is_alphabetic()).count() > 3 {
                    out.push((t.trim().to_string(), String::new(), None));
                }
            }
            Ok(Event::Eof) | Err(_) => return out,
            _ => {}
        }
    }
}

fn po(path: &Path) -> Texts {
    let mut out = Texts::new();
    let (mut id, mut st, mut into) = (String::new(), String::new(), 0);
    let file = fs::read_to_string(path).unwrap_or_default();
    for line in file.lines().chain([""]) {
        let quoted = |l: &str| {
            let l = l.trim().trim_matches('"');
            l.replace("\\\"", "\"").replace("\\\\", "\\")
        };
        if let Some(l) = line.strip_prefix("msgid ") {
            (id, into) = (quoted(l), 1);
        } else if let Some(l) = line.strip_prefix("msgstr ") {
            (st, into) = (quoted(l), 2);
        } else if line.starts_with('"') {
            match into {
                1 => id += &quoted(line),
                2 => st += &quoted(line),
                _ => {}
            }
        } else if line.is_empty() {
            if !id.is_empty() {
                out.push((std::mem::take(&mut id), std::mem::take(&mut st), None));
            }
            st.clear();
            into = 0;
        } else {
            into = 0;
        }
    }
    out
}

fn properties(path: &Path) -> Texts {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with(['#', '!']))
        .filter_map(|l| l.split_once('='))
        .map(|(_, v)| (v.trim().replace("''", "'"), String::new(), None))
        .collect()
}

/// Guido's lockit: `Source_Text` and `Character_Limit`, wherever those columns are.
fn lockit(path: &Path) -> Texts {
    let Ok(mut book) = calamine::open_workbook_auto(path) else {
        return Vec::new();
    };
    let Some(Ok(sheet)) = book.worksheet_range_at(0) else {
        return Vec::new();
    };
    let mut rows = sheet.rows();
    let Some(head) = rows.next() else {
        return Vec::new();
    };
    let column = |n: &str| head.iter().position(|c| c.to_string() == n);
    let (Some(source), limit) = (column("Source_Text"), column("Character_Limit")) else {
        return Vec::new();
    };
    rows.filter_map(|r| {
        let s = r
            .get(source)
            .filter(|c| !matches!(c, Data::Empty))?
            .to_string();
        let l = limit.and_then(|l| r.get(l)?.to_string().parse().ok());
        Some((s, String::new(), l))
    })
    .collect()
}
