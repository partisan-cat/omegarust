// SPDX-License-Identifier: GPL-3.0-or-later
//! The plural and gender forms of a file as texts of their own, whatever its format: each message that ICU's rules can
//! read ([`super::icu`]) becomes one unit for each of its forms, and goes back in the file as one message.
//!
//! All six categories of numbers become units, as each language needs others; those that a language does not have are
//! hidden there, as the plural forms of a PO are.

use std::{borrow::Cow, collections::HashMap, sync::LazyLock};

use super::{
    Cases, Change, Changes, Unit,
    icu::{CATEGORIES, Choice, Form, Message},
    is_header,
};
use crate::{Error, Language, Result, Text};

/// The number of a unit's form if it is the first category; the ordinals come after the six cardinals. Below are the
/// numbers of gettext's forms.
const FIRST: u8 = 16;
/// The form of a unit that every language has: `=1`, `female`.
const ALWAYS: u8 = 64;
/// In the number that says which forms a language has, the lowest eight bits are how many gettext has; this is "all".
const ALL_GETTEXT: u32 = 255;
/// Between the key of a unit and its form.
const OF: char = '\u{2}';

/// Whether a language has the form of a unit, in SQL: the units are `u`, their document in the language is `d`.
pub(crate) const SHOWN: &str = "(u.form IS NULL OR d.forms IS NULL OR CASE WHEN u.form < 16 THEN u.form < (d.forms & 255) \
     ELSE u.form >= 64 OR (d.forms >> u.form) & 1 END)";

/// The same as [`SHOWN`].
#[must_use]
pub fn is_shown(form: Option<u8>, forms: Option<u32>) -> bool {
    match (form, forms) {
        (None, _) | (_, None) | (Some(ALWAYS..), _) => true,
        (Some(f @ ..FIRST), Some(n)) => u32::from(f) < n & 255,
        (Some(f), Some(n)) => n.checked_shr(f.into()).is_some_and(|n| n & 1 == 1),
    }
}

/// A category of numbers of a language.
#[derive(Clone, Copy, Debug)]
struct Category {
    index: usize,
    /// Some that take it: `1, 21, 31, …`.
    numbers: &'static str,
    /// Only whole millions take it. Few files have it, and without it they get "other".
    rare: bool,
}

type Table = HashMap<&'static str, Vec<Category>>;

/// Of cardinals, and of ordinals.
static CATEGORIES_OF: LazyLock<[Table; 2]> = LazyLock::new(|| {
    let mut out = [Table::new(), Table::new()];
    let mut at = 0;
    for line in include_str!("../../data/plurals.txt").lines() {
        if line == "[ordinal]" {
            at = 1;
        }
        let Some((languages, all)) = line.split_once(" = ").filter(|_| !line.starts_with('#'))
        else {
            continue;
        };
        let of = |part: &'static str| {
            let (name, numbers) = part.split_once(": ")?;
            let bare = name.trim_start_matches('~');
            Some(Category {
                index: CATEGORIES.iter().position(|c| *c == bare)?,
                numbers,
                rare: bare != name,
            })
        };
        let all: Vec<Category> = all.split("; ").filter_map(of).collect();
        for l in languages.split(' ') {
            out[at].insert(l, all.clone());
        }
    }
    out
});

fn categories(language: &Language, ordinal: bool) -> &'static [Category] {
    let table = &CATEGORIES_OF[usize::from(ordinal)];
    let found = table
        .get(language.code())
        .or_else(|| table.get(language.base()))
        // nobody knows: as most languages
        .or_else(|| table.get("en"));
    found.map_or(&[], Vec::as_slice)
}

/// The numbers that a form of a unit is for, in a language: `2~4, 22~24, …`. `None` for a form that is not for some
/// category of numbers.
#[must_use]
pub fn numbers(form: u8, language: &Language) -> Option<&'static str> {
    let at = usize::from(form.checked_sub(FIRST)?);
    let mut all = categories(language, at >= CATEGORIES.len()).iter();
    let found = all.find(|c| c.index == at % CATEGORIES.len());
    found
        .filter(|_| at < 2 * CATEGORIES.len())
        .map(|c| c.numbers)
}

