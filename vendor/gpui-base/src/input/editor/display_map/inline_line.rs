//! A visual row whose offsets remain in source UTF-8 bytes.
use gpui::{
    App, Bounds, Hsla, Pixels, Point, ShapedLine, SharedString, StrikethroughStyle, TextAlign, TextRun,
    UnderlineStyle, Window, fill, point, px, size,
};
use std::{cell::OnceCell, ops::Range, rc::Rc};
use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};

use super::bidi_caret::BidiCaretMap;
use super::cell_index::CellIndex;
use super::visual_row::{Cell, VisualRow, levels, text_cells};

pub(crate) struct InlineFragment {
    pub(crate) range: Range<usize>,
    pub(crate) x: Pixels,
    pub(crate) width: Pixels,
    pub(crate) text: Option<ShapedLine>,
    /// An unshaped span of a windowed long line, measured cell by cell.
    pub(crate) cells: Option<Rc<CellIndex>>,
    /// For an inlay, whose `range` is empty: whether the caret at its offset is drawn
    /// before it rather than after.
    pub(crate) caret_before: bool,
    /// Whether the fragment reads right to left: its start is its right edge.
    pub(crate) rtl: bool,
    /// OmegaQ: lines and background that are drawn over its whole width, and not by the run, whose glyphs may be
    /// stored from right to left.
    pub(crate) lines: Option<Box<FragmentLines>>,
}

/// See [`InlineFragment::lines`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FragmentLines {
    underline: Option<UnderlineStyle>,
    strikethrough: Option<StrikethroughStyle>,
    background: Option<Hsla>,
}

impl FragmentLines {
    /// Takes them out of a run.
    pub(crate) fn taken_from(run: &mut TextRun) -> Option<Box<Self>> {
        let color = run.color;
        let lines = Self {
            underline: run.underline.take().map(|u| UnderlineStyle {
                color: Some(u.color.unwrap_or(color)),
                ..u
            }),
            strikethrough: run.strikethrough.take().map(|s| StrikethroughStyle {
                color: Some(s.color.unwrap_or(color)),
                ..s
            }),
            background: run.background_color.take(),
        };
        let any = lines.underline.is_some()
            || lines.strikethrough.is_some()
            || lines.background.is_some();
        any.then(|| Box::new(lines))
    }

    fn paint(
        &self,
        line: &ShapedLine,
        origin: Point<Pixels>,
        height: Pixels,
        background: bool,
        window: &mut Window,
    ) {
        if background {
            if let Some(color) = self.background {
                window.paint_quad(fill(Bounds::new(origin, size(line.width, height)), color));
            }
            return;
        }
        // where GPUI draws them
        let baseline = (height - line.ascent - line.descent) / 2. + line.ascent;
        if let Some(style) = &self.underline {
            let y = baseline + line.descent * 0.618;
            window.paint_underline(origin + point(px(0.), y), line.width, style);
        }
        if let Some(style) = &self.strikethrough {
            let y = (line.ascent * 0.5 + baseline) * 0.5;
            window.paint_strikethrough(origin + point(px(0.), y), line.width, style);
        }
    }
}

impl InlineFragment {
    /// A caret map of its own, for a shaped fragment with right-to-left text.
    fn bidi(&self) -> Option<BidiCaretMap> {
        self.text
            .as_ref()
            .filter(|_| self.rtl)
            .and_then(|line| BidiCaretMap::new(line, &line.text))
    }

    fn x_for_index(&self, ix: usize) -> Pixels {
        if self.rtl {
            let local = ix.saturating_sub(self.range.start);
            return self.x
                + match self.bidi() {
                    Some(bidi) => bidi.x_for_index(local),
                    None if local == 0 => self.width,
                    None => px(0.),
                };
        }
        if let Some(cells) = &self.cells {
            // Measured span: relative to the fragment so it joins its neighbours.
            return self.x + cells.x_for_byte(ix.max(self.range.start))
                - cells.x_for_byte(self.range.start);
        }
        self.x
            + self.text.as_ref().map_or(
                if ix <= self.range.start {
                    px(0.)
                } else {
                    self.width
                },
                |line| line.x_for_index(ix.saturating_sub(self.range.start)),
            )
    }
}

/// The Unicode bidi levels of a line with inline tokens, each token counted as one neutral object
/// (its source text, `<b>`, is not read by anybody and must not set the direction).
pub(crate) struct LineLevels {
    levels: Vec<Level>,
    base: Level,
}

