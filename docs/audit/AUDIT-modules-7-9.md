# Audit of module 7 (rest), module 8 and the first part of module 9, 2026-12-28

Audited: `Documents\OmegaRust` as it was at 05:05 UTC on 28 December; the last change was at 03:52 UTC. That is,
as `CLAUDE.md` has them: module 7 parts 3 to 5 (the page of the library, lists of TM entries and terms, search and
replace in a TM, platforms, import of terms, the overview, plural forms), all of module 8 (new versions of
documents, queries, screenshots, slices, actions and the master TM, kits, two versions, progress report, term
extraction, alignment, comparison, LQA and corrections, cloud accounts) and the first part of module 9 (the
server, its client in `omegaq-net`, the server page of the editor). 222 files are new or changed since the last
audit. My copy was the same byte for byte, apart from the two files that belong to your computer (`.git` and
`.cargo/config.toml`). Everything ran on a separate Linux copy. Nothing in `Documents\OmegaRust` was changed.

**Module 9 is not finished in the folder.** `CLAUDE.md` says: "Next in module 9: the library with TMs and term
bases on the server." That is not there yet and is not audited.

## In short

Every check the project has passes, except the licence-and-advisory check, which fails as `DECISIONS.md` already
says it does (zbus, Linux only; it waits for your decision). About 450,000 random and damaged inputs produced **no
crash**. The server held against everything I tried from outside an account and from a linguist's account: no
request got through without the right to it. Six findings, three of them worth fixing soon:

1. **A new version of a JSON file can empty the document** (finding 1). If the new file has one more group at the
   top, or a list of one record gets a second one, all segments are reported as "Removed", nothing comes in, and
   the document has no segments. With XML the old texts stay but the new group's texts are silently left out.
   The earlier version is kept, so the work can be got back, but only by somebody who notices.
2. **On the server, one slow document keeps everybody waiting** (finding 2). A document with one very long
   paragraph takes 8 seconds for one page of rows. One linguist asking for it many times at once made another
   person wait 220 seconds, and people in other projects got "the server is busy".
