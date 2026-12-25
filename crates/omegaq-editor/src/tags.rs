// SPDX-License-Identifier: GPL-3.0-or-later
//! Texts of the core in the toolkit's text box: the tags as blocks, their short names, and back.

use gpui_kit::{
    SharedString,
    component::input::{InlineToken, InputContent},
};
use omegaq_core::{Language, Tag, TagKind, Text, text::Piece};

/// The name of the blocks that are no tags: tab characters.
pub const TAB: &str = "tab";

/// The name on a tag's block: its number, with an arrow to what it holds, or its whole code. What must stay as it is
/// (`%s`) is always itself.
pub fn label(tag: &Tag, short: bool) -> String {
    let n = tag.number;
    match tag.kind {
        TagKind::Literal | TagKind::Marked => tag.code.clone(),
        _ if !short => tag.code.clone(),
        TagKind::Open | TagKind::Begin => format!("{n}▸"),
        TagKind::Close | TagKind::End => format!("◂{n}"),
        TagKind::Alone => n.to_string(),
    }
}

/// How a tag is written in the text box, under its block: `<g1>`.
pub fn name(tag: &Tag) -> String {
    let mut one = Text::default();
    one.push_numbered(tag.kind, &tag.code, tag.number);
    one.spelled()
}

pub fn token(tag: &Tag, short: bool) -> InlineToken {
    let name = name(tag);
    InlineToken::new(name.clone(), name).with_label(label(tag, short))
}

/// A text for the box, its tags as blocks.
pub fn content(text: &Text, short: bool) -> InputContent {
    let mut c = InputContent::new(text.spelled());
    let mut at = 0;
    for piece in text.pieces() {
        match piece {
            Piece::Chars(s) => {
                // a tab is drawn as a sign, or nobody would see it
                for (i, _) in s.match_indices('\t') {
                    let sign = InlineToken::new(TAB, "\t").with_label("⇥");
                    if let Ok(with) = c.clone().with_token(at + i..at + i + 1, sign) {
                        c = with;
                    }
                }
                at += s.len();
            }
            Piece::Tag(tag) => {
                let len = name(tag).len();
                // one that the box cannot take as a block stays as text
                if let Ok(with) = c.clone().with_token(at..at + len, token(tag, short)) {
                    c = with;
                }
                at += len;
            }
        }
    }
    c
}

/// What is in the box. Tags are known by their names, whether they came as blocks, typed or pasted.
pub fn read(value: &str, source: &Text, before: Option<&Text>) -> Text {
    let mut known = source.clone();
    if let Some(before) = before {
        known.push_text(before);
    }
    Text::from_spelled(value, &known)
}

/// A name as it stands in the text: between right-to-left words an opening tag is on the right of what it holds, so
/// its arrow turns, as a bracket does.
pub fn facing(name: &str, rtl: bool) -> SharedString {
    let name = name.trim();
    if rtl {
        if let Some(n) = name.strip_suffix('▸') {
            return format!("◂{n}").into();
        }
        if let Some(n) = name.strip_prefix('◂') {
            return format!("{n}▸").into();
        }
    }
    name.to_owned().into()
}

/// Whether a text runs from right to left: its first letter decides; when it has none, its language.
pub fn right_to_left(text: &Text, language: &Language) -> bool {
    let first = text.chars().chars().find(|c| c.is_alphabetic());
    match first {
        Some(c) => matches!(c as u32, 0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF),
        None => matches!(
            language.base(),
            "ar" | "he" | "fa" | "ur" | "yi" | "ps" | "sd" | "ug" | "dv" | "ckb"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Text {
        let mut t = Text::from("Press ");
        t.push_numbered(TagKind::Open, "<b>", 1);
        t.push_str("Start");
        t.push_numbered(TagKind::Close, "</b>", 1);
        t.push_str(" ");
        t.push_tag(TagKind::Alone, "<br/>");
        t.push_tag(TagKind::Literal, "%s");
        t
    }

    #[test]
    fn into_the_box_and_back() {
        let t = sample();
        let c = content(&t, true);
        let labels: Vec<_> = c
            .tokens()
            .iter()
            .map(|t| t.token().label().to_string())
            .collect();
        assert_eq!(labels, ["1▸", "◂1", "2", "%s"]);
        assert_eq!(read(c.text(), &t, None), t);
        let whole = content(&t, false);
        assert_eq!(whole.tokens()[0].token().label().as_ref(), "<b>");
        assert_eq!(whole.text(), c.text());
        let tab = content(&"a\tb".into(), true);
        assert_eq!(tab.tokens().len(), 1);
        assert_eq!(read(tab.text(), &t, None), "a\tb".into());
    }

    #[test]
    fn a_tag_the_source_has_not_is_still_a_tag() {
        let mut old = Text::from("x");
        old.push_numbered(TagKind::Alone, "<hr/>", 9);
        let t = read("x<x9/>%s", &sample(), Some(&old));
        assert_eq!(t.tags().len(), 2);
        assert_eq!(read("x<x9/>", &sample(), None).tags().len(), 0);
    }

    #[test]
    fn arrows_and_direction() {
        assert_eq!(facing("1▸", false), "1▸");
        assert_eq!(facing("1▸", true), "◂1");
        assert_eq!(facing("◂1", true), "1▸");
        assert_eq!(facing("<b>", true), "<b>");
        let (es, he) = ("es".parse().unwrap(), "he".parse().unwrap());
        assert!(right_to_left(&"שלום world".into(), &es));
        assert!(!right_to_left(&"world שלום".into(), &he));
        assert!(right_to_left(&"12".into(), &he) && !right_to_left(&"12".into(), &es));
    }
}
