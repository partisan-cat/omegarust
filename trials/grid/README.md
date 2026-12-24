# Trial grid (module 0, gate A)

A throwaway program that answers one question: is GPUI Kit good enough for OmegaQ's translation grid? It saves nothing
and is not part of the workspace, so the checks on GitHub do not build it.

Run it with `tools\run-grid.cmd`. The first build takes several minutes and needs the Windows SDK (part of the Visual
Studio Build Tools), for `fxc.exe`.

## What to try
Rows 1 to 12 say it themselves. For gate A:

| What | Good when |
|---|---|
| Japanese or Chinese keyboard, row 3 | the list of words opens at the caret; Enter picks a word and does not leave the row |
| Hebrew and Arabic, rows 4 and 5 | the order is right, clicks land where pressed, the arrow of a tag points to what it holds, and native speakers say which `Arrow keys` they expect |
| `Test typing` | the 95% figure is under 16 ms |
| `Test scrolling`, and by hand | no jerks to the eye, with the pointer over any column; the 95% figure of "worked out" is under 16 ms |
| Narrator (Ctrl+Win+Enter), any row | it reads the translation aloud when the row opens, and the source after Tab |
| Memory, at the bottom | under 150 MB |

`Arrow keys: as read` goes on in the order of reading, as Windows and Chrome do: inside an English name in a Hebrew
sentence, Left moves right. `as seen` always goes where the arrow points, as macOS and Firefox do.

`Copy report` puts the figures in the clipboard.

## Keys
Ctrl+Enter confirms, Enter keeps a draft, Tab goes between source and translation, F9 inserts the next missing tag,
Alt+Up and Alt+Down change rows.

## What is where
- `src/main.rs` the grid, `src/tags.rs` tags as blocks, `src/samples.rs` the texts, `src/look.rs` colours,
  `src/measure.rs` the figures.
- `vendor/gpui-base`: a corrected copy of one part of the toolkit; `CHANGED.md` there says what and why.
- `cargo test` here runs the tests of the tags.
