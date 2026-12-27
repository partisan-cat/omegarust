# Audit of module 7, first and second part, 2026-12-27

Audited: `Documents\OmegaRust` as it was at 03:24 UTC on 27 December; the last change was at 20:14 UTC on the 26th.
That is the first two parts of module 7 as `CLAUDE.md` has them: rules of one's own for cutting, the page of the
project (progress, later languages, documents renamed, removed, put back), weighted words, the library, templates
and the new project. 543 files, 44 of them new or changed since the audit of module 6. My copy was byte for byte the
same, apart from two files that belong to your computer (`.git` and `.cargo/config.toml`). Everything ran on a
separate Linux copy. Nothing in `Documents\OmegaRust` was changed.

**Module 7 is not finished in the folder.** `CLAUDE.md` says: "Next in module 7: the page of the library with
editors for TMs and term bases, then the dashboard." Those are not there yet and are not audited.

**A new batch came while I was testing** (03:56 UTC on the 27th, 29 files, "from Guido's tests": one rule for both
halves of a tag pair, Find in more places, Undo for drafts, earlier roles). It is **not audited**. On it I only ran
the project's checks (formatting, clippy on core and CLI, all tests: 256 and 39 pass), the tests of all four
audits, and 24,500 random steps on a project. Two things follow:

- All seven findings below hold on the new files too: the eight tests still fail.
- **Finding 2 of module 6 is fixed** by the new Undo: after an XLIFF review file, one Undo brings back what was
  there. Its test, `an_xliff_review_file_is_one_change_to_take_back`, passes now and can move in. The random steps
  found nothing else.

## In short

Every check the project has passes. About 100,000 random rule sets and templates, 400 cases of a language that comes
later, and 51,000 random steps on the page of the project produced **no crash**, and the project file passed its
own check after every step. A language that comes later gives exactly what it gives when it is there from the
start. Seven findings, two of them worth fixing soon:

1. **A template can fill, confirm and lock poor matches** (finding 1). The command line takes match rates from 50
   to 102 and the form offers 60 to 102, but a template file is not checked. With 1 in it, a new project confirmed
   and locked "Keep all files on the server now." with the translation of "Delete all files from the server now."
2. **Several languages added at once, one of them refused: the open project believes it has the others**
   (finding 2). They have no segments and cannot be added again until the project is closed and opened.

Findings 3 to 7 are smaller: a review file of a removed document, library files remembered by their full path,
templates and their file names, a template that forgets an SRX file, and `omegaq new` leaving half a project.

**Of the 23 findings of the first three audits, 22 are still open.** I ran their 18 tests: all 18 fail on the files
of 20:14, and 17 on the new batch (see above). `can_be` in `project/home.rs`, which now checks a document's new
name, would close most of finding 1 of the first audit if a document that comes in went through it too.

One test file comes with this report: eight tests.

## What was run, and what was not

"Ran" means I ran it and saw the result. "Read" means I only read the code.

| Check | Result |
|---|---|
| `cargo test`, core, CLI, `omegaq-net` and `omegaq-pack`, debug and `--release` (with `samples/`) | Ran: 252 passed, 0 failed, 2 ignored, both times |
| `cargo test -p omegaq-editor` (Linux) | Ran: 39 passed, 0 failed |
| `cargo fmt --all --check`, and clippy with `-D warnings` on all five crates | Ran: clean |
| `cargo deny check` with the new library `dirs` | Ran: all four ok |
| Rules of one's own: 80,000 random sets (ready-made ones, typed and written texts with control characters and XML signs, regular expressions made to be slow or wrong). Each: checked, written as SRX and read again, used to cut eight texts; 2,600 of them brought into a project with a document and asked back | Ran: no crash, none slower than 0.9 s. A set is taken exactly when each rule passes its check. No text was lost between segments. "Split after" a typed text always cut right after it. The project gave every set back as it was |
| A language that comes later: 400 cases. Each of 50 files (the 25 of the answer key, the 12 samples, and 13 tables and files with repeated keys made for this) in a project with one language and the other added later, against a project with both from the start; both orders, sentences and paragraphs | Ran: the later language's segments and both exports are the same in every case. The first language's export does not change when the second comes. The only difference is the decided one: what a file gives "the project's only language" stays with that language |
| The page of the project: 51,000 random steps (four seeds): translate, rename (26 names, good and bad), remove, put back, delete for good, add a document, add a language, undo, views, split, join, close and open | Ran: no crash; the project file always sound; a refused step never changed anything; closed and opened it was the same. What it found is in findings 3 and the small notes |
| Templates: 19,000 changed ones, 3,100 of them read and used for a new project, in a library that also has files that are not TMs, an empty one, a folder with a TM's name, damaged small files | Ran: no crash, none slower than 0.2 s. Nothing was written outside the library; names with `/`, `..`, `con` were tidied. A template made from the project again, saved and read, was the same |
| A document deleted for good | Ran: after the project is closed, its text, its translation, its comment and its name are nowhere in the file |
| A larger project (6 documents, 180,000 segments, 36 MB): remove, delete for good, add a language | Ran: 0.0 s, 0.4 s, 0.1 s. A library of 300 TMs: listed in 0.03 s |
| Project files of version 7 opened with this program | Ran: opens, becomes version 8, works |
| `omegaq new` with files and a template, `save-template`, `add-language`, `import --split…`, `analyse --weights` | Ran |
| The tests of the first three audits | Ran: all 18 fail on the files of 20:14; 17 on the batch of 03:56 |
| The editor's new pages: the form of the new project, the cutting box, the page of the project, weights | **Read only**, apart from the editor's own 39 tests. I cannot see the editor on Linux |
| Anything on Windows | **Not run.** `tools\check-all.cmd` has not been run yet |

