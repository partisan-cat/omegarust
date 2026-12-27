// SPDX-License-Identifier: GPL-3.0-or-later
//! The licences of the libraries and other people's files that are in the programs, as those licences ask.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt::Write as _,
    fs,
    path::Path,
};

use serde_json::Value;

use crate::{Result, text};

/// A licence's text, and the names that are said over it.
type Texts = BTreeMap<String, BTreeSet<String>>;

/// All of them, as one text.
pub fn all(about: &Value, root: &Path, programs: &[&str]) -> Result<String> {
    let mut texts = Texts::new();
    let mut without: BTreeSet<String> = BTreeSet::new();
    let libraries = libraries(about, programs);
    let mut list = String::new();
    for package in &libraries {
        let name = format!("{} {}", text(package, "name"), text(package, "version"));
        writeln!(
            list,
            "{name}: {}{}",
            text(package, "license"),
            match text(package, "repository") {
                "" => String::new(),
                place => format!(", {place}"),
            }
        )?;
        let folder = Path::new(text(package, "manifest_path")).parent();
        let found = licences_in(folder.unwrap_or(Path::new("")))?;
        if found.is_empty() {
            without.insert(name.clone());
        }
        for licence in found {
            texts.entry(licence).or_default().insert(name.clone());
        }
    }
    let data = root.join("crates/omegaq-core/data");
    let mut others = String::new();
    for read_me in ["README.md", "dictionaries/README.md"] {
        writeln!(
            others,
            "{}\n",
            fs::read_to_string(data.join(read_me))?.trim()
        )?;
    }
    for file in sorted(&data.join("dictionaries"))? {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        if let Some(language) = name.strip_suffix(".licence.txt") {
            let licence = tidy(&fs::read_to_string(&file)?);
            let of = format!("dictionary {language}");
            texts.entry(licence).or_default().insert(of);
        }
    }
    let line = "=".repeat(100);
    let mut out = format!(
        "OmegaQ is free software, GPL-3.0-or-later: see LICENSE.txt. It is derived in part from OmegaT 6.1.1, copyright (C)\n\
         the OmegaT team, https://omegat.org, GPL-3.0-or-later. These libraries and files of others are in it.\n\n\
         {} libraries:\n\n{list}\nOther files:\n\n{others}",
        libraries.len()
    );
    if !without.is_empty() {
        let names: Vec<&str> = without.iter().map(String::as_str).collect();
        write!(
            out,
            "These come without the text of their licence, which is the one named in the list: {}.\n\n",
            names.join(", ")
        )?;
    }
    for (licence, names) in texts {
        let names: Vec<String> = names.into_iter().collect();
        write!(out, "{line}\n{}\n{line}\n\n{licence}\n\n", names.join(", "))?;
    }
    Ok(out)
}

/// The packages that end up in the programs: not those that only build or test, nor our own.
fn libraries<'a>(about: &'a Value, programs: &[&str]) -> Vec<&'a Value> {
    let list = |v: &'a Value| v.as_array().map_or(&[][..], Vec::as_slice);
    let packages: HashMap<&str, &Value> = list(&about["packages"])
        .iter()
        .map(|p| (text(p, "id"), p))
        .collect();
    let nodes: HashMap<&str, &Value> = list(&about["resolve"]["nodes"])
        .iter()
        .map(|n| (text(n, "id"), n))
        .collect();
    let ours: BTreeSet<&str> = list(&about["workspace_members"])
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let first = packages
        .iter()
        .filter(|(_, p)| programs.contains(&text(p, "name")));
    let mut todo: Vec<&str> = first.map(|(id, _)| *id).collect();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(node) = nodes.get(id) else { continue };
        for dep in list(&node["deps"]) {
            let normal = |k: &Value| k["kind"].is_null();
            if list(&dep["dep_kinds"]).iter().any(normal) {
                todo.push(text(dep, "pkg"));
            }
        }
    }
    let found = seen.iter().filter(|id| !ours.contains(*id));
    let mut found: Vec<&Value> = found.filter_map(|id| packages.get(id).copied()).collect();
    found.sort_by_key(|p| (text(p, "name"), text(p, "version")));
    found
}

fn sorted(folder: &Path) -> Result<Vec<std::path::PathBuf>> {
    let mut out = Vec::new();
    for file in fs::read_dir(folder)? {
        out.push(file?.path());
    }
    out.sort();
    Ok(out)
}

/// The same licence with other spaces is the same.
fn tidy(text: &str) -> String {
    let lines = text.lines().map(str::trim_end);
    lines
        .collect::<Vec<_>>()
        .join("\n")
        .trim_matches('\n')
        .to_owned()
}

fn licences_in(folder: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for path in sorted(folder)? {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = name.to_lowercase();
        let named = ["licen", "copying", "notice", "unlicense", "copyright"]
            .iter()
            .any(|n| name.starts_with(n));
        if named && path.is_dir() {
            for inside in sorted(&path)? {
                if inside.is_file() {
                    out.push(tidy(&String::from_utf8_lossy(&fs::read(inside)?)));
                }
            }
        } else if named && path.is_file() && !name.ends_with(".rs") {
            out.push(tidy(&String::from_utf8_lossy(&fs::read(&path)?)));
        }
    }
    out.retain(|t| !t.is_empty());
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_what_is_in_the_program() {
        let dep = |to: &str, kind: Value| json!({"pkg": to, "dep_kinds": [{"kind": kind}]});
        let package = |id: &str| json!({"id": id, "name": id, "version": "1"});
        let packages: Vec<Value> = ["app", "a", "b", "builds", "tests"]
            .iter()
            .map(|id| package(id))
            .collect();
        let about = json!({
            "packages": packages,
            "workspace_members": ["app"],
            "resolve": {"nodes": [
                {"id": "app", "deps": [
                    dep("a", Value::Null), dep("builds", json!("build")), dep("tests", json!("dev")),
                ]},
                {"id": "a", "deps": [dep("b", Value::Null)]},
                {"id": "b", "deps": [dep("a", Value::Null)]},
            ]},
        });
        let names: Vec<_> = libraries(&about, &["app"])
            .into_iter()
            .map(|p| text(p, "name"))
            .collect();
        assert_eq!(names, ["a", "b"]);
    }
}
