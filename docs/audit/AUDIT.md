# Audit of OmegaQ in Rust, 2026-12-26

Audited: commit `e60731e` ("XLIFF 2, bold as it looks, pseudo-translation, export choice, line breaks as tags").
The 415 files in `Documents\OmegaRust` were byte for byte the same as that commit on GitHub when I started.
Everything ran on a separate Linux copy. Nothing in `Documents\OmegaRust` was changed.

**The folder has moved on since.** While the audit ran, the first half of module 5 (term bases, QA) was written into
the folder: 52 files changed at 04:07 UTC. That new code is not audited. I looked in the current files for findings 1 to
7, 9 and 10: the code in question is still there. The line numbers in this report are those of commit `e60731e`; in the current files
some are three lines further down.

## In short

The code is in good shape for its age: every check the project has passes, and 157,500 deliberately damaged files
produced no crash in the file readers. I found eleven things worth fixing. Three of them I would fix before the
program is used on files or projects that come from other people:

1. **Export can write a file anywhere on the computer** if the project file was tampered with (finding 1).
2. **A plain text file with thousands of lines and no empty lines between them** makes the program very slow, then
   uses all the memory and is closed by the system (finding 2).
3. **A TMX file whose first line has unusual quotation marks closes the program** (finding 3). It is a one-line fix.

A test file comes with this report: `audit_regressions.rs`. It has one test for each of findings 1, 2, 3, 4, 7 and 9.
All six fail on the current code and should pass once the finding is fixed.

## What was run, and what was not

"Ran" means I ran it and saw the result. "Read" means I only read the code.

| Check | Result |
|---|---|
| `cargo test`, core and CLI, debug | Ran: 158 passed, 0 failed |
| `cargo test --release`, core and CLI (the whole comparison with the Java answer key, with `samples/`) | Ran: 158 passed, 0 failed |
| `cargo test -p omegaq-editor` (Linux) | Ran: 27 passed, 0 failed |
| `cargo fmt --all --check` | Ran: clean |
| `cargo clippy --all-targets -- -D warnings`, all three crates | Ran: clean |
| `cargo deny check` (licences, known security holes, sources) | Ran: all four ok; 46 warnings, all about a library that comes in two or three versions |
| The million-entry TM test (`big_tm`) | Ran: passed; half of the searches under 2.3 ms, 35 MB held |
| Damaged files: 26 sample files, two runs with new damage each time, 157,500 files in all | Ran: no crash, no hang. More kinds of damage than the project's own test, with the same overflow and internal checks switched on |
| Round trips: 57 awkward translations (quotes, backslashes, `&<>`, line breaks, YAML and JSON special words, control characters) written into every unit of 26 sample files and read back | Ran: one real fault (finding 9); the rest came back as written or differ by design |
| Random work on a project: 12,400 steps of drafts, confirmations by three roles, locks, joins, splits and undo, in two languages | Ran: the file stayed sound after every step, no source text lost, undo always restored the earlier state, reopening gave the same project, export always worked |
| TMX import, 15,000 damaged files; 75,000 random patterns; 15,000 random sentence-rule files | Ran: one crash (finding 3), nothing else |
| The four real Office samples exported with every segment translated | Ran: every XML part well formed, same parts in the same order, opened by three independent libraries with the same paragraphs, tables, formulas, slides and shapes, and LibreOffice turned all four into PDF |
| Very large and hostile files (34 files: deep nesting, entity bombs, a ZIP bomb, a million rows) | Ran: findings 2, 6, 7 and 8 |

Not done:

- **The editor's window was never opened.** Only its logic without windows was tested.
- **Nothing ran on Windows.** Finding 5 and two of the small notes are about Windows and come from reading the code.
- The exported Office files were not opened in Microsoft Office, memoQ or Phrase.
- The vendored toolkit (`vendor/gpui-base`) was not reviewed.

## Findings

### 1. Export can write outside the project folder (fix first)

**What happens.** A document's name is stored in the project file and becomes the name of the exported file. Nothing
checks it. If the stored name is `..\..\something` or a whole path such as `C:\...`, Export writes there. The
content of the file is also whatever the project file holds. Someone who sends you a prepared `.omegaq` file could
so place a file of their choice anywhere you can write, for example in the Windows start-up folder.

**How seen.** Ran, with the CLI: I changed a document's name inside a project file to `../../escaped-by-export.txt`
and then to an absolute path. `omegaq export` and `omegaq pseudo` wrote both files outside the project folder.
The editor builds the path the same way (read, not run). Its plain Export command writes without asking.

**Where.** `crates/omegaq-cli/src/commands.rs` lines 504 and 566; `crates/omegaq-editor/src/work.rs` lines 535 to 538
and 606; `crates/omegaq-editor/src/editor.rs` line 1221. `Project::add_document`
(`crates/omegaq-core/src/project/documents.rs` line 51) takes any name.

