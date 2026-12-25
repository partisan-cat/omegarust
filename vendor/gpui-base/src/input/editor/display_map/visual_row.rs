//! OmegaQ: one visual row of text as the cells a reader sees, from left to right.
//!
//! In a row that mixes directions one offset can be drawn in two places: after the character before
//! it, or before the character after it. Which one is the caret's *affinity* (`true`: after the
//! character before it), the same flag that tells the end of a wrapped row from the start of the
//! next. With it, Left and Right can always go to the next place on that side.
use gpui::{LineLayout, Pixels, px};
use std::ops::Range;
use unicode_bidi::Level;
use unicode_segmentation::UnicodeSegmentation as _;

/// What the caret steps over in one go: a character as read, or a token.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cell {
    pub(crate) range: Range<usize>,
    pub(crate) left: Pixels,
    pub(crate) right: Pixels,
    pub(crate) rtl: bool,
}

/// The cells of a shaped text that starts at byte `start` of its row and at `x`.
pub(crate) fn text_cells(
    layout: &LineLayout,
    text: &str,
    start: usize,
    x: Pixels,
    rtl: impl Fn(usize) -> bool,
    cells: &mut Vec<Cell>,
) {
    let mut glyphs: Vec<(Pixels, usize)> = layout
        .runs
        .iter()
        .flat_map(|run| run.glyphs.iter())
        .map(|glyph| (glyph.position.x, glyph.index))
        .collect();
    glyphs.sort_by(|a, b| a.0.cmp(&b.0));
    // (source index, left, right) of each glyph, in the order of the source
    let mut edges: Vec<(usize, Pixels, Pixels)> = glyphs
        .iter()
        .enumerate()
        .map(|(ix, &(left, index))| {
            let right = glyphs[ix..]
                .iter()
                .map(|glyph| glyph.0)
                .find(|next| *next > left)
                .unwrap_or(layout.width.max(left));
            (index, left, right)
        })
        .collect();
    edges.sort_by_key(|edge| edge.0);

    let first = cells.len();
    // how many characters share the last glyph (a ligature)
    let mut shared = 1;
    let mut at = 0;
    // where the invisible characters before the first cell start
    let mut skipped = None;
    for (ix, character) in text.grapheme_indices(true) {
        let end = ix + character.len();
        let mut span: Option<(Pixels, Pixels)> = None;
        while let Some(&(index, left, right)) = edges.get(at)
            && index < end
        {
            span = Some(span.map_or((left, right), |(l, r)| (l.min(left), r.max(right))));
            at += 1;
        }
        if character.chars().all(is_invisible) {
            // nothing to see: it goes with its neighbour
            match cells[first..].last_mut() {
                Some(last) => last.range.end = start + end,
                None => skipped = skipped.or(Some(start + ix)),
            }
            continue;
        }
        let range = skipped.take().unwrap_or(start + ix)..start + end;
        match span {
            Some((left, right)) if right > left => {
                shared = 1;
                cells.push(Cell {
                    range,
                    left: x + left,
                    right: x + right,
                    rtl: rtl(ix),
                });
            }
            // a character without a glyph of its own is a part of the one before it
            _ if cells.len() > first => {
                shared += 1;
                let whole = &cells[cells.len() + 1 - shared..];
                let left = whole.iter().map(|c| c.left).fold(whole[0].left, |a, b| a.min(b));
                let right = whole.iter().map(|c| c.right).fold(whole[0].right, |a, b| a.max(b));
                let rtl = whole[0].rtl;
                cells.push(Cell {
                    range,
                    left,
                    right,
                    rtl,
                });
                let part = (right - left) / shared as f32;
                let from = cells.len() - shared;
                for (n, cell) in cells[from..].iter_mut().enumerate() {
                    let n = if rtl { shared - 1 - n } else { n };
                    cell.left = left + part * n as f32;
                    cell.right = cell.left + part;
                }
            }
            _ => skipped = Some(range.start),
        }
    }
}

fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// The direction of each byte of a text without tokens.
pub(crate) fn levels(text: &str) -> Vec<Level> {
    unicode_bidi::BidiInfo::new(text, None).levels
}

#[derive(Clone, Debug)]
pub(crate) struct VisualRow {
    /// From left to right, side by side.
    cells: Vec<Cell>,
}

impl VisualRow {
    /// `None` when the cells do not lie as their directions say (a text system that does not
    /// reorder): then only the order of the source can be trusted.
    pub(crate) fn new(mut cells: Vec<Cell>) -> Option<Self> {
        cells.sort_by(|a, b| a.left.cmp(&b.left));
        let in_order = cells.windows(2).all(|pair| match (pair[0].rtl, pair[1].rtl) {
            (true, true) => pair[1].range.end <= pair[0].range.start,
            (false, false) => pair[0].range.end <= pair[1].range.start,
            _ => true,
        });
        (in_order && !cells.is_empty()).then_some(Self { cells })
    }

