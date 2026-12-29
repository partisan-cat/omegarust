// SPDX-License-Identifier: GPL-3.0-or-later
//! `omegaq-load [--data FOLDER] [--minutes 20] [--pace 5] [--kill] [--write-tms] [--server PROGRAM] [--out FOLDER]`:
//! the load simulation. Without `--data` it makes its own, of the same size. Without `--out` each run has
//! a folder of its own in `load`, or where `OMEGAQ_LOAD` says. The report is there at the end.

use std::{fs, path::PathBuf, process::ExitCode};

use omegaq_load::{
    Result,
    data::{self, Data},
    run::{Options, run},
};

fn go() -> Result<bool> {
    let beside = std::env::current_exe()?;
    let program = format!("omegaq-server{}", std::env::consts::EXE_SUFFIX);
    let mut given = None;
    let mut o = Options {
        server: beside.with_file_name(program),
        out: PathBuf::new(),
        minutes: 20.,
        pace: 5.,
        kill: false,
        writes: false,
    };
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        let mut value = || {
            words
                .next()
                .ok_or(format!("{word}: something is missing after it"))
        };
        match word.as_str() {
            "--data" => given = Some(PathBuf::from(value()?)),
            "--minutes" => o.minutes = value()?.parse()?,
            "--pace" => o.pace = value()?.parse()?,
            "--server" => o.server = value()?.into(),
            "--out" => o.out = value()?.into(),
            "--kill" => o.kill = true,
            "--write-tms" => o.writes = true,
            _ => return Err(format!("{word} is not known").into()),
        }
    }
    if o.out.as_os_str().is_empty() {
        // each run has a folder of its own: load/1, load/2, ...
        let place = std::env::var_os("OMEGAQ_LOAD").map_or("load".into(), PathBuf::from);
        let mut all = (1..).map(|n: u32| place.join(n.to_string()));
        o.out = all.find(|f| !f.exists()).unwrap_or_default();
    }
    if o.out.join("server").exists() {
        return Err(format!(
            "{} has a run already: delete it, or say --out ANOTHER",
            o.out.display()
        )
        .into());
    }
    fs::create_dir_all(&o.out)?;
    // not the canonical one, which on Windows begins in a way that not everything understands
    o.out = std::path::absolute(&o.out)?;
    let data = match given {
        Some(folder) => Data::read(&folder)?,
        None => data::make(&o.out.join("data"), data::FULL)?,
    };
    let outcome = run(&data, &o)?;
    let report = o.out.join("report.md");
    fs::write(&report, outcome.report())?;
    println!("{}", outcome.report());
    println!("The report: {}", report.display());
    Ok(outcome.lost.is_empty() && outcome.differ == 0 && outcome.unsent == 0)
}

fn main() -> ExitCode {
    match go() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(2),
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}
