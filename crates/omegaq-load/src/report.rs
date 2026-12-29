// SPDX-License-Identifier: GPL-3.0-or-later
//! What came of a run, for people: `report.md`.

use std::fmt::Write as _;

use crate::{measured::lock, run::Outcome};

fn milliseconds(ms: f64) -> String {
    if ms < 10. {
        format!("{ms:.1}")
    } else {
        format!("{ms:.0}")
    }
}

impl Outcome {
    /// The most memory that the server had, and what it had on average; the same for its processors.
    pub fn needs(&self) -> [f64; 4] {
        let samples = lock(&self.stats.samples);
        let most =
            |f: fn(&crate::measured::Sample) -> f64| samples.iter().map(f).fold(0., f64::max);
        #[allow(clippy::cast_precision_loss)]
        let n = samples.len().max(1) as f64;
        [
            most(|s| s.megabytes),
            samples.iter().map(|s| s.megabytes).sum::<f64>() / n,
            most(|s| s.percent),
            samples.iter().map(|s| s.percent).sum::<f64>() / n,
        ]
    }

    pub fn errors(&self) -> usize {
        lock(&self.stats.kinds).values().map(|k| k.errors).sum()
    }

    pub fn report(&self) -> String {
        let mut out = format!("# Load simulation\n\n{}\n\n## In short\n\n", self.about);
        let [memory, average, cpu, cpu_average] = self.needs();
        let lost = match self.lost.len() {
            0 => "**Nothing is lost.**".to_owned(),
            n => format!("**{n} TEXTS ARE LOST.**"),
        };
        let _ = writeln!(
            out,
            "- {lost} {} texts that somebody confirmed and the server got were looked for in its projects.",
            self.given
        );
        let _ = writeln!(
            out,
            "- Copies and server are the same at the end: {} segments compared, {} differ. Not sent: {}. Refused, and only \
             in somebody's copy: {}.",
            self.compared, self.differ, self.unsent, self.only_here
        );
        let _ = writeln!(
            out,
            "- Requests that failed: {}. Lines in the server's log about something wrong: {}.",
            self.errors(),
            self.wrong.len()
        );
        let _ = writeln!(
            out,
            "- Memory of the server: at most {memory:.0} MB, on average {average:.0} MB."
        );
        let _ = writeln!(
            out,
            "- Processors of this computer ({}): the server needed {cpu_average:.0}% of them on average, at most \
             {cpu:.0}%.\n",
            self.processors
        );
        out += "## How long people waited\n\n| What | How often | Half are under (ms) | 95 of 100 are under | The longest | Errors |\n|---|---:|---:|---:|---:|---:|\n";
        for (name, k) in lock(&self.stats.kinds).iter() {
            let _ = writeln!(
                out,
                "| {name} | {} | {} | {} | {} | {} |",
                k.took.len(),
                milliseconds(k.under(50)),
                milliseconds(k.under(95)),
                milliseconds(k.under(100)),
                k.errors
            );
        }
        out += "\n## What happened\n\n";
        for (what, n) in lock(&self.stats.counts).iter() {
            let _ = writeln!(out, "- {what}: {n}");
        }
        let mut list = |title: &str, all: &[String]| {
            if !all.is_empty() {
                let _ = writeln!(out, "\n## {title}\n");
                for one in all.iter().take(50) {
                    let _ = writeln!(out, "- {one}");
                }
            }
        };
        list("Lost", &self.lost);
        let first = lock(&self.stats.kinds);
        let first: Vec<String> = first
            .iter()
            .filter_map(|(name, k)| Some(format!("{name}, {}", k.first_error.as_ref()?)))
            .collect();
        list("The first error of each kind", &first);
        list("Notes", &lock(&self.stats.notes));
        list("The server's log", &self.wrong);
        out
    }
}