## Findings

### 1. A template can fill, confirm and lock poor matches (fix soon)

**What happens.** A template has `pretranslate` with `lowest` and `confirm_from`. They are used as they are
(`library/template.rs`, `filling`, line 57). `omegaq pretranslate --lowest 1` is refused: "It goes from 50 to 102".
The form of the new project offers 60 to 102 for filling and 100 to 102 for confirming, but keeps another value
that a template brought, and no step of the form has to be seen (read: `wizard.rs`, lines 92 and 961).

**Seen.** Ran, on the command line. A template with `{"lowest":1,"confirm_from":1,"lock":true}` and a TM with two
entries: of four sentences three were filled, confirmed for the translator and locked, among them "Keep all files
on the server now." = "Borrar todos los archivos del servidor ahora." and "Open the window." = "Abrir la puerta."
Nothing wrong went into the TM.

**Why it matters.** The library "may be shared", and a template is a text file. One wrong number, typed or meant,
gives every new project confirmed and locked segments that nobody translated.

**Fix.** Check the two numbers where a template is read, or bring them into the allowed range in `filling`. The
same range in the three places would be best.

**Test.** `a_template_fills_from_no_less_than_the_program_allows`.

### 2. Several languages at once, one refused: the open project believes it has the others (fix soon)

**What happens.** On the page of the project somebody types `fr, es` where Spanish is there already, or `fr, en`
where English is the source. The message says what is wrong, and nothing is added to the file, which is right. But
the open project now lists French: with no segments, and "The project is translated into fr already" when it is
added by itself. Closing and opening the project puts it right.

**Why (read).** `Work::add_languages` (`omegaq-editor/src/work.rs` line 231) and the command line do all languages
in one `together`. `add_language` (`project/home.rs` line 174) takes its language out of the list in memory only
when it fails itself. When a later one fails, `together` takes back the file, and the earlier ones stay in the
list.

**Seen.** Ran, with the editor's own line: after `fr, en`, `de, es` and `it, it` the project said it had fr, de
and it; `segments` gave none; opened again it had only Spanish. On the command line it does not show, because the
program ends.

**Fix.** Put the list back when `together` fails, or read it from the file again.

**Test.** `languages_that_were_refused_together_are_not_there`.

### 3. A review file of a removed document is taken (when convenient)

**What happens.** A document goes out for review, is removed from the project, and the review file comes back.
The message is "2 changed". The changes went into the removed document, which nobody sees. If the same file was
added again meanwhile, it has other segments, and the reviewer's work is not in it.

**Seen.** Ran. The 51,000 random steps showed the same from another side: a removed document's segments can still
be translated by their numbers, so a document put back was not always as it was removed.

**Fix.** Count the rows of a removed document as not there, and say so: "2 rows are of a.txt, which was removed".

**Test.** `a_review_file_of_a_removed_document_changes_nothing`.

### 4. Library TMs and term bases are remembered by their full path (when convenient; goes with an open decision)

**What happens.** A new project gets `/home/…/lib/tm/p5-TM-es.omegatm` written into it (`attach` in
`library/template.rs`, line 346). On another computer, or after the library folder is moved or chosen anew in the
options, the project does not find its TMs.

**Seen.** Ran. With the library moved, `omegaq matches` said only "No match from 60% on." and nothing about the
TM. `omegaq confirm` said "There is no TM …" and confirmed.

**To decide.** This belongs with finding 5 of the first audit and finding 1 of module 5 (which TMs, term bases and
fonts a project file may open by itself). A project that remembers "the library's `tm/p5-TM-es`" and not a path
would find it wherever the library is, and could not be pointed at a file somewhere else.

