# Audit of module 5 (terms, tags and QA), 2026-12-26

Audited: `Documents\OmegaRust` as it was at 14:35 UTC, after "module 5 written" in `CLAUDE.md`. That is 492 files,
132 of them new or changed since commit `e60731e`; module 5 is not on GitHub yet. My copy was byte for byte the same
as the folder. Everything ran on a separate Linux copy. Nothing in `Documents\OmegaRust` was changed.

## In short

Module 5 held up well. Every check the project has passes, and about 27,000 damaged term bases, dictionaries, fonts,
rule files and settings produced no crash. The new code found one thing that stops the program, and only in a
debug build. I have five findings for module 5, none of them urgent:

1. **A project file decides which term bases and fonts are opened**, wherever they are (finding 1). It is the same
   question as finding 5 of the first audit, which was about TMs, and needs the same decision from you.
2. **Spanish of Argentina: the "vos" forms are called spelling mistakes** (finding 5): *guardés*, *volvás*,
   *cambiés*, *autenticate*. In Mozilla's es-AR translation of Firefox they were 11 of the 43 words that QA flagged.

**The eleven findings of the first audit are all still open.** I ran its six tests on the current files and all
six still fail. Three of those I would still fix first: export writing outside the project folder, the long
paragraph that uses all the memory, and the TMX file that closes the program.

Two small test files come with this report, with one test each for findings 2, 3 and 5.

## What was run, and what was not

"Ran" means I ran it and saw the result. "Read" means I only read the code.

| Check | Result |
|---|---|
| `cargo test`, core, CLI and the new `omegaq-net`, debug and `--release` (with `samples/`, so with the QA and tag answer keys) | Ran: 219 passed, 0 failed, both times |
| `cargo test -p omegaq-editor` (Linux) | Ran: 30 passed, 0 failed |
| `cargo fmt --all --check`, and clippy with `-D warnings` on all four crates | Ran: clean |
| `cargo deny check` with the six new libraries | Ran: all four ok |
| Term bases: 11,000 TSV, CSV and TBX files, three in four of them damaged, each opened, searched, and changed three times (add, change, remove) | Ran: no crash. What was put in was read back as given, apart from tidying: spaces at the ends are cut, and line breaks, tabs and control characters become spaces |
| TBX changed in place: one entry changed, removed, added | Ran: the German term of the same entry, the comment, the DOCTYPE, the definition and the other entries all stayed |
| QA: 4,000 rounds of random source and translation pairs with tags, numbers, quotes, right-to-left text and emoji, a third of them with a damaged profile; AutoPick and LanguageTool answers on the same texts | Ran: no crash in QA or AutoPick; finding 2 in the LanguageTool answer |
| Tag rules, expressions of other programs, find and replace: 6,000 rounds | Ran: no crash. Replace never changed a tag. All 5,317 expressions that were converted are valid here |
| Spelling: 4,000 damaged dictionaries added | Ran: no crash, none slower than 0.1 s |
| Pixel limits: 5,000 damaged fonts, 6,000 damaged style files | Ran: no crash |
| QA with spelling, terms and pixel limits on the 11 real samples, with translations spoiled on purpose | Ran: no crash; 7,224 segments in 0.6 s, 80,000 segments in 3.6 s |
| A term base of 100,000 entries | Ran: opens in about 1 s, 3 ms to find the terms of a sentence, 0.6 s to add a term (1.5 s in TBX) |
| Hostile term files: an XML entity bomb, 5,000 levels of nesting, a line of 2 million cells, 2,000 expressions built to run for ever | Ran: read or refused, none over 0.2 s |
| A false LanguageTool server: numbers too big, broken answers, redirects to another server, very large answers | Ran: each handled or refused with a clear message; nothing over 10 MB is read |
| The PowerPoint sample with a chart, exported with every text marked | Ran: valid file, chart title, categories and series translated, LibreOffice made a PDF of it |

Not done:

- **The editor's window was never opened**, so the entry window, the QA window, the filter bar, sorting, find and
  replace on screen and AutoPick's list were not seen. Their logic in the core was tested.
- **Nothing ran on Windows.**
- **No real LanguageTool** was started; only a false server, and the project's own tests.
- The pixel widths were not compared with Java's by me; the project's own test does that and passes.

## Findings

### 1. A project file decides which term bases and fonts are opened (fix soon; Guido's decision)

**What happens.** The paths of a project's term bases are stored in the project file, and so is the font of each
text style. Both are followed wherever they point. A project from somebody else could point them at a network share
(`\\server\share\...`); Windows then contacts that server and offers it your login. A term base marked for new
terms is also written to when a term is added, so the path could name any `.tsv`, `.txt`, `.csv` or `.tbx` file of
yours. The editor reads the fonts on the window's own thread, so a font on a slow share would also freeze the window.

**How seen.** Ran: I changed the path of a term base inside a project file to a file in another folder, and
`omegaq qa` reported a term from it. A font given by its whole path in the styles was read and measured with.
The writing and the editor's part are read, not run.

**Where.** `crates/omegaq-core/src/terms/glossary.rs`, `bases_of` (line 252);
`crates/omegaq-core/src/limits/measure.rs`, `find` (the path as it is written, if it is a file); the editor reads
the fonts in `crates/omegaq-editor/src/limits.rs`, `load_measurer`.

