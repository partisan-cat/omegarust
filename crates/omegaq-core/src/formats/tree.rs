// SPDX-License-Identifier: GPL-3.0-or-later
//! An XML file as a tree in which everything knows its place in the file.

use std::ops::Range;

use super::xml::{Token, Tokens, value};
use crate::Result;

/// An element, or characters if it has no name.
#[derive(Debug, Default)]
pub(crate) struct Node<'a> {
    pub name: &'a str,
    /// All of it.
    pub place: Range<usize>,
    /// Its opening tag.
    pub open: Range<usize>,
    /// What is between its tags.
    pub inner: Range<usize>,
    pub children: Vec<usize>,
    pub parent: usize,
}

/// The nodes, in the order of the file; the first one is the file itself.
pub(crate) struct Tree<'a> {
    pub text: &'a str,
    pub nodes: Vec<Node<'a>>,
}

impl<'a> Tree<'a> {
    pub fn new(text: &'a str) -> Result<Self> {
        let mut nodes = vec![Node {
            inner: 0..text.len(),
            place: 0..text.len(),
            ..Node::default()
        }];
        let mut tokens = Tokens::new(text);
        let mut at = 0;
        while let Some((token, place)) = tokens.next()? {
            let node = match token {
                Token::Start { name, empty, .. } => Node {
                    name,
                    open: place.clone(),
                    inner: place.end..place.end,
                    place: place.clone(),
                    parent: if empty { at } else { usize::MAX },
                    children: Vec::new(),
                },
                Token::End { .. } => {
                    nodes[at].inner.end = place.start;
                    nodes[at].place.end = place.end;
                    at = nodes[at].parent;
                    continue;
                }
                Token::Text { .. } => Node {
                    place,
                    parent: at,
                    ..Node::default()
                },
                _ => continue,
            };
            let goes_in = node.parent == usize::MAX;
            let id = nodes.len();
            nodes.push(Node { parent: at, ..node });
            nodes[at].children.push(id);
            if goes_in {
                at = id;
            }
        }
        Ok(Self { text, nodes })
    }

    pub fn node(&self, id: usize) -> &Node<'a> {
        &self.nodes[id]
    }

    pub fn raw(&self, range: Range<usize>) -> &'a str {
        &self.text[range]
    }

    /// An attribute of an element.
    pub fn attribute(&self, id: usize, name: &str) -> Option<String> {
        value(self.raw(self.node(id).open.clone()), name)
    }

    /// The first child of that name.
    pub fn child(&self, id: usize, name: &str) -> Option<usize> {
        self.node(id)
            .children
            .iter()
            .copied()
            .find(|&c| self.node(c).name == name)
    }

    /// The elements of that name, wherever they are in another one.
    pub fn all(&self, name: &str) -> Vec<usize> {
        (1..self.nodes.len())
            .filter(|&i| self.nodes[i].name == name)
            .collect()
    }

    pub fn is_inside(&self, mut id: usize, name: &str) -> bool {
        while id != 0 {
            id = self.node(id).parent;
            if self.node(id).name == name {
                return true;
            }
        }
        false
    }

    /// All characters in an element.
    pub fn characters(&self, id: usize) -> String {
        let mut out = String::new();
        let mut tokens = Tokens::new(self.raw(self.node(id).inner.clone()));
        while let Ok(Some((token, _))) = tokens.next() {
            if let Token::Text { text, .. } = token {
                out.push_str(&text);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_in_a_tree() {
        let t = Tree::new("<?xml?><a><b x='1'>t&amp;u<c/></b>z</a>").unwrap();
        let b = t.all("b")[0];
        assert_eq!(t.raw(t.node(b).place.clone()), "<b x='1'>t&amp;u<c/></b>");
        assert_eq!(t.raw(t.node(b).inner.clone()), "t&amp;u<c/>");
        assert_eq!(t.attribute(b, "x").as_deref(), Some("1"));
        assert_eq!(t.characters(b), "t&u");
        let c = t.child(b, "c").unwrap();
        assert!(t.is_inside(c, "a") && !t.is_inside(b, "b"));
        assert_eq!(t.characters(t.all("a")[0]), "t&uz");
    }
}