/// Whether a form is for one number only, so that its text needs not say it: "one file".
#[must_use]
pub fn is_one_number(form: u8, context: &str, language: &Language) -> bool {
    match numbers(form, language) {
        Some(n) => n.parse::<u64>().is_ok(),
        None => {
            form >= ALWAYS
                && context
                    .rsplit(": ")
                    .next()
                    .is_some_and(|s| s.starts_with('='))
        }
    }
}

/// Whether a unit is one of the forms that were cut here.
#[must_use]
pub fn is_cut(form: Option<u8>) -> bool {
    form.is_some_and(|f| f >= FIRST)
}

/// What a unit's context says of its form: `gender: female, count: few`.
#[must_use]
pub fn name(context: &str) -> &str {
    context.rsplit(" · ").next().unwrap_or_default()
}

/// The form without what it depends on, to compare those of different messages: `female, few`.
#[must_use]
pub fn choices(context: &str) -> String {
    let all = name(context).split(", ");
    let all: Vec<&str> = all.map(|c| c.rsplit(": ").next().unwrap_or(c)).collect();
    all.join(", ")
}

/// The categories that a language needs, cardinal and ordinal.
type Needed = [[bool; 6]; 2];

fn needed(language: &Language) -> Needed {
    [false, true].map(|ordinal| {
        let mut out = [false; 6];
        for c in categories(language, ordinal).iter().filter(|c| !c.rare) {
            out[c.index] = true;
        }
        // a message is not valid without it
        out[5] = true;
        out
    })
}

/// The number of the form of a category.
fn number(index: usize, ordinal: bool) -> u8 {
    FIRST + u8::try_from(index).unwrap_or_default() + if ordinal { 6 } else { 0 }
}

fn key_of(unit: &str, form: &Form) -> String {
    format!("{unit}{OF}{}", form.name())
}

/// The message of a unit, if it is cut.
fn message(unit: &Unit, plain: bool) -> Option<Message> {
    let whole = match unit.parts.as_slice() {
        [] => true,
        [one] => one.source == (0..unit.source.chars().len()),
        _ => false,
    };
    // a tag of the file may be there only once
    let fits =
        whole && unit.form.is_none() && unit.source.tags().is_empty() && !is_header(&unit.key);
    fits.then(|| Message::read(unit.source.chars(), plain))
        .flatten()
}

/// The forms of a translation that the file has: those that it really has.
fn forms_of(target: &Text, plain: bool) -> Vec<Form> {
    let read = Some(target).filter(|t| t.tags().is_empty());
    let read = read.and_then(|t| Message::read(t.chars(), plain));
    let forms = read.map(|m| m.forms()).unwrap_or_default();
    forms.into_iter().filter(|f| f.there).collect()
}

/// The translation of a unit into a language, as the file has it.
fn target_of<'a>(unit: &'a Unit, language: Option<&Language>) -> Option<&'a Text> {
    if !unit.targets.is_empty() {
        let of = |l: &Option<Language>| language.is_none() || l.is_none() || l.as_ref() == language;
        return unit.targets.iter().find(|(l, _)| of(l)).map(|(_, t)| t);
    }
    let part = || unit.parts.first().and_then(|p| p.target.as_ref());
    unit.target.as_ref().or_else(part)
}

/// Whether the apostrophe is a character like others in these texts: in Flutter's files, unless one of them uses it as
/// ICU does.
pub(super) fn are_plain(units: &[Unit], flutter: bool) -> bool {
    let quoted = |t: &Text| ["''", "'{", "'}"].iter().any(|q| t.chars().contains(q));
    flutter && !units.iter().any(|u| quoted(&u.source))
}

/// The place of the switch that counts, and whether it is an ordinal: if there is only one.
fn counts(cases: &Cases) -> Option<(usize, bool)> {
    let mut all = cases
        .switch
        .iter()
        .enumerate()
        .filter_map(|(i, (kind, _))| {
            let ordinal = kind == "ordinal";
            (ordinal || kind == "plural").then_some((i, ordinal))
        });
    all.next().filter(|_| all.next().is_none())
}