impl LineLevels {
    /// `None` for a line without right-to-left text: its order is the order of its bytes.
    pub(crate) fn new(text: &str, tokens: &[Range<usize>]) -> Option<Self> {
        let is_rtl =
            |c| matches!(bidi_class(c), BidiClass::R | BidiClass::AL | BidiClass::AN);
        if !text.chars().any(is_rtl) {
            return None;
        }
        // The text with every token replaced by U+FFFC, and where each source byte is in it.
        let mut masked = String::with_capacity(text.len());
        let mut place = Vec::with_capacity(text.len());
        let mut tokens = tokens.iter().peekable();
        for (ix, c) in text.char_indices() {
            while tokens.next_if(|t| t.end <= ix).is_some() {}
            let at = match tokens.peek() {
                Some(t) if t.start < ix => masked.len() - '\u{FFFC}'.len_utf8(),
                Some(t) if t.start == ix => {
                    masked.push('\u{FFFC}');
                    masked.len() - '\u{FFFC}'.len_utf8()
                }
                _ => {
                    masked.push(c);
                    masked.len() - c.len_utf8()
                }
            };
            place.resize(ix + c.len_utf8(), at);
        }
        if !masked.chars().any(is_rtl) {
            return None;
        }
        let bidi = BidiInfo::new(&masked, None);
        let base = bidi.paragraphs.first()?.level;
        Some(Self {
            levels: place
                .into_iter()
                .map(|at| bidi.levels.get(at).copied().unwrap_or(base))
                .collect(),
            base,
        })
    }

    fn level(&self, ix: usize) -> Level {
        self.levels.get(ix).copied().unwrap_or(self.base)
    }

    /// Cuts `range` where the direction changes. A right-to-left piece without a letter to say so
    /// (a full stop, a bracket) is cut into single characters: shaped alone it would read left to
    /// right.
    pub(crate) fn pieces(&self, text: &str, range: Range<usize>) -> Vec<Range<usize>> {
        let mut out: Vec<Range<usize>> = Vec::new();
        for (ix, c) in text[range.clone()].char_indices() {
            let at = range.start + ix;
            match out.last_mut() {
                Some(last) if self.level(last.start) == self.level(at) => {
                    last.end = at + c.len_utf8()
                }
                _ => out.push(at..at + c.len_utf8()),
            }
        }
        out.into_iter()
            .flat_map(|piece| {
                let strong = text[piece.clone()]
                    .chars()
                    .any(|c| matches!(bidi_class(c), BidiClass::R | BidiClass::AL));
                if strong || !self.level(piece.start).is_rtl() {
                    vec![piece]
                } else {
                    text[piece.clone()]
                        .char_indices()
                        .map(|(ix, c)| {
                            piece.start + ix..piece.start + ix + c.len_utf8()
                        })
                        .collect()
                }
            })
            .collect()
    }

    /// The glyphs of a right-to-left bracket are its partner's.
    pub(crate) fn mirrored(&self, text: &str, range: &Range<usize>) -> Option<&'static str> {
        if !self.level(range.start).is_rtl() {
            return None;
        }
        Some(match &text[range.clone()] {
            "(" => ")",
            ")" => "(",
            "[" => "]",
            "]" => "[",
            "{" => "}",
            "}" => "{",
            "<" => ">",
            ">" => "<",
            "«" => "»",
            "»" => "«",
            _ => return None,
        })
    }

    /// Puts a row's fragments, given in source order, where they are read (UAX #9, rules L1 and
    /// L2). `row_start` is where the row starts in the line.
    pub(crate) fn place(&self, text: &str, row_start: usize, fragments: &mut [InlineFragment]) {
        let row_end = fragments.last().map_or(row_start, |f| row_start + f.range.end);
        let content_end = row_start + text[row_start..row_end].trim_end().len();
        let levels: Vec<Level> = fragments
            .iter()
            .map(|f| {
                let start = row_start + f.range.start;
                if start >= content_end {
                    self.base
                } else {
                    self.level(start)
                }
            })
            .collect();
        for (f, level) in fragments.iter_mut().zip(&levels) {
            f.rtl = level.is_rtl();
        }
        let mut x = px(0.);
        for ix in BidiInfo::reorder_visual(&levels) {
            fragments[ix].x = x;
            x += fragments[ix].width;
        }
    }
}

