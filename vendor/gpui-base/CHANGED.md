# Changed in this copy of gpui-base

This is `gpui-base` 1.1.0 from crates.io (https://github.com/longbridge/gpui-kit), by its authors, under the Apache
License 2.0 (`LICENSE-APACHE`). Changed for OmegaQ in December 2026, only for text boxes that hold inline tokens (tags):

- `src/input/editor/display_map/inline_line.rs`: `LineLevels` places the pieces of a line with right-to-left text in
  the order they are read (UAX #9); `InlineFragment::rtl` and its caret places; tests `line_levels_tests`.
- `src/input/editor/display_map/mod.rs`: exports `LineLevels`.
- `src/input/editor/display_map/text_wrapper.rs`: `is_rtl_at`.
- `src/input/base/element.rs`: `layout_token_lines` cuts a text where its direction changes; a token in right-to-left
  text is drawn from its left edge; the corners of a selection are put in order.
- `src/input/editor/display_map/visual_row.rs` (new): a row as the reader sees it, from left to right. From it, in a line
  with right-to-left text:
  - `movement.rs`, `state.rs`: `set_visual_arrows`. Off (as Windows and Chrome): Left and Right go in the order of
    reading. On (as macOS and Firefox): the caret always goes where the arrow points. Either way one character or one
    token at a time. A caret between two directions remembers the side it is on (the toolkit's own
    `cursor_line_end_affinity`), and after typing it stays with what was typed.
  - `inline_line.rs`, `text_wrapper.rs`, `element.rs`: the caret, a click and a selection use the same places. A
    selection over both directions is drawn in several pieces.
- `src/input/base/token_presentation.rs`, `element.rs`: `InlineTokenContext::is_rtl`, so that a tag can turn its arrow.
- `src/input/base/movement.rs`: the words (Ctrl+Left, Ctrl+Right) follow the direction of the line in a left-to-right
  application too, and the letters inside a token do not count for it. The end of the test
  `test_rtl_arrow_keys_move_visually` in `state.rs`, which asked for the opposite, says so too. `place_caret` is new.

- `src/input/base/inline_tokens.rs`: a tab character can be a token, so that it is drawn as a sign and seen.

Without this, Hebrew or Arabic with tags is drawn in the wrong order in the box being typed in. It can be offered to the
authors; if they take it, this folder goes.