/// The case that has "other" where this one has a category of numbers.
pub(super) fn other_of(cases: &Cases, case: &[String]) -> Option<Vec<String>> {
    let (at, _) = counts(cases)?;
    let mut out = case.to_vec();
    CATEGORIES[5].clone_into(out.get_mut(at)?);
    Some(out)
}

/// A form of a unit that the file itself has cut (XLIFF 2.2).
struct Case {
    values: Vec<String>,
    category: Option<(usize, bool)>,
    /// Its place among the unit's parts; `None`: the file does not have it, and it is as that of "other".
    part: Option<usize>,
    like: usize,
}

fn cases_of(cases: &Cases) -> Vec<Case> {
    let count = counts(cases);
    let category = |values: &[String]| {
        let (at, ordinal) = count?;
        let index = CATEGORIES.iter().position(|c| *c == values[at])?;
        Some((index, ordinal))
    };
    let mut out = Vec::new();
    for (i, values) in cases.parts.iter().enumerate() {
        let own = category(values);
        // the ones that are not there stand before "other"
        if let (Some((5, ordinal)), Some((at, _))) = (own, count) {
            for (index, name) in CATEGORIES.iter().enumerate().take(5) {
                let mut new = values.clone();
                (*name).clone_into(&mut new[at]);
                if !cases.parts.contains(&new) {
                    out.push(Case {
                        values: new,
                        category: Some((index, ordinal)),
                        part: None,
                        like: i,
                    });
                }
            }
        }
        out.push(Case {
            values: values.clone(),
            category: own,
            part: Some(i),
            like: i,
        });
    }
    out
}

fn name_of(cases: &Cases, case: &Case) -> String {
    let all = cases.switch.iter().zip(&case.values);
    let all: Vec<String> = all.map(|((_, n), v)| format!("{n}: {v}")).collect();
    all.join(", ")
}

/// The units of a unit that has a part for each form.
fn cut_cases(unit: &Unit, cases: &Cases) -> Vec<Unit> {
    let mut out = Vec::new();
    for case in cases_of(cases) {
        let Some(like) = unit.parts.get(case.like) else {
            continue;
        };
        let source = unit.source.slice(like.source.clone()).renumbered();
        let target = case.part.and_then(|_| like.target.clone());
        let name = name_of(cases, &case);
        let number = case.category.map_or(ALWAYS, |(i, o)| number(i, o));
        out.push(Unit {
            key: format!("{}{OF}{name}", unit.key),
            form: Some(number),
            target: target.map(|t| t.numbered_like(&source)),
            source,
            context: with_name(&unit.context, name),
            whole: true,
            parts: Vec::new(),
            cases: None,
            ..unit.clone()
        });
    }
    out
}

/// The change of a unit that has a part for each form, from those of its forms.
fn joined_cases(unit: &Unit, cases: &Cases, needed: Needed, changes: &Changes) -> Option<Change> {
    let all = cases_of(cases);
    let of = |c: &Case| changes.get(&format!("{}{OF}{}", unit.key, name_of(cases, c)));
    all.iter().find_map(&of)?;
    let there = |c: &Case| {
        let part = unit.parts.get(c.part?)?;
        part.target.clone()
    };
    let text = |c: &Case| match of(c) {
        Some(change) => change.parts.first().cloned().flatten(),
        None => there(c),
    };
    let shown = |c: &Case| c.category.is_none_or(|(i, o)| needed[usize::from(o)][i]);
    let mut parts = vec![None; unit.parts.len()];
    let mut more = Vec::new();
    for c in &all {
        match c.part {
            Some(i) if shown(c) => parts[i] = text(c),
            Some(i) => {
                // no number of this language takes it, but the file has a place for it that should not stay empty
                let other = other_of(cases, &c.values);
                let other = all.iter().find(|o| Some(&o.values) == other.as_ref());
                let own = unit.source.slice(unit.parts[i].source.clone());
                let fits = |t: &Text| {
                    t.tags()
                        .iter()
                        .all(|t| own.tags().iter().any(|o| o.code == t.code))
                };
                parts[i] = text(c).or_else(|| other.and_then(text).filter(fits));
            }
            None if shown(c) => more.extend(text(c).map(|t| (c.values.clone(), t))),
            None => {}
        }
    }
    let all_shown = || all.iter().filter(|c| shown(c));
    Some(Change {
        complete: all_shown().all(|c| of(c).map_or(there(c).is_some(), |c| c.complete)),
        level: all_shown()
            .map(|c| of(c).map_or(0, |c| c.level))
            .min()
            .unwrap_or_default(),
        by: all_shown()
            .find_map(|c| of(c).map(|c| c.by.clone()))
            .unwrap_or_default(),
        parts,
        more,
    })
}

