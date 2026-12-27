# Audit of module 6 (review, views, packaging), 2026-12-26

Audited: `Documents\OmegaRust` as it was at 18:21 UTC, after "third part" of module 6 in `CLAUDE.md` (version 0.6.0).
That is 537 files, 99 of them new or changed since commit `167b272` (module 5, the newest on GitHub). My copy was
byte for byte the same as the folder. Everything ran on a separate Linux copy. Nothing in `Documents\OmegaRust` was
changed.

Since then the first two parts of module 7 were written (20:14 UTC, 44 files). They are **not** audited. The 14 files
that the findings below are about were still the same at 20:25 UTC, and the nine new tests build and fail against the
core as it was at 20:14.

## In short

Every check the project has passes. About 91,000 damaged or changed review files and stored tracked changes, and
420,000 tries at the inside of a tag, produced **no crash at all**. A review file that comes back as it went out
changes nothing, also after LibreOffice saved it anew. The faults are in what happens around a review file that
comes back. Seven findings:

1. **A review file of another language is taken** (finding 1). The Spanish file, taken while working on French, puts
   Spanish texts in the place of French ones. Nothing in the file is checked against the language.
2. **Undo after an XLIFF review file leaves the reviewer's texts behind** as drafts (finding 2).
3. **After Undo, the same review file is not taken again** (finding 3): its rows count as "changed here since".
4. **Excel cuts a translation longer than 32,767 characters**, and the cut text comes back as a change (finding 4).

Findings 5 to 7 are smaller: a slow case, six tag insides that break an Android or PO file, and what "Reject all"
does when two people changed the same word.

