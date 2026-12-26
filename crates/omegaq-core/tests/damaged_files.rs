// SPDX-License-Identifier: GPL-3.0-or-later
//! Files come from strangers. Whatever is in one, reading it ends, and gives units or an error, never a crash.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use omegaq_core::{
    Text,
    formats::{Change, Changes, Format, Options},
};

/// Numbers that look like chance and are the same each time.
struct Chance(u64);

impl Chance {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(n.max(1)).unwrap()).unwrap()
    }
}

const PIECES: [&[u8]; 20] = [
    b"<",
    b">",
    b"\"",
    b"\\",
    b"&",
    b"\n",
    b"\r",
    b"\xEF\xBF\xBC",
    b"</g>",
    b"<mrk mtype=\"seg\" mid=\"1\">",
    b"</mrk>",
    b"<bpt id=\"1\">",
    b"</source>",
    b"msgid \"",
    b"msgstr[9] \"x\"\n",
    b"#| ",
    b"[",
    b"=",
    b"\xCC\x81",
    b"]]>",
];

fn spoil(bytes: &mut Vec<u8>, chance: &mut Chance) {
    for _ in 0..=chance.below(4) {
        let at = chance.below(bytes.len());
        let to = (at + chance.below(40)).min(bytes.len());
        match chance.below(4) {
            0 => drop(bytes.drain(at..to)),
            1 => {
                let copy = bytes[at..to].to_vec();
                let into = chance.below(bytes.len());
                bytes.splice(into..into, copy);
            }
            2 => bytes[at] = u8::try_from(chance.below(256)).unwrap(),
            _ => drop(bytes.splice(at..at, PIECES[chance.below(PIECES.len())].iter().copied())),
        }
    }
}

/// A package with one of its parts spoiled.
fn spoil_part(bytes: &[u8], chance: &mut Chance) -> Vec<u8> {
    use std::io::{Cursor, Read as _, Write as _};
    let mut from = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut to = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let names: Vec<String> = from
        .file_names()
        .map(|n| n.unwrap().into_owned())
        .filter(|n| !n.contains("media") && !n.contains("theme"))
        .collect();
    let which = &names[chance.below(names.len())];
    for i in 0..from.len() {
        let mut part = from.by_index(i).unwrap();
        let name = part.name().unwrap().into_owned();
        let mut text = Vec::new();
        part.read_to_end(&mut text).unwrap();
        if name == *which {
            spoil(&mut text, chance);
        }
        to.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        to.write_all(&text).unwrap();
    }
    to.finish().unwrap().into_inner()
}

#[test]
fn nothing_crashes_the_readers() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let folder = here.join("../../tools/answer-key/formats");
    let mut chance = Chance(0x5EED_0F01);
    let (source, target) = ("en".parse().unwrap(), "ar".parse().unwrap());
    for (name, times) in [
        ("corners.po", 1500),
        ("corners.xlf", 1500),
        ("two.xlf", 1500),
        ("plural-context.po", 1500),
        ("tags.xlf", 1500),
        ("android.xml", 1500),
        ("resources.resx", 500),
        ("small.json", 1500),
        ("list.yaml", 1500),
        ("layout.html", 1500),
        ("page.html", 100),
        ("text.txt", 500),
        ("languages.csv", 1500),
        ("memoq.mqxliff", 500),
        ("phrase.mxliff", 500),
        ("languages.xlsx", 150),
        ("small.xlsx", 150),
        ("small.docx", 150),
        ("small.pptx", 60),
    ] {
        let (mut read, mut refused) = (0, 0);
        let own = here.join("tests/files").join(name);
        let path = if own.exists() { own } else { folder.join(name) };
        let good = std::fs::read(&path).unwrap();
        let format = Format::of(&path, &good).unwrap();
        for i in 0..times {
            let packed = good.starts_with(b"PK");
            let bytes = if packed && i % 5 > 0 {
                spoil_part(&good, &mut chance)
            } else {
                let mut bytes = good.clone();
                spoil(&mut bytes, &mut chance);
                bytes
            };
            let targets = std::slice::from_ref(&target);
            let options = format.settled(&bytes, &Options::default(), &source, targets);
            let read_it = |o: &Options| format.read(&bytes, o);
            let Ok(contents) = options.as_ref().map_err(Clone::clone).and_then(read_it) else {
                refused += 1;
                continue;
            };
            let options = options.unwrap();
            read += 1;
            let nothing = format.write(&bytes, &options, &target, &Changes::new());
            assert_eq!(nothing.unwrap(), bytes);
            let changes: Changes = contents
                .units
                .iter()
                .filter(|u| !u.key.contains("header"))
                .map(|u| {
                    let mut text = Text::from("字");
                    text.push_text(&u.source);
                    let change = Change {
                        parts: vec![Some(text); u.parts.len().max(1)],
                        level: 1,
                        ..Change::of(Text::default())
                    };
                    (u.key.clone(), change)
                })
                .collect();
            // what was written is read again, with every translation in it
            let keep = |e: &dyn std::fmt::Display| -> ! {
                std::fs::write(std::env::temp_dir().join("omegaq-damaged"), &bytes).unwrap();
                panic!("{name}: {e}")
            };
            let written = match format.write(&bytes, &options, &target, &changes) {
                Ok(w) => w,
                // the encoding that the damage says may have no room for it
                Err(e) if e.key == "encoding.missing" => continue,
                Err(e) => keep(&e),
            };
            let again = match format.read(&written, &options) {
                Ok(a) => a,
                Err(e) => keep(&e),
            };
            if again.units.len() != contents.units.len() {
                keep(&format!(
                    "{} units, then {}",
                    contents.units.len(),
                    again.units.len()
                ));
            }
        }
        eprintln!("{name}: {read} read, {refused} refused");
        assert!(read > 0);
    }
}