fn with_name(context: &str, name: String) -> String {
    match context {
        "" => name,
        context => format!("{context} · {name}"),
    }
}

/// Cuts the units with forms.
pub(super) fn cut(units: Vec<Unit>, plain: bool) -> Vec<Unit> {
    let mut out = Vec::with_capacity(units.len());
    for unit in units {
        if let Some(cases) = &unit.cases {
            out.extend(cut_cases(&unit, cases));
            continue;
        }
        let Some(message) = message(&unit, plain) else {
            out.push(unit);
            continue;
        };
        let target = target_of(&unit, None).filter(|_| unit.targets.is_empty());
        let target = target.map(|t| forms_of(t, plain));
        let targets: Vec<_> = unit
            .targets
            .iter()
            .map(|(l, t)| (l.clone(), forms_of(t, plain)))
            .collect();
        for form in message.forms() {
            let same = |all: &Vec<Form>| {
                let mut all = all.iter();
                all.find(|f| f.path == form.path).map(|f| f.text.clone())
            };
            let name = form.name();
            let context = with_name(&unit.context, name);
            out.push(Unit {
                key: key_of(&unit.key, &form),
                form: Some(form.category.map_or(ALWAYS, |(i, o)| number(i, o))),
                target: target.as_ref().and_then(same),
                targets: targets
                    .iter()
                    .filter_map(|(l, t)| Some((l.clone(), same(t)?)))
                    .collect(),
                source: form.text,
                context,
                // the file says that it is one segment
                whole: unit.whole || !unit.parts.is_empty(),
                parts: Vec::new(),
                ..unit.clone()
            });
        }
    }
    out
}

/// The categories that a language has in a file: those it needs, and those that the file's translations have.
fn in_file(units: &[Unit], plain: bool, language: &Language) -> Needed {
    let mut out = needed(language);
    for unit in units {
        if let Some(cases) = &unit.cases {
            for c in cases_of(cases) {
                let part = c.part.and_then(|p| unit.parts.get(p));
                if let (Some((i, o)), Some(_)) = (c.category, part.and_then(|p| p.target.as_ref()))
                {
                    out[usize::from(o)][i] = true;
                }
            }
            continue;
        }
        if message(unit, plain).is_none() {
            continue;
        }
        let target = target_of(unit, Some(language)).map(|t| forms_of(t, plain));
        for (index, ordinal) in target.iter().flatten().filter_map(|f| f.category) {
            out[usize::from(ordinal)][index] = true;
        }
    }
    out
}

/// The number that says which forms a language has: as [`SHOWN`] reads it. `gettext` is how many a PO has.
pub(super) fn shown(units: &[Unit], plain: bool, language: &Language, gettext: Option<u8>) -> u32 {
    let mut out = gettext.map_or(ALL_GETTEXT, u32::from);
    let needed = in_file(units, plain, language);
    for (i, on) in needed.iter().flatten().enumerate() {
        out |= u32::from(*on) << (usize::from(FIRST) + i);
    }
    out
}