3. **The action "Export" can write a file outside the project's folder** (finding 3). It writes each document
   under its name, and a name with `..\` in it leads elsewhere. This is finding 1 of the first audit, but now
   nobody has to choose Export: a project file that somebody sends can carry both the name and the action.

Findings 4 to 6 are smaller: an action can fill, confirm and lock very poor matches; a kit that comes back can
change documents that were not in it; and the server takes an uploaded project file whose tables have the right
names but are not OmegaQ's.

**Of the 30 findings of the first four audits, 29 are still open.** I ran their 26 tests on the new files: 25 still
fail and one passes (finding 2 of module 6, fixed on the 27th).

One test file comes with this report: seven tests.

## What was run, and what was not

"Ran" means I ran it and saw the result. "Read" means I only read the code.

| Check | Result |
|---|---|
| `cargo test`, core, CLI, `omegaq-net`, `omegaq-pack` and `omegaq-server`, debug and `--release` (with `samples/`) | Ran: 422 passed, 0 failed, 3 ignored, both times. The server's own tests are in there: 10 attacks, 11 on permissions |
| `cargo test -p omegaq-editor` (Linux) | Ran: 56 passed, 0 failed |
| `cargo fmt --all --check`, and clippy with `-D warnings` on all six crates | Ran: clean |
| `cargo deny check` | Ran: licences, bans and sources ok. **Advisories fail**: RUSTSEC-2026-0724 in `zbus 5.19.0`, which only Linux uses, through the window toolkit. `DECISIONS.md` has it already and leaves the exception to you. On GitHub this step is red until then |
| The 26 tests of the earlier audits, on the new files | Ran: 25 fail, 1 passes |
| New versions of documents: 10,500 random ones (txt, json, po, properties, csv; texts changed, moved, added, removed, keys renamed; every choice of the form) | Ran: no crash; the project file always sound; the earlier version kept byte for byte; going back gives the export of before; no confirmed segment ever got another text's translation. Finding 1 came from here |
| Plural forms: 10,000 files with random ICU messages (JSON, ARB, properties, Android XML, PO) into es, ru, ar, ja, fr, pl, cy; every form translated and exported | Ran: no crash; the untranslated export is the original; every translated export is read again and is valid JSON where it is JSON. The sample `messages.json` into Russian gives the right forms |
| Damaged files: 36,000 (returned kits as zip and XLIFF, query sheets, sheets with pictures, term lists, the LQA sample) | Ran: no crash, none slower than 0.01 s |
| 400,000 random short texts through the small functions (links to pictures, dates of queries, names of screenshots, folders of pictures, ICU messages) | Ran: no crash |
| Reports as web pages (progress, comparison), with HTML in the names of the project, the documents, the person and in the texts; the progress report as CSV with names that begin with `=` and `@` | Ran: everything is escaped; the CSV writes such names as text |
| Questions written into a client's Excel sheet: formulas, line breaks, control characters, XML signs | Ran: another program (openpyxl) opens the result; the table grows with the rows; `=HYPERLINK(...)` arrives as text |
| Alignment: the two samples; 30,000 paragraphs; 20,000 sentences in one paragraph | Ran: 15 s and 8 s |
| The server, started on my copy with its own certificate, asked over HTTPS by eleven scripts (several hundred requests): without an account, as linguist, as manager, with wrong and stale data, with damaged and hostile project files, many at once | Ran: see "The server: what held" below. Findings 2 and 6 came from here |
| The server's code: the one check for every request, roles, passwords, sessions, limits, certificates | Read in full, apart from `serve.rs` and `main.rs` (read in part) |
| Cloud accounts (Google, Microsoft, Dropbox): signing in, how addresses are built, how files are written back | Read. Signing in is as it should be (PKCE, a random state, only this computer listens); IDs from links are encoded before they go into an address. **Not run against the real services** |
| The editor's server page: first contact, the fingerprint, where the session is kept | Read: a password goes only over HTTPS, or to this computer; the session is kept in the system's store. **Not run**: the editor's windows cannot be driven from here |
| The page of the library, lists of TM entries and terms, term import, platforms, the overview, slices, two versions, LQA, corrections, term extraction, comparison | The project's own tests ran; their files were among the damaged ones; I read the parts that write files. **No tests of my own on what they do** |
| Windows | **Not run.** `tools\check-all.cmd` still waits |

## Findings

### 1. A new version of a JSON file with another shape loses its texts (high)

When a JSON or XML file comes in, OmegaQ works out what a record is and remembers it, for example `/menu/**`.
A new version is read with what was remembered. But what a record is depends on the whole file, so a small change
gives another answer for the new file, and the remembered one then matches nothing.

Ran, with the command line (`omegaq new`, `confirm`, `update`):

| Before | New version | What `update` says | After |
|---|---|---|---|
| `{"menu":{"open":"Open file","close":"Close file"}}` | the same and `"dialog":{"ok":"Accept all"}` | Removed: 2, New: 0 | 0 segments |
| `[{"id":"a1","name":"Sword of dawn","desc":"A blade."}]` | the same and a second record | Removed: 3, New: 0 | 0 segments |
| `{"menu":{...},"dialog":{...}}` | only `"menu"` | Removed: 3, New: 0 | 0 segments |
| XML `<r><menu><open>..</open><close>..</close></menu></r>` | the same and `<dialog><ok>Accept all</ok></dialog>` | Same: 2, New: 0 | 2 segments: "Accept all" is not there, and nothing says so |
| `{"k1":"No","k2":"Yes"}` (read as no text at all) | the same and `"k3":"Loading…"` | nothing | 0 segments |

A file that keeps its shape is fine: a group that gets one more key, a list of two records that gets a third,
YAML, properties, PO and CSV all came through. The export after such an update is the new file untranslated.
The earlier version is kept, so going back brings the translations again.

Where: `read_update` in `project/update.rs` takes the old `fields` as they are; `Format::follow` only follows
tables. In `formats/fields.rs` the record is compared with the paths of the new file exactly.

To repair: when no fields are given for the update, work them out again for the new file; if the record is another
one, read with the new one (the keys of the texts stay the same, so the pairing still works). At the least, refuse
or warn when a new version has texts but the remembered fields find none, or fewer than a fresh reading does.

Tests: `a_new_version_of_a_json_file_with_one_more_group_keeps_its_texts`,
`a_new_version_of_a_json_list_with_one_more_record_keeps_its_texts`.

### 2. On the server, one slow document keeps everybody waiting (high for the server)

Finding 2 of the first audit (a paragraph with many segments is read in quadratic time) is still open, and the
server makes it everybody's problem. Each open project has one thread; every request for rows reads the whole
document; one account may have 32 requests going at once out of 48 for the whole server.

Ran, with a project that has one paragraph of 8,000 sentences (a plain text file of 280 KB):

- One page of 500 rows: 8.1 s. Opening the project: 6.7 s.
- The linguist Lin asked for that page 40 times at once (33 were taken, 7 answered "too many"). Meanwhile Eva asked
  for 12 rows of another document in the same project and waited 219.7 s.
- Lin and Eva each asked 32 times at once. Leo, in another project, got "the server is busy" after 10 s; the list
  of projects took 2.6 s. Signing in stayed fast.

An ordinary document is fine: 30,000 segments were read whole in 19 s over 60 requests, and the project opened in
0.3 s. So this needs an unusual document, but nobody has to mean harm: one such document and a few impatient
clicks are enough, and a linguist's account is enough to do it on purpose.

To repair: fix finding 2 of the first audit (then a page of such a document takes milliseconds). Besides that, on
the server: do not read the whole document for one page of rows, and let one account have a smaller share (32 of
48 leaves room for one and a half people).

No test of its own: `a_long_paragraph_is_read_quickly` in `audit_regressions.rs` is the test of the cause.

### 3. The action "Export" writes outside the project's folder (medium to high)

Finding 1 of the first audit is still open: a document can have any name, also one with `..\` in it, and Export
then writes where the name leads. Until now somebody had to choose Export. The new action "Export" does it by
itself when a document comes in, gets a new version, or is finished by the translator or a reviewer: it writes to
the project's folder, the language, and then the document's name as it is (`export_place` in `actions.rs`).

Ran, by a test that calls the program's core (the command line cannot give a document such a name): a project in `...\clients\zed\project`, a document called `../../../escaped.txt`, the action
"Export". The action said "Documents exported: 1", and the file was `...\clients\escaped.txt`, two folders above the
project.

Both things are kept in the project file: the names of its documents and its actions. So a project file from
somebody else can be made to write a file of that person's choosing, with the text of a document in it, to a place
of their choosing, the moment its last segment is confirmed. On Windows that can be the folder of programs that
start with the computer. That the editor runs the action at those moments I have from `DECISIONS.md` and the code;
I ran the action itself, not the editor.

To repair: the repair of finding 1 of the first audit (a document's name is only a file name, when it comes in and
when the project is opened; `can_be` in `project/home.rs` already does it for a new name). And `export_place`
should take the name through the same check, so that it holds for project files made before.

Test: `the_export_action_writes_only_beside_the_project`.

### 4. An action fills, confirms and locks from any match, however poor (medium)

This is finding 1 of the audit of module 7 again, by a second way. An action's pre-translation has the same
numbers as a template's (`lowest`, `confirm_from`), and they are not checked either when they are read from a
template or from the project file. Actions run by themselves when a document comes in or gets a new version.

Ran: a template with the action `{"when":"import","what":"pretranslate","fill":{"lowest":1,"confirm_from":1,
"lock":true}}` and a TM with "Open the window right now, please, and close the gate." A project made from it said
"When documents are added: Pre-translate from 1%, confirm from 1%, lock what is confirmed". `omegaq import` of a
file with "Open the door." then gave that segment the translation of the long sentence, **confirmed as translator
and locked**. `omegaq matches` says of the same segment: "No match from 60% on."

To repair: one place that brings `lowest` and `confirm_from` into what the program allows (50 or 60 to 102, as the
form does), used by templates, by actions and by the pre-translation itself.

Test: `an_action_fills_from_no_less_than_the_program_allows`.

### 5. A kit that comes back can change documents that were not in it (medium)

A kit is made for one person, of some documents or slices. What comes back is taken by the keys of its segments,
wherever they are in the project: `take_kit` in `kit.rs` passes all rows to `take_work`, which does not look at the
kit's parts. Which kit a file belongs to is read from the file itself, and a kit's name is the second it was made,
the person and the language (`20261228-045047-Eva-es`), so it can be written by hand.

Ran: a project with `a.txt` and `b.txt`; a kit of `a.txt` for Eva and one of `b.txt` for Max. I took Max's XLIFF
file, wrote Eva's kit name into it, translated one segment, and gave it to `omegaq kit-back`. It said "Eva: 1
translations, 1 changed, 1 confirmed", and the segment of `b.txt` was confirmed as Eva's work.

The likely case is a mistake rather than bad faith: a translator keeps two kits in one project of their program
and exports both into one file. The work then lands under one name, at one step, in documents that person was not
given. Nothing is written over (newer work here is kept as a second version), which limits the damage.

To repair: in `take_kit`, take only rows whose segment is in the kit's documents and slices, and count the others
as "not of this kit" in what is said afterwards.

Test: `a_kit_that_comes_back_changes_only_its_own_documents`.

### 6. The server takes a project file whose tables only have the right names (medium)

Before the server opens an uploaded project it looks at it (`Project::vouch` in `project/outside.rs`): right
application, right version, the tables and columns of a project and nothing else, and the file whole. But it
compares names only. Any index is let through, and so is a table with other rules on its columns.

Ran: a manager uploaded a project file to which I had added one index over a worked-out value
(`CREATE INDEX slow ON translations (hex(zeroblob(... + 60000000)))`). It was taken. Every translation saved in it
then took 1.7 to 1.9 s, and the file on the server grew from 0 to 230, 345 and 459 MB with three segments; the
server's memory went from 91 to 151 MB. The limit of 2 GB for a project is for a file that comes in; I saw nothing
that stops one from growing.

What does hold: triggers, views, other tables, other columns, another version or application, and files that
SQLite finds damaged were all refused (127 damaged files: none taken that SQLite's full check faults). With the
settings the server opens a project with, such a file cannot run anything; it can make the server slow and fill
its disk. Only a manager or administrator can upload.

To repair: compare the whole text of each table and index (the column `sql` of `sqlite_schema`) with that of a
project the program makes itself, not only the names.

Tests: `a_project_from_outside_with_an_index_of_its_own_is_refused`,
`a_project_from_outside_with_other_tables_of_the_same_names_is_refused`.

## The server: what held

All ran against the server on my copy.

- **Without an account**: every address but the greeting and signing in answers 401. A wrong or old token too.
- **A new account** can do nothing before it has chosen its own password. Passwords that are short, have few
  letters, contain the name or are the old one are refused.
- **A linguist** was refused all ten things that managers and administrators do. They see only their projects,
  languages, documents and slices; everything else answers 404, the same as something that does not exist.
- **Editing**: an old version of a segment is refused (409); another person's part, another slice, another
  document: refused; the reviewer before the translator has delivered: refused; after delivering: refused. Who
  did something and when is the server's own; names and times sent along are ignored.
- **People**: a manager cannot change, reset or create managers and administrators; the last administrator stays;
  a deactivated account's session ends at once; signing out ends the token.
- **Uploads**: junk, empty files, files with triggers, views, other tables or columns, other versions: refused, and
  nothing is left behind. Places of TMs and term bases in an uploaded project are forgotten.
- **Limits**: headers of 64 KB, 100 header lines, a sign-in of 1.1 MB, a body that never comes, wrong
  methods and addresses: each gets its proper refusal. `--plain` to other computers is refused.
- **Signing in**: a wrong password for a real account and for a name that does not exist take the same time (45
  and 42 ms). After 30 wrong ones from one address, that address is refused for ten minutes. Until then, whoever
  has the right password still gets in. The book has every sign-in and refusal.

## Small notes

- **Wrong passwords for one name are only slowed down, and not one after the other.** 20 wrong passwords for one
  name sent at the same moment were all answered within 5.6 s. From one address the limit of 30 holds; from many
  addresses a name can be tried about as fast as the server answers. With the password rules the server has, this
  is a small risk; a count per name that refuses for a while would close it. (Ran.)
- **Look-alike names** are different people to the server: `Mia`, `Mіa` with a Cyrillic letter, `Ｍia` with a wide
  one. `Mia`, `MIA` and `Mia ` are one. (Ran.)
- `omegaq-server start --plain` without `--only-here` is refused, but the first administrator's account is made
  and its password printed before the refusal. (Ran.)
- `tools\server.cmd` says "Copy the text above into the chat" when it stops. On the first start the text above
  has the administrator's password in it. Better not to paste that line.
- **A question longer than 32,767 characters** is written whole into the client's Excel sheet; Excel does not take
  cells that long (the same as finding 4 of module 6). (Ran: a cell of 42,009.)
- A returned kit is unpacked with the same limit as other packages, 1 GB for each part (finding 6 of the first
  audit). (Read.)
- A picture from a link is limited to 40 MB as a file, but not in width and height before it is shown. (Read.)
- Three of the damaged project files that the server refused were answered with "the server failed" (500) and
  not with "not a project" (400). (Ran.)

## What needs a decision from Guido

- The exception for `zbus` in `deny.toml`, or waiting for the toolkit (`DECISIONS.md` has asked already).
- Whether a kit that brings work for other documents is refused whole, or only those rows are left out
  (finding 5).
- Whether a name is closed for a while after some wrong passwords, at the price that somebody else can lock a
  person out for those minutes (first small note).

## The test file

`tests/audit_modules7to9.rs`, seven tests, goes in `crates/omegaq-core/tests/`. All seven fail on the files as audited,
in debug and with `--release`; the file is formatted and passes clippy.

    cargo test -p omegaq-core --test audit_modules7to9
