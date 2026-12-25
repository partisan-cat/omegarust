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

#[test]
fn nothing_crashes_the_readers() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/answer-key/formats");
    let mut chance = Chance(0x5EED_0F01);
    let options = Options::default();
    let target = "ar".parse().unwrap();
    let (mut read, mut refused) = (0, 0);
    for name in ["corners.po", "corners.xlf", "plural-context.po", "tags.xlf"] {
        let path = folder.join(name);
        let good = std::fs::read(&path).unwrap();
        let format = Format::of(&path, &good).unwrap();
        for _ in 0..1500 {
            let mut bytes = good.clone();
            spoil(&mut bytes, &mut chance);
            let Ok(contents) = format.read(&bytes, &options) else {
                refused += 1;
                continue;
            };
            read += 1;
            assert_eq!(
                format
                    .write(&bytes, &options, &target, &Changes::new())
                    .unwrap(),
                bytes
            );
            let changes: Changes = contents
                .units
                .iter()
                .filter(|u| !u.key.contains("header"))
                .map(|u| {
                    let mut text = Text::from("字");
                    text.push_text(&u.source);
                    let change = Change {
                        parts: vec![Some(text); u.parts.len().max(1)],
                        complete: true,
                        level: 1,
                    };
                    (u.key.clone(), change)
                })
                .collect();
            // what was written is read again, with every translation in it
            let written = format.write(&bytes, &options, &target, &changes).unwrap();
            let again = format.read(&written, &options);
            let again = again.unwrap_or_else(|e| {
                std::fs::write(std::env::temp_dir().join("omegaq-damaged"), &bytes).unwrap();
                panic!("{name}: {e}")
            });
            assert_eq!(again.units.len(), contents.units.len(), "{name}");
        }
    }
    eprintln!("{read} read, {refused} refused");
    assert!(read > 500 && refused > 100);
}