**Suggested fix.** In the core: `add_document` refuses a name that is not a plain file name, and one function gives
the export file name of a document, refusing anything with a folder, a drive or `..` in it. The CLI and the editor
use only that function.

**Test.** `a_document_name_is_only_a_file_name`.

### 2. Many sentences in one paragraph: slow, then out of memory (fix first)

**What happens.** A plain text file is one paragraph until an empty line. A file with one sentence per line and no
empty lines is therefore a single paragraph with thousands of segments. Each segment then costs as much as the whole
paragraph is long, so the cost grows with the square of the size.

| One paragraph of | Result |
|---|---|
| 2,000 lines (56 KB) | 0.2 s, 16 MB |
| 8,000 lines (226 KB) | 3.8 s and 264 MB, for import, for export, and again just to list the segments |
| 20,000 lines | 45 s |
| 45,000 sentences (1 MB) | 5.5 GB of memory, then closed by the system |
| 250,000 short sentences (1 MB) | stopped after 112 s: "database or disk is full" |

The same 8,000 lines as separate paragraphs take 0.1 s and 18 MB. The editor reads the whole list when a document is
opened and after a join, a split, an undo or a pre-translation (read, not run), so each of those would take that long.

**How seen.** Ran, with the CLI and the test.

**Where.** `crates/omegaq-core/src/project/read.rs`, `select` (lines 127 to 150): the query brings the unit's whole
source text along on every segment row. `Text::slice` (`crates/omegaq-core/src/text.rs` line 153) also counts the
tags from the start of the text for every segment.

**Suggested fix.** Read each unit's text once, in a query of its own, and keep it out of the segment rows.

**Test.** `a_long_paragraph_is_read_quickly`.

### 3. A TMX file with unusual quotation marks closes the program (fix first, one line)

**What happens.** If the first line of a TMX file has anything other than a plain `"` or `'` right after
`encoding=`, the import stops with a panic. Curly quotes from a word processor do it:
`<?xml version="1.0" encoding=“UTF-8”?>`. So does any damaged byte in that place.

**How seen.** Ran: `omegaq tm-import` ended with a panic and exit code 101. It is the only crash the damaged-file
runs found.

**Where.** `crates/omegaq-core/src/tm/tmx.rs` line 95, `value[1..]`: it assumes the quotation mark is one byte long.
The same pattern in `face.rs` line 152 and `html.rs` line 289 is safe, because those check for `"` or `'` first.

**Suggested fix.** Take the quote only if it is `"` or `'`, as `face.rs` does.

**Test.** `a_tmx_file_with_other_quotation_marks`.

### 4. A CSV table exported with two languages can come out scrambled (fix soon)

**What happens.** The separator of a CSV file (`,` `;` or tab) is guessed from its first line each time the file is
read, and is not kept with the document. When a table is exported with several languages, the second language is
written into the output of the first. If the first language's translation put more `;` than `,` into the first line,
the second pass reads the file with the wrong separator and writes into the wrong places.

**How seen.** Ran, with the CLI. A table without headings, `Hello,,` and `Bye,,`, Spanish
`Hola; qué tal; todo bien; sí` and French `Salut`, exported with `--together`, gave:

    Hello,Hola; qué tal;Salut; sí,
    Bye,Chau,;;Au revoir

Part of the Spanish text was overwritten by the French. It needs a table whose first row is a text, so tables with a
heading row are not affected.

**Where.** `crates/omegaq-core/src/formats/table.rs`, `separator` (line 489) and `delimited` (line 512).
`Table::separator` exists, but `Format::settled` (`formats/mod.rs`) does not fill it.

**Suggested fix.** `settled` stores the separator it found, as it already does for the encoding and the columns.

**Test.** `the_separator_of_a_table_stays_the_same`.

### 5. A project file can make the program open any path as a TM (fix soon; Guido's decision)

**What happens.** The paths of a project's TMs are stored in the project file. When the project is opened, each one
is opened for reading and writing, wherever it points. A project from somebody else could point to a network share
(`\\server\share\tm.omegatm`). Windows then contacts that server and offers it your login, which is a known way to
steal Windows passwords. Confirmed translations would also be written into whatever TM the path names.

**How seen.** Read, not run. TMs "wherever one likes" is a decision in `DECISIONS.md`, so the paths themselves are
intended. The gap is that a received project is trusted as much as one's own.

**Where.** `crates/omegaq-core/src/tm/shelf.rs`, `memories_of` (lines 352 to 360); `Memory::open`
(`tm/memory.rs` line 298); the editor calls it in `work.rs` line 669.

**Suggested fix.** A decision is needed. One option: a TM beside the project opens by itself; a TM elsewhere is
listed and opened only after the person agrees once on that computer; network paths are never opened without asking.

