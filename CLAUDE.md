# CLAUDE.md: OmegaQ in Rust

Guido is rebuilding OmegaQ (a CAT tool modelled on memoQ) from scratch in Rust. He is not a programmer: give exact
commands, explain plainly, and keep "compiled", "ran" and "seen working" apart. He prefers progress to questions
(at most one at a time).

## Where things are
- `docs/ROADMAP.md`: the 14 modules, what goes in each, and when each is done. **Work on one module at a time.**
- `trials/`: throwaway programs that answer a question; outside the workspace and the checks on GitHub.
- `docs/DECISIONS.md`: Guido's decisions. Read the entry before changing what it covers.
- The Java version, `C:\OmegaQ\Source`: **read only, never change it from here.** Its `FEATURES.md` and
  `docs/DECISIONS.md` say how each feature behaves; its tests and samples are the answer key.

## Commands
    cargo test --workspace
    cargo clippy --workspace --all-targets -- -D warnings
    cargo fmt --all
    cargo run -p omegaq-cli

This folder is synced by Synology Drive, which damaged build files of the Java version. So the build output and
Git's own data are in `C:\OmegaRust` (`tools/first-setup.cmd` set this up). Never build into `target/` here.

## Rules
- `crates/omegaq-core` holds the logic: no windows, no network. Programs are thin.
- `unsafe` code is refused by the build. An exception (such as a memory-mapped file) goes in one small module of its
  own, with the reason written down.
- No `unwrap`, `expect` or `panic` outside tests: a bad file must never close the program.
- Everything from outside (files, names, paths, server answers) is checked before use.
- A new library must pass `deny.toml` (licence, known holes). Prefer few libraries.
- Texts people see go into text files from the start, never into the code.
- memoQ is a model for behaviour only: do not copy its texts, icons or code.
- Each file starts with `// SPDX-License-Identifier: GPL-3.0-or-later`. Code translated from OmegaT or Okapi also keeps
  the original copyright notice.
- A feature is done after: test, clippy, a line in the docs, and telling Guido how to see it.

## State
- 2026-12-24: project set up; the confirmation rules in the core, with tests. **Next: module 0**, the answer key from
  the Java version and the trial grid in GPUI Kit.
- 2026-12-24: the trial grid (`trials/grid`, run with `tools/run-grid.cmd`). On Guido's Windows: 124 MB with 50,000
  segments, a key press drawn within 10 ms and scrolling pictures within 8.8 ms (95%); Japanese input, Narrator, clicks
  and the wheel are fine. **Still to check for gate A:** Chinese input, and the arrow keys in Hebrew and Arabic. These
  have two customs (`Arrow keys` in the toolbar): in the order of reading, the default, which makes the same steps as
  Chrome in nine test sentences, or as seen. Native speakers choose the default; the program should offer both, as Word
  does. It uses a corrected copy of one part of the toolkit (`trials/grid/vendor/gpui-base/CHANGED.md`). Then: the
  answer key.
