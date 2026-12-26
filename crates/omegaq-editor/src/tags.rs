// SPDX-License-Identifier: GPL-3.0-or-later
//! The tags as blocks in the toolkit's text box, and their short names. [`crate::faces`] puts a text in the box.

use gpui_kit::{SharedString, component::input::InlineToken};
use omegaq_core::{Language, Tag, TagKind, Text};

/// The name of the blocks that are no tags: tab characters.
pub const TAB: &str = "tab";

/// The name on a tag's block: its number, with an arrow to what it holds, or its whole code. What must stay as it is
/// (`%s`) is always itself.
pub fn label(tag: &Tag, short: bool) -> String {
    let n = tag.number;
    match tag.kind {
        TagKind::Literal | TagKind::Marked if tag.is_break() => "\\n".to_owned(),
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
        None => language.is_rtl(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