### 6. A small Word file can ask for more memory than the computer has (when convenient)

**What happens.** A package may unpack to 1 GB before it is refused. A 3.3 MB `.docx` whose text part unpacks to
980 MB passes that limit, and reading it then needs several times as much.

**How seen.** Ran: with memory capped at 4 GB the program was closed for lack of memory after 3.6 s.

**Where.** `crates/omegaq-core/src/formats/package.rs` line 15, `MOST = 1 << 30`.

**Suggested fix.** A much lower limit for one part (real Word text parts are rarely over 50 MB), checked against the
size the package declares before unpacking.

### 7. A JSON file with tens of thousands of keys is slow (when convenient)

**What happens.** In a flat JSON file every key is a field of its own, and each one is looked up in a list of all of
them. 10,000 keys take 0.3 s, 20,000 take 1.8 s, 40,000 take 10 to 15 s, 80,000 take 42 s. A JSON file made of
records, with the same number of texts, takes 0.6 s.

**How seen.** Ran.

**Where.** `crates/omegaq-core/src/formats/fields.rs` lines 56 to 62, `Fields::role`: a search through a list.

**Suggested fix.** Look the roles up in a map.

**Test.** `a_json_file_with_many_keys_is_read_quickly`.

### 8. Other files that take very long (when convenient)

All ran. None crashed, and none of these are files people normally have, but each can freeze the import:

- A PO entry with 50,000 placeholders: not finished after 150 s.
- An HTML paragraph with 50,000 inline tags: 15 s; with 100,000 tags inside each other: not finished after 150 s.
- A CSV row with a million columns: not finished after 100 s.
- Writing translations into a Word file grows with the square of its size: 12,500 paragraphs 0.5 s, 25,000 1.6 s,
  50,000 7 s. Import and an export with nothing translated stay quick.

A limit on tags per text and on columns per row would turn the first three into a clear refusal.

### 9. Phrase files: a backslash right before a tag loses the tag (when convenient)

**What happens.** In a Phrase file `\{` means "this brace is text". A translation that ends in `\` right before a
tag is written as `\{1}`, and read back the tag is gone and `{1}` is text.

**How seen.** Ran. `C:\folder\` followed by three tags came back with two.

**Where.** `crates/omegaq-core/src/formats/phrase.rs`, `escaped` (lines 317 to 335): it looks at each piece of text
alone and does not see the tag that follows.

**Test.** `a_backslash_before_a_phrase_tag`.

### 10. `omegaq try --out FOLDER` fails when the folder does not exist (when convenient)

Ran: "No such file or directory". `export` and `pseudo` make the folder; `try` does not.

### 11. On GitHub the comparison with the Java version does not run (worth knowing)

Read. `samples/` is not in Git, and the answer-key tests end at once, as passed, when it is missing. A green check
on GitHub therefore says nothing about the comparison with the Java version. It only runs where `samples/` is, as it
did here. The 13 places print "skipped", but nobody sees that in a green run.

## Small notes

- XLIFF 1.2, exporting into another language than the file's: an emptied target keeps `xml:lang="xx"` of the old
  language (ran; cosmetic).
- Two documents whose names differ only in capitals (`A.po`, `a.po`) are both accepted and would be exported to the
  same file on Windows (read).
- After a crash, `omegaq try` leaves its temporary project, with the document's whole content, in the temp folder
  (ran).
- `set_locked` takes no role, so the core lets any role lock, also LQA (read; the editor may already prevent it).
- The Spanish stop-word list names its source and licence (Snowball, BSD-3-Clause). BSD also asks for the copyright
  notice itself; a third-party notices file before the first release would cover it.
- The CI workflow pins its actions by version tag, not by commit hash.
- The project file uses a journal file beside it while open, and `DECISIONS.md` says not to sync it then.
  `Documents` is synced by Synology Drive, and a new project goes beside its first document, so projects will often
  be in a synced folder (not tested).

## What held up

- Every rule in `CLAUDE.md` that a tool can check is kept: no `unsafe`, no `unwrap`, `expect` or `panic` outside
  tests, every file has its SPDX line, and code taken from OmegaT keeps its notices.
- The project file is opened defensively: a received file cannot run functions or break its own structure.
- XML entity bombs and outside entities are not expanded. Deep nesting is refused cleanly in XML, JSON and YAML.
- "What nobody translated stays as it was, to the last byte" held in every run, also for damaged files.

## The test file

`audit_regressions.rs` goes in `crates\omegaq-core\tests\`. It is formatted and passes clippy. To run it:

    cargo test --release -p omegaq-core --test audit_regressions

On the current code all six tests fail, the two speed tests after about 45 s each. The TM-path, ZIP-bomb and other
speed findings have no test, because what should happen is a decision first.
