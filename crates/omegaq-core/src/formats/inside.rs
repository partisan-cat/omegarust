// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing the inside of a tag in a translation: the address of a link, `%s` into `%1$s`. Only where the file takes it
//! as it is, and only so that the file stays whole.

use super::{Format, xml::tag_name};
use crate::{Error, Result, Tag, TagKind};

impl Format {
    /// Whether the inside of a tag may be another one in the translation. In Office documents a tag only stands for
    /// something of the file, and the tags of translation files belong to the program that made them.
    #[must_use]
    pub fn can_change(self, tag: &Tag) -> bool {
        match tag.kind {
            TagKind::Marked => true,
            // a reference like "&nbsp;" is the file's own
            TagKind::Literal => !tag.code.starts_with('&'),
            TagKind::Open | TagKind::Alone | TagKind::Begin => {
                matches!(self, Self::Html | Self::Android) && !tag.code.starts_with("<!")
            }
            TagKind::Close | TagKind::End => false,
        }
    }

    /// Checks what somebody wants instead of a tag's code. Gives it as it goes in the file.
    ///
    /// # Errors
    /// When the tag cannot be changed, or this would break the file.
    pub fn changed_tag(self, old: &Tag, new: &str) -> Result<String> {
        if !self.can_change(old) {
            return Err(Error::new("tag.fixed", &[&old.code]));
        }
        let new = new.trim();
        if new.is_empty() || new.contains(['\n', '\r', crate::text::PLACE]) {
            return Err(Error::new("tag.empty", &[]));
        }
        if !old.kind.is_text() {
            is_like(&old.code, new, self != Self::Html)?;
        }
        Ok(new.to_owned())
    }
}

/// Whether one tag can stand where another does: the same element, whole, with attributes that are written right.
/// `strict`: as XML wants it.
pub(super) fn is_like(old: &str, new: &str, strict: bool) -> Result<()> {
    let same_name = if strict {
        tag_name(old) == tag_name(new)
    } else {
        tag_name(old).eq_ignore_ascii_case(tag_name(new))
    };
    let whole = |s: &str| s.starts_with('<') && s.ends_with('>') && !s.starts_with("</");
    if !whole(old) || !whole(new) || !same_name || old.ends_with("/>") != new.ends_with("/>") {
        return Err(Error::new("tag.other", &[&old]));
    }
    let end = new.len() - if new.ends_with("/>") { 2 } else { 1 };
    let mut rest = &new[1 + tag_name(new).len()..end];
    let wrong = || Error::new("tag.attributes", &[]);
    let mut names: Vec<&str> = Vec::new();
    loop {
        let spaces = rest.len() - rest.trim_start().len();
        rest = rest.trim_start();
        if rest.is_empty() {
            return Ok(());
        }
        let bad = |c: char| c.is_whitespace() || "=\"'<>/`".contains(c);
        let name = &rest[..rest.find(bad).unwrap_or(rest.len())];
        if spaces == 0 || name.is_empty() || names.contains(&name) {
            return Err(wrong());
        }
        names.push(name);
        rest = &rest[name.len()..];
        let Some(value) = rest.trim_start().strip_prefix('=') else {
            if strict {
                return Err(wrong());
            }
            continue;
        };
        let value = value.trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
        let (inside, after) = if let Some(quote) = quote {
            value[1..].split_once(quote).ok_or_else(wrong)?
        } else {
            let end = value.find(char::is_whitespace).unwrap_or(value.len());
            if strict || end == 0 || value[..end].contains(bad_bare) {
                return Err(wrong());
            }
            value.split_at(end)
        };
        if inside.contains('<') || (strict && !references_are_whole(inside)) {
            return Err(wrong());
        }
        rest = after;
    }
}

fn bad_bare(c: char) -> bool {
    "\"'<>=`".contains(c)
}

/// Whether each `&` starts a reference: `&amp;`, `&#160;`.
fn references_are_whole(s: &str) -> bool {
    s.split('&').skip(1).all(|part| {
        let name = part.split(';').next().unwrap_or_default();
        let known = matches!(name, "amp" | "lt" | "gt" | "quot" | "apos");
        let number = name.strip_prefix('#').is_some_and(|n| {
            n.parse::<u32>().is_ok()
                || (n.strip_prefix('x')).is_some_and(|h| u32::from_str_radix(h, 16).is_ok())
        });
        part.contains(';') && (known || number)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_leaves_the_file_whole() {
        let old = "<a href=\"/en/\" class=x>";
        let html = |new| is_like(old, new, false).is_ok();
        for good in [
            "<a href=\"/es/\" class=x>",
            "<A href='/es/?a=1&b=2'>",
            "<a href=/es/ hidden>",
            "<a>",
            "<a title=\"a > b\">",
        ] {
            assert!(html(good), "{good}");
        }
        for bad in [
            "<b href=\"/es/\">",
            "<a href=\"/es/>",
            "<a href=\"/es/\"class=x>",
            "<a href=\"/es/\"><b>",
            "<a href=\"/es/\"/>",
            "a href=\"/es/\"",
            "</a>",
            "<a href=\"<\">",
            "<a x=1 x=2>",
            "<a =1>",
            "<a x=>",
        ] {
            assert!(!html(bad), "{bad}");
        }
        let xml = |new| is_like("<a href=\"x\"/>", new, true).is_ok();
        assert!(xml("<a href=\"x&amp;y&#160;\" b = 'c' />"));
        for bad in ["<a href=x/>", "<a href=\"x&y\"/>", "<a hidden/>", "<A/>"] {
            assert!(!xml(bad), "{bad}");
        }
    }

    #[test]
    fn which_tags_can_be_changed() {
        let tag = |kind, code: &str| Tag {
            kind,
            code: code.into(),
            number: 1,
        };
        let link = tag(TagKind::Open, "<a href=\"/en\">");
        assert!(Format::Html.can_change(&link) && !Format::Word.can_change(&link));
        assert!(!Format::Xliff.can_change(&link));
        assert!(!Format::Html.can_change(&tag(TagKind::Close, "</a>")));
        assert!(!Format::Xliff.can_change(&tag(TagKind::Literal, "&nbsp;")));
        let place = tag(TagKind::Literal, "%s");
        assert_eq!(Format::Po.changed_tag(&place, " %1$s ").unwrap(), "%1$s");
        assert_eq!(
            Format::Po.changed_tag(&place, " ").unwrap_err().key,
            "tag.empty"
        );
        let fixed = Format::Word.changed_tag(&link, "<a href=\"/es\">");
        assert_eq!(fixed.unwrap_err().key, "tag.fixed");
    }
}