**Suggested fix.** One decision for TMs, term bases and fonts together. For example: what is beside the project
opens by itself; anything elsewhere is listed and opened only after the person agrees once on that computer; network
paths never without asking.

### 2. A LanguageTool answer with numbers too big stops a debug build (when convenient)

**What happens.** An answer says where a problem is with two numbers, which are added. If both are as big as a
number can be, the addition overflows. A build made with `--release` goes on and gives a harmless result. A debug
build (`cargo run`, `cargo test`) stops with a panic.

**How seen.** Ran: 669 times in the damaged-answer run, always at the same line; against the false server the
release CLI carried on.

**Where.** `crates/omegaq-core/src/grammar.rs` line 193, `m.offset + m.length`.

**Suggested fix.** `m.offset.saturating_add(m.length)`.

**Test.** `a_grammar_answer_with_numbers_too_big`.

### 3. An own LanguageTool server can be taken for the public one (when convenient)

**What happens.** The public servers are refused by looking for their names anywhere in the address. A server of
your own called `languagetool.organisation.lan` has "languagetool.org" in it and is refused too.

**How seen.** Ran: `omegaq qa --languagetool http://languagetool.organization.lan:8081` answered that the public
server does not take texts from programs.

**Where.** `crates/omegaq-net/src/languagetool.rs`, `base_of` (lines 56 to 66).

**Suggested fix.** Compare the host name: equal to one of the three names, or ending in a dot and one of them.

**Test.** `an_own_server_with_languagetool_org_in_its_name` (in the file for `omegaq-net`).

### 4. Spelling suggestions are worked out on the window's thread (when convenient)

**What happens.** The suggestions for a word that is not known usually take under half a second, but grow with the
word: a German word of 42 letters took 1.7 s, and some long made-up words 2 to 3 s. The editor asks for them where
the window is drawn, so the window would stand still that long.

**How seen.** The times ran (the core alone, on an idle machine); that the editor asks on the window's thread is
read.

**Where.** `crates/omegaq-editor/src/spelling.rs` lines 68 and 210, `speller.guesses(...)`.

**Suggested fix.** Ask beside the window's work, as QA, the terms and LanguageTool already do, or stop looking for
suggestions for words over a certain length.

### 5. Spanish of Argentina: the "vos" forms are not known (when convenient; your call)

**What happens.** The es-AR dictionary does not know the forms after "no" (*no guardés*, *no volvás*,
*no cambiés*) or the commands with a pronoun at the end (*autenticate*, *activalos*). QA calls them spelling
mistakes.

**How seen.** Ran: I checked the 2,218 translations of Mozilla's Firefox for iOS in es-AR. 43 different words were
flagged. Four were real typos (*atajps*, *conexióney*, *pestañás*, *Mediodia*), which is the check working. Eleven
were "vos" forms: *guardés*, *volvás*, *cambiés*, *dejés*, *iniciés*, *navegués*, *visités*, *sincronicés*,
*reutilicés*, *Autenticate*, *Activalos*. The rest were mostly English terms of the trade (*cookies*, *proxy*,
*router*).

**Where.** The dictionary itself (`crates/omegaq-core/data/dictionaries/es-AR.*`), from the rla-es project.
`more.txt` beside it is where OmegaQ adds words that a dictionary lacks.

**Test.** `spanish_of_argentina_knows_the_forms_of_vos`.

## Small notes

- `omegaq terms-use` and `omegaq tm-use` store the whole path of the file even when it is beside the project, so
  the project cannot be moved or sent together with its term base or TM (ran). The editor stores only the name for
  a term base it makes itself (read).
- A term base of 100,000 entries holds about 350 MB of memory while it is open (ran). It is quick; it is only large.
- With 2% of the terms being patterns, finding the terms of a sentence in 100,000 entries takes 28 ms instead of
  3 ms (ran). Still fine for typing, since it runs beside the window.
- LanguageTool is only reached with `http://`, by design, so on a company network the translations travel
  unencrypted (read).
- The QA report guards its cells against spreadsheet formulas that start with `=`, `+`, `-` or `@`. A tab or a
  carriage return in front of one of those is the other known way in (read).
- `omegaq try --out FOLDER` still fails when the folder does not exist (ran; finding 10 of the first audit).

## What held up

- The rules of `CLAUDE.md` are kept in the new code too: the core has no network and starts no programs (both are
  in `omegaq-net`), there is no `unsafe`, every file has its SPDX line, and each dictionary keeps its licence text.
- Damaged text styles inside a project file give "The project file is damaged", not a crash.
- LanguageTool: redirects are refused, proxies are not used, answers are limited to 10 MB, and the program that
  OmegaQ starts listens only on this computer.
- Find and replace never touched a tag, and never replaced across one, in 6,000 random searches.
- A TBX file kept what OmegaQ does not use (a third language, comments, the DOCTYPE) when an entry was changed,
  removed or added.

## The test files

- `audit_module5.rs` goes in `crates\omegaq-core\tests\` (findings 2 and 5).
- `audit_module5_net.rs` goes in `crates\omegaq-net\tests\`, renamed to `audit_module5.rs` (finding 3).

Both are formatted and pass clippy. To run them:

    cargo test -p omegaq-core --test audit_module5
    cargo test -p omegaq-net --test audit_module5

All three tests fail on the current files. The first one fails only without `--release`, which is how it is meant
to be run. Finding 1 has no test because what should happen is a decision first, and finding 4 is about the window.
