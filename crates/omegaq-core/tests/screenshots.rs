// SPDX-License-Identifier: GPL-3.0-or-later
//! Screenshots: found in folders, tables and Excel files, and given to the right segments.
#![allow(clippy::unwrap_used)]

use std::collections::{HashMap, HashSet};

use omegaq_core::{
    Text,
    project::{Cutting, Project},
    queries::{self, Field, Format, Place},
    screenshots::{
        ByHand, Folder, From, Inside, KnownTexts, Picture, Screenshots, Shots, Source, connect,
        ending_of, guess, in_document, is_picture_link, name_for, size_of,
    },
};

fn folder(files: &[&str]) -> Folder {
    Folder::new(files.iter().map(|f| (*f).to_owned()).collect())
}

/// The files of each ID, by the names of the files alone.
fn by_name(files: &[&str], ids: &[&str]) -> Vec<Vec<String>> {
    let folder = folder(files);
    let mut out = vec![Vec::new(); ids.len()];
    for (file, of) in folder.by_ids(ids.iter().copied()) {
        for id in of {
            out[id].push(folder.files()[file].clone());
        }
    }
    out
}

#[test]
fn names_of_files() {
    let ids = [
        "menu.start",
        "menu.start.title",
        "menu.quit",
        "start",
        "1042",
        "7",
        "credits",
    ];
    let files = [
        "UI/menu.start.png",
        "UI/Menu_Start_2.JPG",
        "UI/menu.start.title.png",
        "UI/MenuQuit.png",
        "press start to go.png",
        "start.png",
        "start (3).png",
        "loc-1042-final.png",
        "7.png",
        "level 7.png",
        "credits/first.png",
        "credits/second.png",
    ];
    assert_eq!(
        by_name(&files, &ids),
        [
            vec!["UI/Menu_Start_2.JPG", "UI/menu.start.png"],
            vec!["UI/menu.start.title.png"],
            vec!["UI/MenuQuit.png"],
            vec!["start (3).png", "start.png"],
            vec!["loc-1042-final.png"],
            vec!["7.png"],
            vec!["credits/first.png", "credits/second.png"],
        ]
    );
    // one picture of two strings
    assert_eq!(
        by_name(&["menu.start + menu.quit.png"], &ids)[..3],
        [
            vec!["menu.start + menu.quit.png"],
            vec![],
            vec!["menu.start + menu.quit.png"]
        ]
    );
}

#[test]
fn names_in_cells() {
    let f = folder(&["a/One.png", "a/two.png", "b/two.png", "x, y.png"]);
    assert_eq!(f.named("one"), ["a/One.png"]);
    assert_eq!(f.named("C:\\Shots\\one.PNG"), ["a/One.png"]);
    assert_eq!(f.named("b\\two.png"), ["b/two.png"]);
    assert_eq!(
        f.named("one.png, two.png\nthree.png"),
        ["a/One.png", "a/two.png"]
    );
    assert_eq!(f.named("x, y.png"), ["x, y.png"]);
    assert!(f.named("three").is_empty());
    let taken = |n: &str| ["menu_start.png", "menu_start_2.png"].contains(&n);
    assert_eq!(name_for("menu/start", "png", taken), "menu_start_3.png");
    assert_eq!(name_for("", "jpg", |_| false), "screenshot.jpg");
}

#[test]
fn links() {
    for yes in [
        "https://example.com/a/b.PNG?w=20",
        "https://drive.google.com/file/d/1a/view?usp=sharing",
        "https://drive.google.com/open?id=1a",
        "https://team.sharepoint.com/:i:/s/loc/Eabc",
        "https://www.dropbox.com/s/abc/menu.jpg?dl=0",
    ] {
        assert!(is_picture_link(yes), "{yes}");
    }
    for no in [
        "https://tracker.example.com/T-1",
        "https://docs.google.com/spreadsheets/d/1a/edit",
        "https://drive.google.com/drive/folders/1a",
        "https://team.sharepoint.com/:x:/s/loc/Eabc",
    ] {
        assert!(!is_picture_link(no), "{no}");
    }
}