/// The changes with the forms put together again. `units` are those of the file as it is.
pub(super) fn joined<'a>(
    units: &[Unit],
    plain: bool,
    language: &Language,
    changes: &'a Changes,
) -> Result<Cow<'a, Changes>> {
    if !changes.keys().any(|k| k.contains(OF)) {
        return Ok(Cow::Borrowed(changes));
    }
    let needed = in_file(units, plain, language);
    let mut out: Changes = changes
        .iter()
        .filter(|(k, _)| !k.contains(OF))
        .map(|(k, c)| (k.clone(), c.clone()))
        .collect();
    for unit in units {
        if let Some(cases) = &unit.cases {
            if let Some(change) = joined_cases(unit, cases, needed, changes) {
                out.insert(unit.key.clone(), change);
            }
            continue;
        }
        let Some(message) = message(unit, plain) else {
            continue;
        };
        let forms = message.forms();
        let of = |f: &Form| changes.get(&key_of(&unit.key, f));
        if !forms.iter().any(|f| of(f).is_some()) {
            continue;
        }
        let there = target_of(unit, Some(language)).map(|t| forms_of(t, plain));
        let there = there.unwrap_or_default();
        // the translation of a form as it is now
        let own = |f: &Form| -> Option<Text> {
            match of(f) {
                Some(change) => change.parts.first().cloned().flatten(),
                None => {
                    let mut there = there.iter();
                    there.find(|t| t.path == f.path).map(|t| t.text.clone())
                }
            }
        };
        let find = |path: &[Choice]| forms.iter().find(|f| f.path == path);
        let new = |path: &[Choice]| -> Option<(Text, bool)> {
            let form = find(path)?;
            if let Some(text) = own(form) {
                return Some((text, true));
            }
            if form.there {
                return None;
            }
            // not translated: what every other number gets is better than the source
            let mut path = path.to_vec();
            for c in &mut path {
                if CATEGORIES.contains(&c.selector.as_str()) {
                    let other = CATEGORIES[5];
                    other.clone_into(&mut c.selector);
                }
            }
            find(&path).and_then(own).map(|text| (text, false))
        };
        let written = message.with(needed, &new);
        check(&written, plain, &forms, needed, &new, unit)?;
        let is_needed = |f: &&Form| f.category.is_none_or(|(i, o)| needed[usize::from(o)][i]);
        let shown: Vec<&Form> = forms
            .iter()
            .filter(is_needed)
            .filter(|f| !f.text.is_blank())
            .collect();
        let done = |f: &&Form| match of(f) {
            Some(change) => change.complete,
            None => !unit.fuzzy && there.iter().any(|t| t.path == f.path),
        };
        let levels = shown.iter().map(|f| of(f).map_or(0, |c| c.level));
        let first = shown.iter().find_map(|f| of(f));
        out.insert(
            unit.key.clone(),
            Change {
                parts: vec![Some(Text::from(written.as_str()))],
                complete: shown.iter().all(done),
                level: levels.min().unwrap_or_default(),
                by: first.map(|c| c.by.clone()).unwrap_or_default(),
                more: Vec::new(),
            },
        );
    }
    Ok(Cow::Owned(out))
}

/// Reads what was put together once more: each form has to be there with its text. A file that another program cannot
/// read is worse than one that is not written.
fn check(
    written: &str,
    plain: bool,
    forms: &[Form],
    needed: Needed,
    new: super::icu::New<'_>,
    unit: &Unit,
) -> Result<()> {
    let again = Message::read(written, plain)
        .map(|m| m.forms())
        .unwrap_or_default();
    let right = |f: &Form| {
        let text = new(&f.path);
        if !f.there && !text.as_ref().is_some_and(|(_, own)| *own) {
            return true;
        }
        let wanted = text.map_or_else(|| f.text.written(), |(t, _)| t.written());
        let mut again = again.iter();
        again.any(|a| a.there && a.path == f.path && a.text.written() == wanted)
    };
    let is_needed = |f: &&Form| f.category.is_none_or(|(i, o)| needed[usize::from(o)][i]);
    match forms.iter().filter(is_needed).find(|f| !right(f)) {
        None => Ok(()),
        Some(f) => {
            let name = if unit.id.is_empty() {
                &unit.key
            } else {
                &unit.id
            };
            Err(Error::new("forms.not_written", &[name, &f.name()]))
        }
    }
}
