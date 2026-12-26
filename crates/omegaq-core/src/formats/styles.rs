// SPDX-License-Identifier: GPL-3.0-or-later
//! What the styles of a Word document and of the cells of a workbook do to the look of the text.

use std::collections::HashMap;

use super::{
    runs::{Dialect, seen, set_of},
    tree::Tree,
};
use crate::face::Face;

/// What a style says, with those it is based on.
#[derive(Debug, Clone, Default)]
struct Style {
    based_on: Option<String>,
    /// What it says is on, and what it says is off.
    on: Face,
    off: Face,
    /// It does something else that people see: a colour, a size.
    more: bool,
}

/// The styles of a Word document.
#[derive(Debug, Default)]
pub(super) struct Styles {
    all: HashMap<String, Style>,
    /// That of a paragraph that says none.
    paragraph: Option<String>,
}

impl Styles {
    pub fn read(tree: &Tree<'_>) -> Self {
        let mut out = Self::default();
        for id in tree.all("w:style") {
            let Some(name) = tree.attribute(id, "w:styleId") else {
                continue;
            };
            let based_on = tree
                .child(id, "w:basedOn")
                .and_then(|b| tree.attribute(b, "w:val"));
            let mut style = Style {
                based_on,
                ..Style::default()
            };
            if let Some(look) = tree.child(id, "w:rPr") {
                (style.on, style.off) = set_of(tree, look, Dialect::Word, false);
                style.more = !seen(tree, look, Dialect::Word).is_empty();
            }
            let default = tree.attribute(id, "w:default");
            if matches!(default.as_deref(), Some("1" | "true" | "on"))
                && tree.attribute(id, "w:type").as_deref() == Some("paragraph")
            {
                out.paragraph = Some(name.clone());
            }
            out.all.insert(name, style);
        }
        out
    }

    /// The look of a style, and whether it does more than that.
    pub fn of(&self, name: &str) -> (Face, bool) {
        let mut chain = Vec::new();
        let mut next = Some(name);
        // one that is based on itself ends too
        while let Some(style) = next
            .and_then(|n| self.all.get(n))
            .filter(|_| chain.len() < 20)
        {
            chain.push(style);
            next = style.based_on.as_deref();
        }
        let more = chain.iter().any(|s| s.more) || chain.is_empty();
        let face = chain
            .iter()
            .rev()
            .fold(Face::PLAIN, |face, s| face.and(s.on).without(s.off));
        (face, more)
    }

    /// The look of the text of a paragraph.
    pub fn of_paragraph(&self, tree: &Tree<'_>, paragraph: usize) -> Face {
        let said = tree
            .child(paragraph, "w:pPr")
            .and_then(|p| tree.child(p, "w:pStyle"))
            .and_then(|s| tree.attribute(s, "w:val"));
        let name = said.or_else(|| self.paragraph.clone());
        name.map(|n| self.of(&n).0).unwrap_or_default()
    }

    /// The look of a run with a style of its own, in a paragraph that looks like this. Bold in bold is not bold: that is
    /// how Word does it.
    pub fn in_run(&self, name: &str, paragraph: Face) -> (Face, bool) {
        let (own, more) = self.of(name);
        let both = own
            .without(own.without(paragraph))
            .without(Face::UNDERLINED);
        (paragraph.and(own).without(both), more)
    }
}

/// The looks of the cells of a workbook, by the number that a cell gives in `s`.
pub(super) fn of_cells(tree: &Tree<'_>) -> Vec<Face> {
    let children = |name: &str| -> Vec<usize> {
        let of = tree.all(name).into_iter().next();
        of.map(|id| tree.node(id).children.clone())
            .unwrap_or_default()
    };
    let fonts: Vec<Face> = children("fonts")
        .into_iter()
        .filter(|&f| tree.node(f).name == "font")
        .map(|f| set_of(tree, f, Dialect::Sheet, false).0)
        .collect();
    children("cellXfs")
        .into_iter()
        .filter(|&x| tree.node(x).name == "xf")
        .map(|x| {
            let font = tree.attribute(x, "fontId").and_then(|f| f.parse().ok());
            let font = font.and_then(|f: usize| fonts.get(f));
            font.copied().unwrap_or_default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_of_a_document() {
        let xml = "<w:styles><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"/>\
                   <w:style w:type=\"paragraph\" w:styleId=\"H\"><w:basedOn w:val=\"Normal\"/><w:rPr><w:b/><w:i/>\
                   <w:sz w:val=\"30\"/></w:rPr></w:style><w:style w:type=\"paragraph\" w:styleId=\"H2\">\
                   <w:basedOn w:val=\"H\"/><w:rPr><w:i w:val=\"0\"/></w:rPr></w:style><w:style w:type=\"character\" \
                   w:styleId=\"Strong\"><w:rPr><w:b/></w:rPr></w:style><w:style w:type=\"character\" w:styleId=\"Loop\">\
                   <w:basedOn w:val=\"Loop\"/><w:rPr><w:color w:val=\"FF0000\"/></w:rPr></w:style></w:styles>";
        let tree = Tree::new(xml).unwrap();
        let s = Styles::read(&tree);
        assert_eq!(s.of("H"), (Face::BOLD.and(Face::ITALIC), true));
        assert_eq!(s.of("H2"), (Face::BOLD, true));
        assert_eq!(s.of("Strong"), (Face::BOLD, false));
        assert_eq!(s.of("Loop"), (Face::PLAIN, true));
        assert_eq!(s.in_run("Strong", Face::PLAIN), (Face::BOLD, false));
        assert_eq!(s.in_run("Strong", Face::BOLD), (Face::PLAIN, false));
        let p = Tree::new("<w:p><w:pPr><w:pStyle w:val=\"H2\"/></w:pPr></w:p>").unwrap();
        assert_eq!(s.of_paragraph(&p, 1), Face::BOLD);
    }

    #[test]
    fn looks_of_cells() {
        let xml = "<styleSheet><fonts count=\"2\"><font><sz val=\"11\"/></font><font><b/><u/></font></fonts>\
                   <cellStyleXfs><xf fontId=\"1\"/></cellStyleXfs><cellXfs><xf fontId=\"0\"/><xf fontId=\"1\"/>\
                   <xf fontId=\"9\"/></cellXfs></styleSheet>";
        let looks = of_cells(&Tree::new(xml).unwrap());
        assert_eq!(
            looks,
            [Face::PLAIN, Face::BOLD.and(Face::UNDERLINED), Face::PLAIN]
        );
    }
}