    /// The cell a caret at `ix` is drawn against, and whether it is on that cell's right.
    fn at(&self, ix: usize, after: bool) -> (usize, bool) {
        let ends = || self.cells.iter().position(|c| c.range.end == ix);
        let holds = || self.cells.iter().position(|c| c.range.contains(&ix));
        let found = if after {
            ends().map(|n| (n, true)).or_else(|| holds().map(|n| (n, false)))
        } else {
            holds().map(|n| (n, false)).or_else(|| ends().map(|n| (n, true)))
        };
        let (cell, at_end) = found.unwrap_or((0, false));
        (cell, at_end != self.cells[cell].rtl)
    }

    pub(crate) fn x(&self, ix: usize, after: bool) -> Pixels {
        let (cell, on_right) = self.at(ix, after);
        if on_right {
            self.cells[cell].right
        } else {
            self.cells[cell].left
        }
    }

    /// The offset nearest to `x`, and the caret's affinity there.
    pub(crate) fn hit(&self, x: Pixels) -> (usize, bool) {
        let cell = self
            .cells
            .iter()
            .find(|c| x < c.right)
            .unwrap_or(&self.cells[self.cells.len() - 1]);
        Self::edge(cell, x >= cell.left + (cell.right - cell.left) / 2.)
    }

    /// The offset at the left or right edge of a cell.
    fn edge(cell: &Cell, right: bool) -> (usize, bool) {
        if right == cell.rtl {
            (cell.range.start, false)
        } else {
            (cell.range.end, true)
        }
    }

    /// One step to the left or right; `None` when the row ends there. The last value says whether
    /// the caret is now at that end.
    pub(crate) fn step(&self, ix: usize, after: bool, left: bool) -> Option<(usize, bool, bool)> {
        let (cell, on_right) = self.at(ix, after);
        let over = match (left, on_right) {
            (true, true) | (false, false) => cell,
            (true, false) => cell.checked_sub(1)?,
            (false, true) => cell + 1,
        };
        let (offset, after) = Self::edge(self.cells.get(over)?, !left);
        let last = if left { 0 } else { self.cells.len() - 1 };
        Some((offset, after, over == last))
    }

    /// Where `range` is seen, from left to right.
    pub(crate) fn spans(&self, range: Range<usize>) -> Vec<(Pixels, Pixels)> {
        let mut spans: Vec<(Pixels, Pixels)> = Vec::new();
        for cell in &self.cells {
            if cell.range.start >= range.end || cell.range.end <= range.start {
                continue;
            }
            match spans.last_mut() {
                Some(last) if cell.left - last.1 < px(0.5) => last.1 = cell.right,
                _ => spans.push((cell.left, cell.right)),
            }
        }
        spans
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row from its pieces as seen from left to right, each letter 10 wide.
    fn row(pieces: &[(&[Range<usize>], bool)]) -> VisualRow {
        let mut x = px(0.);
        let mut cells = Vec::new();
        for (ranges, rtl) in pieces {
            for range in ranges.iter() {
                cells.push(Cell {
                    range: range.clone(),
                    left: x,
                    right: x + px(10.),
                    rtl: *rtl,
                });
                x += px(10.);
            }
        }
        VisualRow::new(cells).unwrap()
    }

    /// Hebrew "אב", a tag, "OK", a tag, "ג": from the left ג, tag, O, K, tag, ב, א.
    fn mixed() -> VisualRow {
        row(&[
            (&[13..15, 9..13], true),
            (&[7..8, 8..9], false),
            (&[4..7, 2..4, 0..2], true),
        ])
    }

    #[test]
    fn left_always_goes_left() {
        let row = mixed();
        let (mut ix, mut after) = (0, false);
        let mut seen = vec![row.x(ix, after)];
        while let Some((next, side, _)) = row.step(ix, after, true) {
            (ix, after) = (next, side);
            seen.push(row.x(ix, after));
        }
        let want: Vec<_> = (0..=7).rev().map(|n| px(n as f32 * 10.)).collect();
        assert_eq!(seen, want);
        assert_eq!((ix, after), (15, true));
    }

    #[test]
    fn right_goes_back_the_same_way() {
        let row = mixed();
        let (mut ix, mut after) = (15, true);
        let mut seen = vec![row.x(ix, after)];
        while let Some((next, side, _)) = row.step(ix, after, false) {
            (ix, after) = (next, side);
            seen.push(row.x(ix, after));
        }
        let want: Vec<_> = (0..=7).map(|n| px(n as f32 * 10.)).collect();
        assert_eq!(seen, want);
        assert_eq!(ix, 0);
    }

    #[test]
    fn a_click_lands_on_the_edge_it_is_near() {
        let row = mixed();
        for x in [1., 9., 11., 19., 21., 29., 31., 39., 41., 49., 69.] {
            let (ix, after) = row.hit(px(x));
            assert_eq!(row.x(ix, after), px((x / 10.).round() * 10.), "at {x}");
        }
    }

    #[test]
    fn a_selection_over_both_directions_has_two_spans() {
        // the second Hebrew letter, the tag and "O"
        assert_eq!(mixed().spans(2..8), [(px(20.), px(30.)), (px(40.), px(60.))]);
    }

    #[test]
    fn cells_that_are_not_reordered_are_refused() {
        let cell = |range, x| Cell {
            range,
            left: px(x),
            right: px(x + 10.),
            rtl: true,
        };
        assert!(VisualRow::new(vec![cell(0..2, 0.), cell(2..4, 10.)]).is_none());
    }
}
