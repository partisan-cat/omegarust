// SPDX-License-Identifier: GPL-3.0-or-later
//! How long a TM of a million entries takes, and how much memory. Run it by hand:
//! `cargo test --release -p omegaq-core --test big_tm -- --ignored --nocapture`
#![allow(clippy::unwrap_used, clippy::cast_precision_loss)]

mod common;

use std::time::Instant;

use omegaq_core::tm::{Context, Entry, Memory};

/// The program's own memory in MB, without the files that the system keeps at hand.
fn held() -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status
        .lines()
        .find(|l| l.starts_with("RssAnon"))
        .unwrap_or_default();
    let kb: f64 = line
        .split_whitespace()
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(0.0);
    kb / 1024.0
}

/// Numbers that look random and are the same each time.
struct Dice(u64);

impl Dice {
    fn next(&mut self, most: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % most
    }
}

#[test]
#[ignore = "takes minutes and makes a big file"]
fn a_million_entries() {
    let Some(key) = common::answer_key() else {
        return;
    };
    let count: usize = std::env::var("ENTRIES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(1_000_000);
    // real sentences, each time with other words from the same texts
    let mut texts: Vec<(String, String)> = Vec::new();
    for name in ["tico19", "interface"] {
        for e in common::lines(&key.join(format!("tm/{name}.entries.jsonl"))) {
            texts.push((
                e["source"].as_str().unwrap().into(),
                e["target"].as_str().unwrap().into(),
            ));
        }
    }
    let words: Vec<String> = texts
        .iter()
        .flat_map(|(s, _)| s.split(' ').map(String::from))
        .collect();
    let mut dice = Dice(7);
    let make = |dice: &mut Dice| {
        let (source, target) = &texts[dice.next(texts.len())];
        let mut s: Vec<&str> = source.split(' ').collect();
        for _ in 0..=s.len() / 4 {
            let at = dice.next(s.len());
            s[at] = &words[dice.next(words.len())];
        }
        (s.join(" "), target.clone())
    };
    let path = std::env::temp_dir().join("omegaq-big.omegatm");
    let _ = std::fs::remove_file(&path);
    let (en, es) = ("en".parse().unwrap(), "es-AR".parse().unwrap());
    let start = Instant::now();
    let mut m = Memory::create(&path, "Big", &en, &es).unwrap();
    m.together(|m| {
        for i in 0..count {
            let (source, target) = make(&mut dice);
            m.add(&Entry {
                source: source.as_str().into(),
                target: target.as_str().into(),
                changed_by: "Ana".into(),
                changed_at: i64::try_from(i).unwrap(),
                ..Entry::default()
            })?;
        }
        Ok(())
    })
    .unwrap();
    println!(
        "made: {:.0} s, {:.0} MB held",
        start.elapsed().as_secs_f64(),
        held()
    );
    drop(m);
    println!(
        "file: {:.0} MB",
        std::fs::metadata(&path).unwrap().len() as f64 / 1e6
    );

    let start = Instant::now();
    // (what the test itself holds is in it too)
    let before = held();
    let mut m = Memory::open(&path).unwrap();
    println!("opened: {:.0} ms", start.elapsed().as_secs_f64() * 1e3);
    let mut times = Vec::new();
    let mut hits = 0;
    for _ in 0..2000 {
        let (source, _) = make(&mut dice);
        let start = Instant::now();
        let found = m
            .find(
                &source.as_str().into(),
                &Context::default(),
                60,
                20,
                &|_| true,
            )
            .unwrap();
        times.push(start.elapsed().as_secs_f64() * 1e3);
        hits += found.len();
    }
    times.sort_by(f64::total_cmp);
    println!(
        "2,000 searches: {hits} hits; half under {:.1} ms, 95% under {:.1} ms, the longest {:.1} ms; {:.0} MB more held, {:.0} MB in all",
        times[1000],
        times[1900],
        times[1999],
        held() - before,
        held()
    );
    let start = Instant::now();
    for i in 0..200 {
        let (source, target) = make(&mut dice);
        let e = Entry {
            source: source.as_str().into(),
            target: target.as_str().into(),
            changed_at: i,
            ..Entry::default()
        };
        let id = m.replace(&e).unwrap();
        if i % 2 == 0 {
            m.remove(id).unwrap();
        }
    }
    println!(
        "200 entries added one by one, half of them taken out: {:.0} ms",
        start.elapsed().as_secs_f64() * 1e3
    );
    let start = Instant::now();
    let mut n = 0;
    m.each(|e| {
        n += usize::from(e.entry.target.chars().contains("salud"));
        Ok(true)
    })
    .unwrap();
    println!(
        "all read: {:.0} ms, {n} found",
        start.elapsed().as_secs_f64() * 1e3
    );
    assert!(held() - before < 50.0);
    drop(m);
    std::fs::remove_file(&path).unwrap();
}