### 5. Templates and their file names (when convenient)

**What happens.** Templates are listed by the name inside the file and saved and deleted by a file name made from
that name (`library/mod.rs`, lines 203 to 238).

- A template that a colleague put there as `from-a-colleague.json` with the name "House style" is listed, but
  **cannot be deleted**: the program looks for `House style.json`. The message says "could not be written".
- Saving a template called "House style" then makes a second one. The list has two of that name.
- "Games: mobile", "Games/ mobile" and "Games? mobile" are one file, `Games_ mobile.json`. Each one saved takes the
  place of the one before, and nothing says so.
- A file with only `{}` or `[]` in it is listed as a template without a name.

**Seen.** Ran, all four.

**Fix.** Keep the file of each template that was read, and delete and save by that. Ask before a save writes over
a template of another name. Leave out a file without a name.

**Tests.** `a_template_is_deleted_whatever_its_file_is_called`, `two_templates_do_not_share_a_file`.

### 6. A document cut with an SRX file says "the usual rules" (when convenient)

**What happens.** `omegaq import --rules FILE.srx` cuts a document by the person's SRX file. Asked how it was cut,
the project answers with empty rules of one's own, which means the usual sentence rules (`project/documents.rs`,
`cutting`, line 250). A template made from the project has those, and the next project is cut in another way.
Only the command line can bring in an SRX file, so few will meet this.

**Seen.** Ran: a document cut at semicolons by an SRX file gave the same answer as one cut by the usual rules.

**Fix.** A third answer for "by an SRX file", and a template that keeps the file or says that it cannot.

**Test.** `a_document_cut_by_an_srx_file_does_not_say_the_usual_rules`.

### 7. `omegaq new` with documents leaves half a project (when convenient)

**What happens.** `omegaq new p.omegaq a.txt b.bin --from en --to es`: the second file is refused, and `p.omegaq`
is there with the first one in it. The same command again says "There is already a file p.omegaq".

**Seen.** Ran. The editor does it right: `Work::create` removes the project file when a document cannot be read
(read).

**Fix.** The same in `new` of `omegaq-cli/src/commands.rs` (line 188).

## Small notes

- **Progress includes removed documents** (ran; `project/home.rs`, `stands`, line 129). The editor adds up only the
  documents that are there, so it does not show. The dashboard, which comes next, may add up all. Test:
  `progress_is_of_the_documents_that_are_there`.
- **A view keeps the segments of removed and deleted documents** (ran). The editor shows only those that are
  there. The page of views counts them all for "segments" and "% done" until the view is renewed (read;
  `views.rs` line 621).
- **A document that comes in is not checked like a new name** (ran). `rename_document` and `put_back_document`
  refuse a name that another document has in other capitals; `add_document` takes `a.txt` beside `A.TXT`, which
  is one file on Windows. Test: `a_new_document_is_refused_like_a_new_name`.
- **A new name may be `con.txt` or `.txt`** (ran). `files::file_name` knows the names that Windows keeps for
  itself; `can_be` does not.
- **A removed document cannot come back while another one has its name**, and cannot be renamed while it is out
  (ran). The other one has to be renamed first; the message could say so.
- **The library is in `Documents` unless another folder is chosen** (read). On many Windows computers that is
  OneDrive, on yours Synology Drive: TMs that are open would be synced while they are written. The first audit had
  the same note for the project folder.
- **A template can bring text styles with fonts** (read). That is finding 1 of module 5 again, now from a shared
  folder.
- **`omegaq import --paragraphs --split line`** says "omegaq import has no option --split" (ran). True in that
  case, but puzzling.

## What held up

- No crash anywhere, and no step that left the project file unsound.
- A later language is the same as one from the start, in all 400 cases, tables and files with repeated keys
  included. A table without headings gets a column of its own for the second language, as decided.
- Rules of one's own are kept in the project and come back the same. Slow regular expressions are stopped.
- Rename refuses `/`, `\`, `:`, `..`, a trailing dot or space, another ending and a name that is taken.
- Remove, put back and delete for good do what they say. Deleted for good is gone from the file.
- Names that go into the library are tidied: nothing was written outside it.
- `add-language` on the command line is all or nothing in the file.
- A library file that is not a TM is said and skipped; the project is made all the same.
- Weights: wrong counts and numbers over 200 are refused with a clear message.

## The test file

`audit_module7.rs`, eight tests, goes in `crates/omegaq-core/tests/`. It is formatted and passes clippy. Every test
fails until its finding is fixed, so move a test in together with its fix.

    cargo test -p omegaq-core --test audit_module7

It takes under a second. Findings 4 and 7 have no test: 4 waits for a decision, and 7 is in the command line, which
has no tests of its own yet.
