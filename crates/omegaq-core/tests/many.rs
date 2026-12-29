// SPDX-License-Identifier: GPL-3.0-or-later
//! Files with very many texts: four times as many take about four times as long, and not sixteen times. It measures time,
//! so it is run by hand: `cargo test -p omegaq-core --test many -- --ignored --nocapture`
#![allow(clippy::unwrap_used)]
use omegaq_core::{
    Text,
    formats::{Change, Changes, Format, Options},
};
use std::time::Instant;
type Make = (
    &'static str,
    &'static str,
    fn(usize) -> String,
    &'static str,
);
#[test]
#[ignore = "measures time"]
fn time_grows_like_the_file() {
    let en = "en".parse().unwrap();
    let es: omegaq_core::Language = "es".parse().unwrap();
    let all: Vec<Make> = vec![
        (
            "a.json",
            "{\n",
            |i| format!("\"k{i}\": \"Text {i} here\",\n"),
            "\"z\": \"End\"}",
        ),
        (
            "a.xml",
            "<r>",
            |i| format!("<e id=\"k{i}\"><t>Text {i} here</t></e>\n"),
            "</r>",
        ),
        (
            "strings.xml",
            "<resources>",
            |i| format!("<string name=\"k{i}\">Text {i} here</string>\n"),
            "</resources>",
        ),
        (
            "a.resx",
            "<root>",
            |i| {
                format!(
                    "<data name=\"k{i}\" xml:space=\"preserve\"><value>Text {i} here</value></data>\n"
                )
            },
            "</root>",
        ),
        ("a.properties", "", |i| format!("k{i}=Text {i} here\n"), ""),
        (
            "a.yaml",
            "en:\n",
            |i| format!("  k{i}: Text {i} here\n"),
            "",
        ),
        (
            "a.po",
            "msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\n",
            |i| format!("msgid \"Text {i} here\"\nmsgstr \"\"\n\n"),
            "",
        ),
        (
            "a.csv",
            "ID,en,es\n",
            |i| format!("k{i},Text {i} here,\n"),
            "",
        ),
        ("a.txt", "", |i| format!("Text {i} here\n\n"), ""),
        (
            "a.html",
            "<html><body>",
            |i| format!("<p>Text <b>{i}</b> here</p>\n"),
            "</body></html>",
        ),
        (
            "a.xlf",
            "<xliff version=\"1.2\"><file source-language=\"en\" target-language=\"es\" original=\"x\" datatype=\"plaintext\"><body>",
            |i| format!("<trans-unit id=\"{i}\"><source>Text {i} here</source></trans-unit>\n"),
            "</body></file></xliff>",
        ),
        (
            "a2.xlf",
            "<xliff xmlns=\"urn:oasis:names:tc:xliff:document:2.0\" version=\"2.0\" srcLang=\"en\" trgLang=\"es\"><file id=\"f\">",
            |i| {
                format!(
                    "<unit id=\"{i}\"><segment><source>Text {i} here</source></segment></unit>\n"
                )
            },
            "</file></xliff>",
        ),
    ];
    for (name, a, one, z) in all {
        let mut times = Vec::new();
        for n in [5000, 20000] {
            let bytes = format!("{a}{}{z}", (0..n).map(one).collect::<String>()).into_bytes();
            let f = Format::of(std::path::Path::new(name), &bytes).unwrap();
            let t = Instant::now();
            let o = f
                .settled(&bytes, &Options::default(), &en, std::slice::from_ref(&es))
                .unwrap();
            let c = f.read(&bytes, &o).unwrap();
            let read = t.elapsed();
            let t = Instant::now();
            let changes: Changes = c
                .units
                .iter()
                .map(|u| (u.key.clone(), Change::of(Text::from("Hola"))))
                .collect();
            f.write(&bytes, &o, &es, &changes).unwrap();
            times.push((c.units.len(), read.as_millis(), t.elapsed().as_millis()));
        }
        println!("{name}: {times:?}");
        let [(_, read, write), (_, more_read, more_write)] = times[..] else {
            unreachable!("two sizes");
        };
        assert!(more_read < 9 * read.max(20), "{name} is slow to read");
        assert!(more_write < 9 * write.max(20), "{name} is slow to write");
    }
}
