# CLAUDE.md: OmegaQ in Rust

Guido is rebuilding OmegaQ (a CAT tool modelled on memoQ) from scratch in Rust. He is not a programmer: give exact
commands, explain plainly, and keep "compiled", "ran" and "seen working" apart. He prefers progress to questions
(at most one at a time).

## Where things are
- `docs/ROADMAP.md`: the 14 modules, what goes in each, and when each is done. **Work on one module at a time.**
- `tools/answer-key/`: what the Java version reads, finds and writes; check every module against it.
- `crates/omegaq-core`: the logic (`text.rs` texts with tags; `segmentation/` sentence rules; `formats/` files in and
  out, `marks.rs` tags by rule, `ready.rs` the ready-made rules, `detect.rs` the suggested ones, `foreign.rs` expressions of other programs; `project/` the project file, its tables explained in `schema.sql`; `tm/`: `memory.rs` one
  TM, `words.rs` what texts are compared by, `delta.rs` differences and tags of a match, `shelf.rs` all TMs of a project,
  `analysis.rs`, `concordance.rs`, `tmx.rs`; `terms/`: `base.rs` a file of terms, `find.rs` how one is found,
  `glossary.rs` all term bases of a project, `tbx.rs` TBX files changed in place; `qa/`: `check.rs` the checks, `profile.rs` which ones; `limits/`: `mod.rs` text styles and rules, `measure.rs` widths in pixels; `grammar.rs` what LanguageTool is asked and what it answers; `tracked.rs` a text with its tracked changes; `review/` files for Word, Excel and XLIFF that go out and come back; `workflow.rs` who
  confirms).
- `crates/omegaq-net`: all that the programs use the network for (`server.rs`, OmegaQ's own server; `languagetool.rs`, which also starts and ends that program; `pictures.rs`; `cloud.rs` and `sign_in.rs`, with `google.rs`, `microsoft.rs` and `dropbox.rs`; their tests have stand-ins, `stand_in.rs`).
- `crates/omegaq-server`: the server. `routes.rs` has every request and who may make it; `gate.rs` is the one check, and the only place where a pass is
  made; `access.rs` the rules for projects; `http.rs` and `serve.rs` the limits. A new request goes in `ROUTES` and in the table of `tests/permissions.rs`, or the
  tests fail. What is sent is in the core's `wire.rs`; the programs' side is `omegaq-net/src/server.rs`.
- `crates/omegaq-cli`: the `omegaq` command. People's texts: `data/texts-en.txt` of each.
- `crates/omegaq-editor`: the editor. `work.rs` the open project, no windows, with tests; `commands.rs` every command
  with its key and picture (ribbon, menus and settings are made from it); `editor.rs` what each command does; `grid.rs`,
  `ribbon.rs`, `side.rs`, `start.rs`, `options.rs`, `pages.rs`, `concordance.rs` the parts of the window; `matches.rs`
  the work with TMs, `terms.rs` and `entry.rs` term bases, `quality.rs` QA, `filter.rs` the filter bar, `replace.rs` find and replace, `marking.rs` the tag rules, `tagwindow.rs` their window, `spelling.rs`, `pick.rs` (AutoPick), `limits.rs`, `grammar.rs` (LanguageTool), `changes.rs` (tracked changes and highlights: how a box is dressed) and `reviewing.rs`; a *row* is a place in the list shown, not the document's number; long work goes on beside the window (never search a TM on the window's own thread); colours only from `data/tokens.json`.
- `vendor/gpui-base`: a corrected copy of one part of the toolkit (`CHANGED.md` there). Leave its style as it is.
- `docs/DECISIONS.md`: Guido's decisions. Read the entry before changing what it covers.
- The Java version, `C:\OmegaQ\Source`: **read only, never change it from here.** Its `FEATURES.md` and
  `docs/DECISIONS.md` say how each feature behaves; its tests and samples are the answer key.

## Commands
    cargo test --workspace
    cargo clippy --workspace --all-targets -- -D warnings
    cargo fmt --all
    cargo run -p omegaq-cli -- help
    cargo run --profile quick -p omegaq-editor     (tools/editor.cmd builds the release and opens it)
    cargo run --release -p omegaq-server -- start  (tools/server.cmd does it; the first time it says a password)
    cargo test --release -p omegaq-core            (the whole comparison with Java; without --release a part of it)
    cargo test --release -p omegaq-core --test big_tm -- --ignored --nocapture   (a TM of a million entries)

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
- 2026-12-24: **gate A passed** with GPUI Kit (`trials/grid`, `docs/DECISIONS.md`).
- 2026-12-24: the answer key of the Java version is made (`tools/answer-key/README.md`; the key itself is in
  `samples/answer-key/`, not in Git). Module 0 is done. **Next: module 1**, core and project file.