pub(crate) struct InputLine {
    pub(crate) len: usize,
    pub(crate) width: Pixels,
    pub(crate) text: SharedString,
    content: Content,
    /// Visual caret map for a shaped row with bidi text. `None` when logical
    /// order and x agree, where GPUI's own lookups are exact.
    bidi: Option<BidiCaretMap>,
    /// The row as it is seen, worked out when it is first asked for.
    visual: OnceCell<Option<VisualRow>>,
}
// A shaped row is boxed: `ShapedLine` keeps its decoration runs inline, kilobytes
// per row, and a long wrapped line lays out tens of thousands of unshaped rows
// that would otherwise each be that large. Only shaped rows near the viewport
// pay the allocation.
enum Content {
    Text(Box<ShapedLine>),
    Inline(Vec<InlineFragment>),
}
impl From<ShapedLine> for InputLine {
    fn from(line: ShapedLine) -> Self {
        let bidi = BidiCaretMap::new(&line, &line.text);
        Self {
            len: line.len,
            width: line.width,
            text: line.text.clone(),
            content: Content::Text(Box::new(line)),
            bidi,
            visual: OnceCell::new(),
        }
    }
}
impl InputLine {
    pub(crate) fn inline(text: SharedString, fragments: Vec<InlineFragment>) -> Self {
        // Fragments of right-to-left text are not placed in the order they are stored in.
        let width = fragments
            .iter()
            .map(|f| f.x + f.width)
            .fold(px(0.), |a, b| a.max(b));
        Self {
            len: text.len(),
            text,
            width,
            content: Content::Inline(fragments),
            bidi: None,
            visual: OnceCell::new(),
        }
    }
    /// A long monospace line of which only `shaped` (covering `window`) was
    /// shaped. The bytes before and after the window keep exact cell geometry from `cells`, so
    /// carets, selections, and hit testing work anywhere on the line without shaping all of it.
    pub(crate) fn windowed(cells: Rc<CellIndex>, window: Range<usize>, shaped: ShapedLine) -> Self {
        let len = cells.text().len();
        let start_x = cells.x_for_byte(window.start);
        let mut fragments = Vec::with_capacity(3);
        if window.start > 0 {
            fragments.push(InlineFragment {
                range: 0..window.start,
                x: px(0.),
                width: start_x,
                text: None,
                cells: Some(cells.clone()),
                caret_before: false,
                rtl: false,
                lines: None,
            });
        }
        let shaped_width = shaped.width;
        let end = window.end;
        fragments.push(InlineFragment {
            range: window,
            x: start_x,
            width: shaped_width,
            text: Some(shaped),
            cells: None,
            caret_before: false,
                rtl: false,
                lines: None,
        });
        if end < len {
            // Anchored on the cell grid (which the shaped window matches for a verified
            // monospace line), so every unshaped byte keeps its exact column position.
            let end_x = cells.x_for_byte(end);
            fragments.push(InlineFragment {
                range: end..len,
                x: end_x,
                width: (cells.width() - end_x).max(px(0.)),
                text: None,
                cells: Some(cells.clone()),
                caret_before: false,
                rtl: false,
                lines: None,
            });
        }
        let width = fragments.last().map_or(px(0.), |f| f.x + f.width);
        Self {
            len,
            text: cells.text().clone(),
            width,
            content: Content::Inline(fragments),
            bidi: None,
            visual: OnceCell::new(),
        }
    }

    /// Whether this row is a windowed long line with unshaped, cell-measured spans.
    pub(crate) fn is_windowed(&self) -> bool {
        matches!(&self.content, Content::Inline(fragments) if fragments.iter().any(|f| f.cells.is_some()))
    }

    /// Byte ranges of this row that are painted with shaped glyphs.
    pub(crate) fn shaped_ranges(&self) -> Vec<Range<usize>> {
        match &self.content {
            Content::Text(_) => vec![0..self.len],
            Content::Inline(fragments) => fragments
                .iter()
                .filter(|f| f.text.is_some())
                .map(|f| f.range.clone())
                .collect(),
        }
    }