/// Pictures over the cells, in the cells of Excel and of WPS, links and formulas.
#[test]
fn an_excel_file_with_pictures() {
    let at = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/screenshots.xlsx");
    let (grid, pictures) = queries::open_with_pictures(at.as_ref()).unwrap();
    let sheet = &grid.sheets[0];
    let f = Format::guess(sheet, Format::heading_row(sheet));
    assert_eq!(f.columns[4].field, Field::Screenshot);
    let all = f.read_with(&grid, &pictures);
    let of = |id: &str| {
        let q = all.iter().find(|q| q.id == id).unwrap();
        q.pictures.clone()
    };
    let link = |l: &str| vec![Picture::Link(l.into())];
    let bytes = std::fs::read(at).unwrap();
    let colour = |id: &str| {
        let all = of(id);
        let [Picture::Part(Inside::Queries, name)] = &all[..] else {
            panic!("{id}: {all:?}");
        };
        let png = omegaq_core::formats::pictures::part(&bytes, name).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        name.clone()
    };
    assert_eq!(colour("menu.start"), "xl/media/image1.png");
    assert_eq!(colour("menu.help"), "xl/media/image2.png");
    assert_eq!(colour("menu.wps"), "xl/media/wps.png");
    assert_eq!(colour("menu.cell"), "xl/media/cell.png");
    assert_eq!(of("menu.quit"), link("https://example.com/shots/quit.png"));
    assert_eq!(of("menu.load"), [Picture::Name("load.png".into())]);
    assert_eq!(of("menu.save"), link("https://example.com/page?id=7"));
    assert_eq!(
        of("menu.back"),
        link("https://drive.google.com/file/d/abc123/view")
    );
    // a new picture is news, and none is as it was before there were pictures
    let mut q = all[0].clone();
    let with = q.news();
    q.pictures.clear();
    assert_ne!(q.news(), with);
}

#[test]
fn which_segments() {
    let texts: Vec<(i64, &str, Text)> = [
        (1, "menu.start", "Start"),
        (2, "menu.quit", "Quit"),
        (3, "shop.quit", "Quit"),
        (4, "", "No name"),
    ]
    .map(|(i, n, t)| (i, n, Text::from(t)))
    .into();
    let places = || {
        texts.iter().map(|(segment, name, source)| Place {
            segment: *segment,
            document: "menu.json",
            name,
            context: "",
            source,
        })
    };
    let folder = folder(&["menu.start.png", "wrong menu.quit.png", "shop.png"]);
    let csv = "Text;Capture;Key\nQuit;shop;shop.quit\nNo name;https://example.com/x;\n;menu.start.png;menu.quit\nQuit;;\n";
    let options = omegaq_core::formats::Options::default();
    let grid = omegaq_core::formats::Format::Csv
        .grid(csv.as_bytes(), &options)
        .unwrap();
    let known = KnownTexts {
        ids: HashSet::from(["menu.start".into(), "menu.quit".into(), "shop.quit".into()]),
        sources: HashSet::from(["quit".into(), "start".into(), "no name".into()]),
    };
    let format = guess(&grid.sheets[0], Some(0), &known, &folder);
    let fields: Vec<Field> = format.columns.iter().map(|c| c.field).collect();
    assert_eq!(fields, [Field::Source, Field::Screenshot, Field::Id]);
    let list = format.read_list(&grid, &Default::default());
    assert_eq!(list.len(), 3);
    let document = in_document(5, &grid, &Default::default(), &known, &folder);
    assert_eq!(document, list);

    let by_hand = HashMap::from([(
        2,
        ByHand {
            with: Vec::new(),
            without: vec![Picture::File("wrong menu.quit.png".into())],
        },
    )]);
    let listed = [(From::List, list)];
    let found: Shots = connect(
        &Source {
            folder: &folder,
            by_name: true,
            listed: &listed,
            by_hand: &by_hand,
            known: &HashMap::from([(1, vec![Picture::Name("shop".into())])]),
        },
        places(),
    );
    let of = |id: i64| -> Vec<(Picture, From)> {
        let all = found.get(&id).into_iter().flatten();
        all.map(|s| (s.picture.clone(), s.from)).collect()
    };
    let file = |f: &str| Picture::File(f.into());
    // what a server has found in a document is looked for in the folder of the person
    let by_name = (file("menu.start.png"), From::Name);
    assert_eq!(of(1), [(file("shop.png"), From::Document), by_name]);
    assert_eq!(of(2), [(file("menu.start.png"), From::List)]);
    assert_eq!(of(3), [(file("shop.png"), From::List)]);
    assert_eq!(
        of(4),
        [(Picture::Link("https://example.com/x".into()), From::List)]
    );
}