- 2026-12-24: **module 1 written**: PO and XLIFF 1.2 in and out, sentence rules, project file, `omegaq` command. On Linux
  its tests pass, the comparison with the answer key too. Guido has not used it yet (`tools/try-file.cmd`).
- 2026-12-25: module 1 tried by Guido on Windows: the marked files are the same, byte for byte, as on Linux.
- 2026-12-25: **module 2 written**: the editor. On a virtual Linux screen a small PO was translated and exported with it;
  not seen on Windows yet. Module 2 is done when Guido has delivered a small file with it (`tools/editor.cmd`).
- 2026-12-25: Guido tried module 2 on Windows: it works; tags he could not check, since plain texts had none.
- 2026-12-25: **module 3 written**: TMs, and tags by rule. Compared with the answer key
  and seen on a virtual Linux screen; not seen on Windows yet. **Next: module 4**, once Guido has used it.
- 2026-12-25: Guido put module 3 on GitHub and asked for module 4. A `msgid` is always the source: the guess that it holds
  names was a misunderstanding and is gone.
- 2026-12-25: **module 4 written**: the everyday formats. Compared with the answer key; translated Office files opened in
  LibreOffice, not in Office, memoQ or Phrase yet. **Next: module 5**, once Guido has tried it with his own documents.
- 2026-12-25: Guido put module 4 on GitHub and asked for a scroll bar that is about the whole document: done. Also `</>`
  (Unreal) is a tag, and a press beside the text of a cell opens it.
- 2026-12-25: Guido checked PO, DOCX, XLSX, JSON, MQXLZ, HTML, XML and CSV on Windows: they work. At his request: XLIFF 2,
  bold and italics as they look, line breaks as tags, pseudo-translation in the editor, and whether what is not confirmed
  is exported. Seen on a virtual Linux screen and in LibreOffice.
- 2026-12-26: Guido checked XLIFF 2 and the rest on Windows: all good. PowerPoint waits for him (he got a sample).
- 2026-12-26: **first half of module 5 written**: term bases, terms in the editor, QA. Compared with the answer key; seen on a
  virtual Linux screen. Guido tried terms and QA on Windows: they seem to work.
- 2026-12-26: labels of charts (Guido missed them), filter bar, sorting, find and replace; seen on a virtual Linux screen,
  not on Windows yet.
- 2026-12-26: tag rules (`formats/marks.rs`, `ready.rs`, `detect.rs`; `marking.rs` in the editor).
- 2026-12-26: spelling (`spelling.rs` and `data/dictionaries` in the core) and AutoPick (`pick.rs`); seen on a virtual Linux
  screen.
- 2026-12-26: length limits in pixels (`limits/` in the core, `limits.rs` in the editor); widths compared with Java's.
- 2026-12-26: **module 5 written**: TBX changed in place (`terms/tbx.rs`), expressions of other programs (`formats/foreign.rs`),
  LanguageTool (`grammar.rs`, `omegaq-net`); seen on a virtual Linux screen.
- 2026-12-26: **first part of module 6 written**: tracked changes, highlights, review files.
- 2026-12-26: **second part**: views (`view.rs` and `project/views.rs` in the core, `views.rs` in the editor; `Work` holds all segments
  of the documents in sight, a view is a list of places in them), panes and layouts (`layout.rs`, `panes.rs`), keys (`keys.rs`).
- 2026-12-26: **third part**: the inside of a tag (`formats/inside.rs` in the core, `inside.rs` in the editor), `crates/omegaq-pack` (installer,
  portable version, Linux archive, licences) and `.github/workflows/release.yml`; the version is 0.6.0. **Open in module 6:** moving over
  (Guido: not yet), signing, the Mac. **Next: module 7.**