    /// A row away from the viewport, keeping its length without being shaped.
    ///
    /// It has no glyphs and no width: it is never painted where it can be seen, and only its
    /// length is needed to place the rows after it.
    pub(crate) fn unshaped(len: usize) -> Self {
        Self {
            len,
            width: px(0.),
            text: SharedString::default(),
            content: Content::Inline(Vec::new()),
            bidi: None,
            visual: OnceCell::new(),
        }
    }
    /// Whether some of the row reads right to left.
    pub(crate) fn has_rtl(&self) -> bool {
        self.bidi.is_some()
            || matches!(&self.content, Content::Inline(fragments) if fragments.iter().any(|f| f.rtl))
    }
    /// The row as it is seen from left to right. `None` for an empty row and for one that is not
    /// shaped whole.
    pub(crate) fn visual(&self) -> Option<&VisualRow> {
        self.visual
            .get_or_init(|| {
                let mut cells = Vec::new();
                match &self.content {
                    Content::Text(line) => {
                        let levels = levels(&line.text);
                        let rtl = |ix: usize| levels.get(ix).is_some_and(|level| level.is_rtl());
                        text_cells(line, &line.text, 0, px(0.), rtl, &mut cells);
                    }
                    Content::Inline(fragments) => {
                        for f in fragments {
                            if f.cells.is_some() {
                                return None;
                            }
                            // what is shown between the characters is no place for the caret
                            if f.range.is_empty() {
                                continue;
                            }
                            match &f.text {
                                Some(line) => {
                                    text_cells(line, &line.text, f.range.start, f.x, |_| f.rtl, &mut cells)
                                }
                                None => cells.push(Cell {
                                    range: f.range.clone(),
                                    left: f.x,
                                    right: f.x + f.width,
                                    rtl: f.rtl,
                                }),
                            }
                        }
                    }
                }
                VisualRow::new(cells)
            })
            .as_ref()
    }
    /// Where the caret at `ix` is drawn; `after` is its affinity to the character before it.
    pub(crate) fn caret_x(&self, ix: usize, after: bool) -> Pixels {
        match self.visual().filter(|_| self.has_rtl()) {
            Some(visual) => visual.x(ix, after),
            None => self.x_for_index(ix),
        }
    }
    pub(crate) fn x_for_index(&self, ix: usize) -> Pixels {
        if let Some(bidi) = &self.bidi {
            return bidi.x_for_index(ix);
        }
        match &self.content {
            Content::Text(line) => line.x_for_index(ix),
            Content::Inline(fragments) => {
                for f in fragments {
                    if ix < f.range.end || (ix == f.range.start && f.caret_before) {
                        return f.x_for_index(ix);
                    }
                }
                fragments
                    .last()
                    .filter(|f| f.rtl)
                    .map_or(self.width, |f| f.x_for_index(f.range.end))
            }
        }
    }
    /// Whether the fragment at `ix` reads right to left.
    pub(crate) fn is_rtl_at(&self, ix: usize) -> bool {
        matches!(&self.content, Content::Inline(fragments)
            if fragments.iter().any(|f| f.rtl && f.range.contains(&ix)))
    }
    pub(crate) fn closest_index_for_x(&self, x: Pixels) -> usize {
        if let Some(bidi) = &self.bidi {
            return bidi.closest_index_for_x(x);
        }
        match &self.content {
            Content::Text(line) => line.closest_index_for_x(x),
            Content::Inline(fragments) if fragments.iter().any(|f| f.rtl) => {
                // In the order they are painted; the nearest one takes the click.
                let distance = |f: &&InlineFragment| {
                    (f.x - x).max(x - (f.x + f.width)).max(px(0.))
                };
                let Some(f) = fragments
                    .iter()
                    .min_by(|a, b| distance(a).cmp(&distance(b)))
                else {
                    return self.len;
                };
                let local = x - f.x;
                if let Some(bidi) = f.bidi() {
                    return f.range.start + bidi.closest_index_for_x(local);
                }
                if let Some(line) = f.text.as_ref().filter(|_| !f.rtl) {
                    return f.range.start + line.closest_index_for_x(local);
                }
                if (local < f.width / 2.) != f.rtl {
                    f.range.start
                } else {
                    f.range.end
                }
            }
            Content::Inline(fragments) => {
                for f in fragments {
                    if let Some(cells) = &f.cells
                        && x <= f.x + f.width
                    {
                        let local = x - f.x + cells.x_for_byte(f.range.start);
                        return cells
                            .closest_byte_for_x(local)
                            .clamp(f.range.start, f.range.end);
                    }
                    if x <= f.x + f.width {
                        // A click on an inlay lands on its offset.
                        return f.text.as_ref().filter(|_| !f.range.is_empty()).map_or(
                            if x - f.x < f.width / 2. {
                                f.range.start
                            } else {
                                f.range.end
                            },
                            |line| f.range.start + line.closest_index_for_x(x - f.x),
                        );
                    }
                }
                self.len
            }
        }
    }
    /// The left and right edges of the characters in `range`, which lie in one fragment.
    /// Unlike [`Self::x_for_index`], an inlay at either end is outside them.
    pub(crate) fn x_range_for_chars(&self, range: Range<usize>) -> (Pixels, Pixels) {
        match &self.content {
            Content::Text(_) => {
                let start = self.x_for_index(range.start);
                let end = self.x_for_index(range.end);
                (start.min(end), start.max(end))
            }
            Content::Inline(fragments) => fragments
                .iter()
                .find(|f| f.range.start <= range.start && range.start < f.range.end)
                .map_or((self.width, self.width), |f| {
                    let (a, b) = (f.x_for_index(range.start), f.x_for_index(range.end));
                    (a.min(b), a.max(b))
                }),
        }
    }
    pub(crate) fn index_for_x(&self, x: Pixels) -> Option<usize> {
        if let Some(bidi) = &self.bidi {
            return (x < bidi.width()).then(|| bidi.closest_index_for_x(x));
        }
        match &self.content {
            Content::Text(line) => line.index_for_x(x),
            Content::Inline(_) => {
                (x >= px(0.) && x <= self.width).then(|| self.closest_index_for_x(x))
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint(
        &self,
        pos: Point<Pixels>,
        height: Pixels,
        align: TextAlign,
        width: Option<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.paint_pass(pos, height, align, width, false, window, cx);
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_background(
        &self,
        pos: Point<Pixels>,
        height: Pixels,
        align: TextAlign,
        width: Option<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.paint_pass(pos, height, align, width, true, window, cx);
    }
    #[allow(clippy::too_many_arguments)]
    fn paint_pass(
        &self,
        pos: Point<Pixels>,
        height: Pixels,
        align: TextAlign,
        width: Option<Pixels>,
        background: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let paint = |line: &ShapedLine, pos, align, width, window: &mut Window, cx: &mut App| {
            if background {
                let _ = line.paint_background(pos, height, align, width, window, cx);
            } else {
                let _ = line.paint(pos, height, align, width, window, cx);
            }
        };
        match &self.content {
            Content::Text(line) => paint(line, pos, align, width, window, cx),
            Content::Inline(fragments) => {
                let remaining = (width.unwrap_or(self.width) - self.width).max(px(0.));
                let offset = match align {
                    TextAlign::Right => remaining,
                    TextAlign::Center => remaining / 2.,
                    _ => px(0.),
                };
                for f in fragments {
                    if let Some(line) = &f.text {
                        if let Some(lines) = &f.lines {
                            let at = pos + point(offset + f.x, px(0.));
                            lines.paint(line, at, height, background, window);
                        }
                        paint(
                            line,
                            pos + point(offset + f.x, px(0.)),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod line_levels_tests {
    use super::*;

    /// The pieces of a line in the order they are seen, from left to right.
    fn seen(text: &str, tokens: &[Range<usize>]) -> Vec<String> {
        let Some(levels) = LineLevels::new(text, tokens) else {
            return vec![text.to_owned()];
        };
        let mut fragments = Vec::new();
        let mut push = |range: Range<usize>| {
            fragments.push(InlineFragment {
                range,
                x: px(0.),
                width: px(10.),
                text: None,
                cells: None,
                caret_before: false,
                rtl: false,
                lines: None,
            })
        };
        let mut at = 0;
        for token in tokens {
            levels.pieces(text, at..token.start).into_iter().for_each(&mut push);
            push(token.clone());
            at = token.end;
        }
        levels.pieces(text, at..text.len()).into_iter().for_each(&mut push);
        levels.place(text, 0, &mut fragments);
        fragments.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap());
        fragments
            .into_iter()
            .map(|f| text[f.range].trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect()
    }

    fn tokens(text: &str) -> Vec<Range<usize>> {
        text.match_indices('<')
            .map(|(ix, _)| ix..ix + text[ix..].find('>').unwrap() + 1)
            .collect()
    }

    #[test]
    fn hebrew_with_tokens_reads_from_the_right() {
        let text = "אבג <b>5</b> דה.";
        assert_eq!(seen(text, &tokens(text)), ["דה.", "</b>", "5", "<b>", "אבג"]);
    }

    #[test]
    fn an_english_name_keeps_its_order() {
        let text = "אב <b>Omega Q</b> גד";
        assert_eq!(seen(text, &tokens(text)), ["גד", "</b>", "Omega Q", "<b>", "אב"]);
    }

    #[test]
    fn hebrew_in_an_english_line() {
        let text = "Say אב <x/> גד twice";
        assert_eq!(seen(text, &tokens(text)), ["Say", "גד", "<x/>", "אב", "twice"]);
    }

    #[test]
    fn a_token_does_not_set_the_direction() {
        let text = "<b>אב</b>";
        assert_eq!(seen(text, &tokens(text)), ["</b>", "אב", "<b>"]);
        assert!(LineLevels::new("plain <b>text</b>", &[6..9, 13..17]).is_none());
    }
}
