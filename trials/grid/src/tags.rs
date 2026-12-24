// SPDX-License-Identifier: GPL-3.0-or-later
//! Tags in a text: where they are, the short name each one gets, and the text as it is shown.

use std::{ops::Range, sync::LazyLock};

use gpui_kit::{
    SharedString,
    component::input::{InlineToken, InputContent},
};
use regex::Regex;

/// Tags and placeholders: `<b>`, `{0}`, `{{name}}`, `${name}`, `%s`, `%1$@`, `[player]`, `\n`.
static TAG: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"</?[A-Za-z][^<>]{0,120}>|\$?\{\{?[\w.$-]{0,40}\}?\}|%(?:\d+\$)?(?:\.\d+)?l{0,2}[sdiufx@]\b|%(?:\d+\$)?@|\[/?[a-z_]{2,20}\]|\\n",
    )
    .ok()
});

pub fn find(text: &str) -> Vec<Range<usize>> {
    TAG.as_ref()
        .map(|r| r.find_iter(text).map(|m| m.range()).collect())
        .unwrap_or_default()
}

/// The source's tags with their short names: 1, 2, 3...; an opening tag and its closing one share a number.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Names(Vec<(String, String)>);

impl Names {
    pub fn of(source: &str) -> Self {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut open: Vec<(String, usize)> = Vec::new();
        let mut n = 0;
        for r in find(source) {
            let tag = &source[r];
            let word: String = tag
                .trim_start_matches(['<', '[', '/'])
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let closing = tag.starts_with("</") || tag.starts_with("[/");
            let paired = (tag.starts_with('<') && !tag.ends_with("/>")) || tag.starts_with('[');
            let name = if closing {
                match open.iter().rposition(|(w, _)| *w == word) {
                    Some(at) => format!("◂{}", open.remove(at).1),
                    None => {
                        n += 1;
                        format!("◂{n}")
                    }
                }
            } else {
                n += 1;
                let closes = if tag.starts_with('[') {
                    source.contains(&format!("[/{word}]"))
                } else {
                    source.contains(&format!("</{word}>"))
                };
                if paired && closes {
                    open.push((word, n));
                    format!("{n}▸")
                } else {
                    n.to_string()
                }
            };
            out.push((tag.to_string(), name));
        }
        Self(out)
    }

    /// The name of the `nth` occurrence of a tag; a tag the source has not is shown whole.
    fn name(&self, tag: &str, nth: usize) -> Option<&str> {
        let mut same = self.0.iter().filter(|(t, _)| t == tag);
        same.clone()
            .nth(nth)
            .or_else(|| same.next_back())
            .map(|(_, n)| n.as_str())
    }

    /// The source's tags that a translation lacks, in order: (tag, name).
    pub fn missing(&self, target: &str) -> Vec<(String, String)> {
        let mut have: Vec<&str> = find(target).into_iter().map(|r| &target[r]).collect();
        self.0
            .iter()
            .filter(|(t, _)| match have.iter().position(|h| h == t) {
                Some(at) => {
                    have.swap_remove(at);
                    false
                }
                None => true,
            })
            .cloned()
            .collect()
    }
}

fn labels(text: &str, names: &Names, short: bool) -> Vec<(Range<usize>, String)> {
    let mut seen: Vec<&str> = Vec::new();
    find(text)
        .into_iter()
        .map(|r| {
            let tag = &text[r.clone()];
            let nth = seen.iter().filter(|t| **t == tag).count();
            seen.push(tag);
            let label = match names.name(tag, nth) {
                Some(n) if short => n.to_string(),
                _ => tag.to_string(),
            };
            (r, label)
        })
        .collect()
}

/// The text with its tags as blocks, for the text box.
pub fn content(text: &str, names: &Names, short: bool) -> InputContent {
    let mut c = InputContent::new(text);
    for (r, label) in labels(text, names, short) {
        let token = InlineToken::new(text[r.clone()].to_string(), text[r.clone()].to_string())
            .with_label(label);
        // a tag the box cannot take as a block stays as text
        if let Ok(with) = c.clone().with_token(r, token) {
            c = with;
        }
    }
    c
}

/// A short name as it stands in the text: between right-to-left words an opening tag is on the right of what it
/// holds, so its arrow turns, as a bracket does.
pub fn facing(name: &str, rtl: bool) -> SharedString {
    let name = name.trim();
    if !rtl {
        return name.to_string().into();
    }
    if let Some(n) = name.strip_suffix('▸') {
        format!("◂{n}").into()
    } else if let Some(n) = name.strip_prefix('◂') {
        format!("{n}▸").into()
    } else {
        name.to_string().into()
    }
}

/// Whether a text runs from right to left: its first letter with a direction decides.
pub fn right_to_left(text: &str) -> bool {
    let mut rest = text;
    let mut plain = String::new();
    // letters inside tags do not count
    for r in find(text) {
        let from = text.len() - rest.len();
        plain.push_str(&text[from..r.start]);
        rest = &text[r.end..];
    }
    plain.push_str(rest);
    plain
        .chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(|c| matches!(c as u32, 0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(t: &str) -> Vec<&str> {
        find(t).into_iter().map(|r| &t[r]).collect()
    }

    #[test]
    fn finds_tags_and_leaves_text_alone() {
        assert_eq!(
            found("<b>Hi</b> {0}, {{name}} ${x} %1$@ %s [player]\\n"),
            [
                "<b>", "</b>", "{0}", "{{name}}", "${x}", "%1$@", "%s", "[player]", "\\n"
            ]
        );
        assert_eq!(found("100% discount, 3 < 4 > 2, [A note]"), [""; 0]);
    }

    #[test]
    fn a_pair_shares_its_number() {
        let n = Names::of("Press <b>{0}</b> or <br/>");
        let names: Vec<_> = n.0.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(names, ["1▸", "2", "◂1", "3"]);
    }

    #[test]
    fn missing_counts_each_tag() {
        let n = Names::of("{0} {0} <b>x</b>");
        let m: Vec<_> = n.missing("{0} <b>x").into_iter().map(|(t, _)| t).collect();
        assert_eq!(m, ["{0}", "</b>"]);
    }

    #[test]
    fn arrows_face_what_the_tag_holds() {
        assert_eq!(facing("1▸", false), "1▸");
        assert_eq!(facing("1▸", true), "◂1");
        assert_eq!(facing("◂1", true), "1▸");
        assert_eq!(facing("2", true), "2");
        assert_eq!(facing("<b>", true), "<b>");
    }

    #[test]
    fn direction() {
        assert!(right_to_left("<b>שלום</b> world"));
        assert!(right_to_left("مرحبا {0}"));
        assert!(!right_to_left("Hello مرحبا"));
        assert!(!right_to_left("{0} 12"));
    }
}