- 2026-12-26: **first part of module 7 written**: `segmentation/own.rs` (rules of one's own at import) with the editor's `cutting.rs`,
  `project/home.rs` (progress, later languages, documents renamed, removed, put back) with the editor's `home.rs`, weighted words
  (`tm/analysis.rs`, the editor's `weights.rs`); project file version 8.
- 2026-12-26: **second part of module 7 written**: `library/` (the folder with TMs, term bases and templates; `template.rs`) with the
  editor's `wizard.rs`.
- 2026-12-27: from Guido's tests: Find beside the text, `tagwindow.rs`, `MarkKind::Auto` pairs square and curly tags, drafts can be
  undone (`project/undo.rs`), `open_to_earlier` (roles). Ideas from other tools are in the roadmap.
- 2026-12-27: **third part of module 7 written**: `library/keeping.rs`, `tm/list.rs`, `terms/list.rs` in the core; `library.rs` (its page) and
  `tmlist.rs` (the entries of a TM) in the editor. **Next in module 7:** the ideas Guido chose (roadmap, "Ideas from other tools"), term files
  with other columns, then the dashboard.
- 2026-12-27: **fourth part of module 7 written** (ideas Guido chose): `palette.rs` and `tmreplace.rs` in the editor, `tm/replace.rs`;
  platforms (`terms/platform.rs`, the editor's `platforms.rs`, QA `OtherPlatform`); known terms in matches (`terms/swap.rs`,
  `tm::delta::aligned`); the pane `Languages` (`Project::elsewhere`).
- 2026-12-27: **fifth part of module 7 written, and with it module 7**: `terms/import.rs` (lists with other columns) with the editor's
  `termlist.rs`; `project/overview.rs` (progress, deadline, words since the start) with `dashboard.rs`; `formats/icu.rs` and
  `formats/forms.rs` (plural and gender forms as segments; `data/plurals.txt` from CLDR; tests in `tests/forms.rs`).
- 2026-12-27: **first part of module 8 written** (Translate+ and idea 7): `pairing.rs` (which new segment is which old one),
  `formats/moved.rs` (columns that moved), `project/update.rs` (the update, earlier versions; tests in `tests/update.rs`), the editor's
  `updating.rs`, `omegaq update`.
- 2026-12-27: **query sheets written** (idea 4; `docs/DECISIONS.md`): `queries/` in the core (`Format`: what the columns are; `connect.rs`,
  `dates.rs`, `write.rs`), `project/queries.rs`, the editor's `queries.rs` (pane, page, marks, asking) and `querywindow.rs` (the wizard);
  tests in `tests/queries.rs`.
- 2026-12-27: **screenshots written** (idea 2): `screenshots/` in the core (`folder.rs`: names with string IDs; `connect.rs`; `here.rs`: another person's
  path), `formats/pictures.rs` (pictures in Excel files), `project/screenshots.rs`, `Web` in `omegaq-net`; the editor's `screenshots.rs` (pane,
  loading, pasting), `shotwindow.rs` and `shotsetup.rs`; tests in `tests/screenshots.rs`.
- 2026-12-27: **slices, automated actions and the master TM written**: `project/slices.rs` with the editor's `slices.rs`; `actions.rs` in the core
  (`Project::prepare`, `Prepared::run` in the background, `Project::finish`), the editor's and the command's `actions.rs`,
  `Project::master`, `Memory::put`; tests in `tests/actions.rs`.
- 2026-12-27: **translation kits, two versions and progress reports written**: `kit.rs`, `project/waiting.rs`, `project/progress.rs`,
  `Project::take_work`, `tm::shelf::remember`; the editor's `kits.rs` (both pages) and `progress.rs`, the command's `kits.rs`; tests in
  `tests/kits.rs`.
- 2026-12-27: **term extraction, alignment and comparison written**: `terms/extract.rs` (stop words in `data/term-stops.txt`), `align/` (`pairs.rs` finds
  them; its numbers were tried on real pairs, so change them only with a new trial), `project/compare.rs`; the editor's `extraction.rs`, `alignment.rs`
  and `comparison.rs`, the command's `gathering.rs`; tests in `tests/align.rs` and `tests/compare.rs`.
- 2026-12-27: **LQA written**: `project/lqa.rs` (errors, answers, score, `Lqa` with `corrects`), `project/lqa_report.rs`,
  `project/corrections.rs`; `Confirmations::open_to_lqa`; project schema 10; the editor's `lqa.rs` (pane and page) and `corrections.rs`, the command's
  `lqa.rs`; tests in `tests/lqa.rs` and `tests/corrections.rs`. Query sheets at Google, in SharePoint, OneDrive and Dropbox: `Cloud` in `queries/mod.rs`, `Account` in `omegaq-net/src/cloud.rs`, the
  editor's `online.rs` (signing in) and `querywindow.rs` (where the sheet is). All of module 8 is written.
- 2026-12-28: **first part of module 9 written**: `crates/omegaq-server` with the permission rules and the attack scripts as tests, `omegaq-net/src/server.rs`,
  the editor's `server.rs` (what it does) and `serverpage.rs` (how it looks).
- The same day: **second part**: the server's library (`omegaq-server/src/library.rs` the files, `shelving.rs` the requests; `omegaq-net/src/shelving.rs`, the editor's
  `serverlibrary.rs`). **First part of module 10** (`docs/DECISIONS.md`): copies of one's own work:
  `project/away.rs` (the server's side: what a copy has, taking work) and `project/instep.rs` (the copy's side: what is unsent, taking states) in the core, `Desk::{plan,sight,news}` and `Run::Sends` in
  the server, `omegaq-net/src/copies.rs`, the editor's `away.rs` (what it does) and `mine.rs` (how it looks); tests in core `tests/away.rs` and server `tests/copies.rs`. What needs the whole project begins with
  `self.at_home()?`. What is done on the server at once (joins, splits, locks, LQA, exports) and who is where: `wire::Deed` and `Outcome`, `Run::Does` in the server's `gate.rs`, core `project/recut.rs` (copies follow the cuts), the editor's `there.rs`. Documents, versions, languages, slices and pre-translation there: `wire::Build`, core `project/build.rs`, the server's and the editor's `building.rs`. Settings: core `project/settings.rs` (which ones a copy has, unsent ones, `change_setting`); ignored QA, connected queries and screenshots by segment: core `project/aside.rs`; both on the server in `settings.rs` and in the editor's `sharing.rs`. A new setting of the project goes into the lists of `project/settings.rs` and into `change_setting`. **Three people on one computer**: `tools/three-people.cmd`, `crates/omegaq-cable`.