#[test]
fn sizes_of_pictures() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/pictures");
    let mut n = 0;
    for file in std::fs::read_dir(folder).unwrap().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let bytes = std::fs::read(file.path()).unwrap();
        let ending = name.rsplit('.').next().unwrap();
        assert_eq!(ending_of(&bytes), Some(ending), "{name}");
        let size = (ending != "tiff").then_some((40, 24));
        assert_eq!(size_of(&bytes), size, "{name}");
        // half of a file is no reason to stop
        for end in 0..bytes.len().min(400) {
            let _ = size_of(&bytes[..end]);
        }
        n += 1;
    }
    assert_eq!(n, 9);
}

/// What a project keeps, and the pictures of its Excel documents, whose columns nobody has to say.
#[test]
fn in_a_project() {
    let file = std::env::temp_dir().join(format!("omegaq-shots-{}.omegaq", std::process::id()));
    std::fs::remove_file(&file).ok();
    let targets = ["es-AR".parse().unwrap()];
    let mut p = Project::create(&file, "Zed", &"en".parse().unwrap(), &targets, "Ana").unwrap();
    let at = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/screenshots.xlsx");
    let bytes = std::fs::read(at).unwrap();
    let (options, cutting) = (Default::default(), Cutting::Sentences);
    p.add_document("a.xlsx", &bytes, &options, &cutting)
        .unwrap();
    let json = br#"{"menu.start": "Start", "menu.back": "Back"}"#;
    p.add_document("b.json", json, &options, &cutting).unwrap();
    assert_eq!(p.screenshots().unwrap(), None);

    let mut known = KnownTexts::default();
    let segments = p.segments(2, &targets[0]).unwrap();
    for s in &segments {
        known.add(&Place {
            segment: s.id,
            document: "b.json",
            name: &s.name,
            context: &s.context,
            source: &s.source,
        });
    }
    let books = p.books().unwrap();
    assert_eq!(books.len(), 1);
    let (grid, pictures) = books[0].read().unwrap();
    let rows = in_document(1, &grid, &pictures, &known, &Folder::default());
    let start = rows.iter().find(|r| r.id == "menu.start").unwrap();
    let part = Picture::Part(Inside::Document(1), "xl/media/image1.png".into());
    assert_eq!(start.pictures, [part]);
    assert!(rows.iter().any(|r| r.id == "menu.back"));

    let said = Screenshots {
        folder: "Shots".into(),
        ..Screenshots::default()
    };
    p.set_screenshots(Some(&said)).unwrap();
    let hand = ByHand {
        with: vec![Picture::File("a/b.png".into())],
        without: vec![Picture::Link("https://example.com/x.png".into())],
    };
    let by_hand = HashMap::from([(segments[0].id, hand)]);
    p.set_screenshots_by_hand(&by_hand).unwrap();
    drop(p);
    let p = Project::open(&file, "Ana").unwrap();
    assert_eq!(p.screenshots().unwrap(), Some(said));
    assert_eq!(p.screenshots_by_hand().unwrap(), by_hand);
    drop(p);
    std::fs::remove_file(&file).ok();
}