**The sixteen findings of the first two audits are all still open.** I ran their nine tests on these files: all nine
still fail. Finding 1 of the first audit (a document's name decides where a file is written) now also reaches the
review files: see the small notes.

One test file comes with this report: nine tests, one or two for each finding.

## What was run, and what was not

"Ran" means I ran it and saw the result. "Read" means I only read the code.

| Check | Result |
|---|---|
| `cargo test`, core, CLI, `omegaq-net` and the new `omegaq-pack`, debug and `--release` (with `samples/`) | Ran: 238 passed, 0 failed, 2 ignored, both times |
| `cargo test -p omegaq-editor` (Linux) | Ran: 36 passed, 0 failed |
| `cargo fmt --all --check`, and clippy with `-D warnings` on all five crates | Ran: clean |
| `cargo deny check` | Ran: all four ok |
| Tracked changes: 60,000 random histories of up to five changes by three people, with tags, emoji, right-to-left text. After each change: the text is the new one, the stored form reads back the same, every change lies inside the text. Then accept all, reject all, one person's only. And 60,000 damaged stored forms | Ran: no crash; accept all always right; reject all: finding 7 |
| Review files, all five kinds, with and without tag names and protection, on a real sample (Firefox for iOS) plus three small documents with tracked changes, highlights, comments and a locked segment: 2,292 segments | Ran: the file as it went out changes nothing (0 changed, 0 confirmed, project the same). One word changed in 556 texts: 555 taken right as drafts with a tracked change, the locked one left |
| The Word and Excel review files of that project saved anew by LibreOffice and taken back | Ran: nothing came back changed, as `DECISIONS.md` says |
| The review files opened with other tools (python-docx, openpyxl, lxml) | Ran: all open; every XML part is well-formed. Not checked against the XLIFF schemas |
| Review files coming back: 18,000 damaged ones (zip parts and raw bytes), 13,000 changed inside the texts as a reviewer or their program might (words taken out, doubled, tag names, Word's own insertions, deletions, highlights, line breaks, XLIFF codes) | Ran: no crash, none of the damaged ones slower than 0.1 s, the project file always sound. No tag came in that the segment does not have, no locked segment changed, the tracked changes always fit the text |
| Random work on a project, 36,000 steps (four seeds), now also with tracking on and off, accept and reject, highlights, review files out and back, and a view of all segments | Ran: the view always had every segment once, also after split, join and undo. The only fault is finding 2 |
| The inside of a tag: 420,000 random tries (60,000 texts in seven formats), and 32 chosen ones through to the exported file, the Android ones checked with a strict XML program | Ran: no crash; what must not go in (`<b><c>`, `<script>`, another element) is refused, also when put there by force. Finding 6 for six that are taken |
| Long texts: a tracked text of 30,000 words changed twice; review files of 3,000 and 6,000 segments | Ran: 0.3 s per change; files made and read in under 0.1 s, taken in 0.2 s. Finding 5 for one case |
| Project files of the first audit (version 3) and of module 5 (version 5) opened with this program | Ran: both open, become version 7, and work |
| `omegaq-pack` on Linux (debug profile): archive made, unpacked, `install.sh` and `install.sh --remove` in an empty home folder | Ran: works; no library missing; 25 libraries come without a licence text and the file says which |
| `omegaq review-out` and `review-in` from the command line | Ran |
| The tests of the first two audits on these files | Ran: all nine still fail (`a_grammar_answer_with_numbers_too_big` only without `--release`, as before) |
| The Windows installer (`windows.nsi`), `release.yml`, the portable version on Windows | **Read only.** NSIS and GitHub Actions do not run here |
| The editor's windows: panes, layouts, keys, the views page, the tag box, the changes pane | **Read only**, apart from the editor's own 36 tests. I cannot see the editor on Linux |
| Word and Excel themselves | **Not tried.** Only LibreOffice and the libraries above |

## Findings

### 1. A review file of another language is taken (fix soon)

**What happens.** A project has Spanish and French. The Spanish review file is taken while French is the language at
work (in the editor: dropped on the window or chosen with *Import review file*; on the command line: `--to fr`).
The Spanish texts become drafts of the French segments, with tracked changes.

**Why.** A row is found by its key, `OQ1-<segment>-<version>-<source>`. The segment and its source are the same in
every language. Only the version number can differ, and it is the same in both languages when both were worked on
the same way. `About.target` is written into the file but never read back.

**Seen.** Ran. 300 segments, each confirmed once in Spanish and once in French: all 300 French texts were Spanish
afterwards (Word file). On the Firefox sample, where Spanish came with the file and so has other version numbers: 58
of 2,276. Undo brought the French back in both cases.

**Fix.** Put the language in the key, or read the language that the file states and refuse another one
(`review/mod.rs`, `project/review.rs` `take_review`). A file without it (made by 0.6.0) can be asked about.

**Test.** `a_review_file_of_another_language_changes_nothing`.

### 2. Undo after an XLIFF review file leaves the reviewer's texts (fix soon)

**What happens.** An XLIFF review file comes back with a changed text in a segment that has a state (`translated`,
`reviewed`, `final`). As decided, the state confirms the segment for who imports. Undo then takes back the
confirmation but not the text: the reviewer's text stays as a draft with its tracked change. A second Undo goes on
to the change before. `take_review` promises "one change that can be taken back".

**Why (read).** `project/review.rs`, `take_row`: `self.confirm(...)` records its own step inside the one that
`take_row` keeps with `self.keep(undo)`. When they are undone, the state before the confirmation (the draft) is put
back last.

**Seen.** Ran, with XLIFF 1.2, 2.0 and 2.2, and again in every random run. Word and Excel files have no states
and are undone right.

**Also.** Highlights are not part of Undo. After a Word review file is taken and undone, a highlight that was on a
changed word is on another place or gone. Small, but it is the same promise.

**Test.** `an_xliff_review_file_is_one_change_to_take_back`.

### 3. After Undo, the same review file is not taken again (fix soon)

**What happens.** A review file is taken. The change is undone, for example because it was taken under the wrong
name or role. The same file is taken again: nothing happens, and each changed row is listed as "changed here since
the file was made".

**Why.** Taking a row adds one to the segment's version. Undo puts the texts back but not the version, so the key in
the file no longer fits.

**Seen.** Ran, with Word and Excel files.

**Fix.** Put the version back on Undo. Or compare with what the file went out with, not only with a number: a
segment whose text is again the one of the file was not changed.

**Test.** `a_review_file_is_taken_again_after_undo`.

### 4. Excel cuts a long translation, and the cut text comes back (when convenient)

**What happens.** An Excel cell takes 32,767 characters, so `review/excel.rs` (`cell`, line 65) writes no more. When
the file comes back, also untouched, the cut text is another text than the translation: it becomes a draft and the
rest is shown as taken out.

**Seen.** Ran: a translation of 82,889 characters was 32,767 afterwards. The other four kinds brought it back whole.
Rare: it needs a segment of about 5,000 words, which paragraphs as segments or a table cell can give.

**Fix.** Do not write such a row, or mark it so that it is not read back, and say so.

**Test.** `a_long_translation_comes_back_whole_from_excel`.

### 5. A review file whose rows were changed here since is slow (when convenient)

**What happens.** For each row that is "newer here", `place_of` (`project/review.rs`) reads all documents and all
segments of the document, to say its number. With many such rows that is four times the time for twice the rows.

**Seen.** Ran: 3,000 rows 33 s, 6,000 rows 156 s (release). The editor does this on the window's thread
(`reviewing.rs` line 191), so the window stands still. It happens when a file comes back after something was done
to the whole document meanwhile: a replace, a pre-translation, *Accept in document*. With finding 3 it also
happens when a big file is taken a second time after Undo.

**Fix.** Work out the numbers once, for all rows.

**Test.** `a_review_file_whose_rows_are_newer_here_is_read_quickly` (compares 250 rows with 1,000).

### 6. Six tag insides that break the file are taken (when convenient)

**What happens.** `formats/inside.rs` lets a tag's inside change "only so that the file stays whole". These pass
for an Android file and make it one that an XML program refuses:

- `<a href="&#0;">` and `<a href="&#xD800;">`: characters that XML does not have.
- `<a href="&#+5;">` and `<a href="&#x+41;">`: Rust reads `+5` as a number, XML does not.
- `<a q:a="1">`: a prefix that nothing declares.
- `<a href="y"` + U+2028 + `id="1">`: a space that Rust counts as one and XML does not.

In a PO file a placeholder may become any text. One that starts with a backslash is written as it is, as if it were
an escape of the file (`formats/po.rs`, `escape`, line 284): `\` gives `msgstr "Copy \ now"`, and `\` as the last
thing of a text would escape the closing quote.

**Seen.** Ran, through to the exported file; lxml refused the six Android files. OmegaQ itself reads them all again.
A translator has to type these on purpose or by a slip, so this is not urgent.

**Fix.** In `references_are_whole`: digits only, and a character that XML has. Refuse a prefix other than `xml:`
that the old tag did not have. Between attributes take only the spaces that XML has. For PO: escape a changed code like
text unless it is one of the file's own escapes.

**Tests.** `a_changed_tag_keeps_an_android_file_whole`, `a_changed_placeholder_keeps_a_po_file_whole`.

### 7. "Reject all" can leave changes (your call)

**What happens.** Ana adds a word, Ben takes it out. Rejecting all changes rejects Ben's taking out, so Ana's word
is back, as a change still to decide on. The text is not the one before the changes, and changes are left. A second
"Reject all" finishes it. Word gives the first text at once.

**Seen.** Ran: in 24,160 of 60,000 random histories one pass was not enough. Repeated until none were left, the
result was always the text before. Accepting all is always right in one pass.

**To decide.** Whether *Reject in segment* and *Reject in document* should go on until nothing is left
(`tracked.rs`, `decide`). If the way it is now is meant, the test goes, and the editor should say that changes are
left.

**Test.** `rejecting_all_changes_brings_back_the_text_before`.

## Small notes

- **Review files are written wherever a document's name points** (ran). This is finding 1 of the first audit again:
  with `../../../x` as a document's name in a project file, `omegaq review-out` wrote `x (es).docx` three folders
  up, and with `/tmp/x` it wrote there. `omegaq-cli/src/reviewing.rs` line 38 and `omegaq-editor/src/work.rs` line
  1126; a view's name goes through `for_file`, a document's does not. One fix where names come in covers all.
- **A text that is not in composed form comes back changed from XLIFF** (ran): `e` + U+0301 came back as `é` and
  counted as a reviewer's change. Documents are composed when they are read; what is typed or pasted is not.
- **`Project::highlight` stops the program** when the part ends inside a letter and touches a highlight that is
  there (ran; `project/highlights.rs` line 59). The editor does not ask for such a part. Test:
  `a_highlight_inside_a_letter`.
- **An Excel sheet may not be called "History"** (read; a rule of Excel, not tried there). The sheet has the
  name of the document or view. Other awkward names are tidied well: too long, with `[ ] : * ?`, with quotes, empty.
- **`omegaq-pack --out X` removes `X/windows` or `X/linux` whole** before it starts (read; `main.rs`). Fine for
  `dist`, a surprise for another folder that has one of those.
- **`tools\pack.cmd` writes `dist` inside `Documents\OmegaRust`**, which Synology syncs: over 100 MB each time.
  `dist/` is in `.gitignore`, so Git is fine.
- **`release.yml`** (read): the actions are pinned by tag, not by commit, as in `ci.yml`. NSIS comes from
  Chocolatey without a version when the runner has none. No list of checksums goes with the files. Not signed, which
  `CLAUDE.md` has as open.
- **A project file of an older version is changed in place** when opened, in one transaction, without a copy
  beside it (ran). After that an older program does not open it, as decided.
- **In HTML any attribute may be added to a tag**, `onclick` too (ran). That is the translator's right as the text
  is; the QA check *Changed tags* is there for the reviewer.

## What held up

- No crash in about 91,000 damaged or changed files and stored forms, 420,000 tag insides and 36,000 random steps.
- What is tracked always fits the text; a refused change changes nothing; the project file passes its own check
  after every step.
- A review file never brought in a tag that the segment does not have, never changed a locked segment, and never
  wrote over a segment that was changed since the file was made.
- Tag names in review files, typed tag-like text (`<x>`, `&amp;`, `]]>`), right-to-left text, emoji and double
  spaces all came back as they went out.
- Views follow split, join and undo.
- The installer script removes its own files one by one and never a whole folder.
- `release.yml` passes the tag and names through the environment, not into the script text.

## The test file

`audit_module6.rs`, nine tests, goes in `crates/omegaq-core/tests/`. It is formatted and passes clippy. Every test
fails until its finding is fixed, so move a test in together with its fix.

    cargo test -p omegaq-core --test audit_module6

It takes about 3 seconds with `--release` and 11 without.