- The same day: **first part of module 11**: the server's `backup.rs` (making, checking, restoring), `disk.rs` (room) and `tending.rs` (the requests for administrators), the editor's `servercare.rs`; tests in server `tests/tending.rs`. A new kind of file in the server's folder has to go into
  `Making::all` in `backup.rs`. 
- The same day: **second part of module 11**: the server's command `customer` (`hosting.rs`, `data/omegaq@.service`, tested in `tests/hosting.rs` with stand-ins for systemctl and the others) and `setup` (`written.rs`: `server.conf`); versions of the exchange in `wire.rs` (`VERSION`, `OLDEST`, `SPEAKS`); updates of
  the editor: the file in core `update.rs`, the signature in net `update.rs` with `data/release-keys.txt`, the server's `updates.rs`, net `renewal.rs` (how it takes its place) and the editor's `renewal.rs`, making and signing in `omegaq-pack` (`signing.rs`). **Never put the secret key (`release.key`) into this folder.** 
- The same day: **third part of module 11**: the server's `log.rs` (**no names or texts in it**), `forgetting.rs` with core `forget.rs` (a new place where the program writes who did something has to be known there: `FIELDS`), `GET /well`, `customer check`; the editor's
  `forgetting.rs`; customer versions: core `customer.rs` (the folder `customers/NAME`, or `customer.zip` beside the program), `omegaq-pack` `brand.rs`, docs/CUSTOMERS.md. **A text with the name of the program says "OmegaQ" or "OmegaQ Editor"**, which a customer's program replaces; one that has to stay begins with `about.`. 
- 2026-12-29: **fourth part of module 11**: the load simulation `crates/omegaq-load` (`tools/load.cmd`; a small one in server `tests/load.rs`), and what it asked for: the server searches TMs in threads of their own (`searching.rs`: nothing in a project's thread waits for a search; what is confirmed is in the TM a moment later), core `project/touched.rs` (which segments somebody has touched; **a new table that a `Mark` stands for has to be in its `TABLES`**), `Project::standing` for the progress. **Next:** Gate C lacks only the test by somebody from outside; then module 12, or what Guido's tests bring.
- **Manual tests** (Guido, 2026-12-26: keep them up to date with every delivery): the Claude Doc "OmegaQ in Rust: manual tests",
  https://claude.ai/artifact/PYTwbQEbM4sBXT7RCDSNxM. A new function gets a row; a change to an old one puts its row back
  to "To test". Read his results there before starting on something new.
