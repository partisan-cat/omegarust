# OmegaQ in Rust: roadmap

Copy of 2026-12-24 of the shared document, whose two drawings are only there:
<https://claude.ai/artifact/X6Yu3LZ2PQ4xtKiuXnnZfA>

Dec 24, 2026 · @Guido

## Summary

OmegaQ can be rebuilt in Rust in 14 modules and three releases: first an Editor for one translator, then the PM app, then the server. The riskiest part, the translation editor itself, is tested first, before anything else is built on it.

- **The Java version stays in use** until each Rust release replaces it. It also serves as the answer key: the Rust version must read the same segments, give the same match scores and raise the same QA findings.
- **Every module ends with something you can open and try.** A module is finished when you have used it, not when its tests pass.
- **Three gates can stop or redirect the project:** the editor test (module 0), a real job done in the new Editor (module 6), and a load and security test (module 11).
- **Rust was decided on 24 December 2026, after a comparison with C#.** On 10 November the idea had been dropped, because it would save only 150–200 MB per awake customer server. A new test shows more can be saved, but part of that saving does not need Rust (next section).
- **No dates yet.** Module sizes are relative. After module 2 there is a measured pace to plan from.

The roadmap is based on your notes, decisions, audits and plans in the source folder, and on memoQ’s online documentation.

## What Rust buys, and what it does not

Memory is a real gain. Security improves mainly through a simpler design, and only a little through the language.

### Memory

| What | Java today (your measurements) | Rust |
| --- | --- | --- |
| TM of 1,000,000 entries, one language | About 500 MB, held by the server | **Tested:** 10 MB held, plus up to 330 MB of file cache the system can take back |
| One match search in that TM | 0.96 ms | **Tested:** 0.84–0.91 ms (a different computer) |
| The same TM with only 200 MB / 100 MB allowed | Not measured | **Tested:** works, 2.4 ms / 11 ms per search. With 50 MB, 5,000 searches did not finish in 150 s |
| Idle server after a working day | 224 MB, of which 42 MB is data | Not measured. A bare Rust server with a database took 5 MB |
| Reading a document of 2,000 segments | A separate Java program, 164 MB | Not measured. No separate runtime to start |
| Editor with Test4 open | 494–524 MB | Target: under 150 MB |

The test used your 1M-entry es-AR load TM and the same way of choosing candidates as `FuzzyIndex`. Three limits: that TM has only 188 different words, the hits were not compared one by one with Java’s, and the test computer had 2 processors.

**The TM saving does not strictly need Rust.** It comes from keeping the index in a file instead of in memory, which Java can also do, for far less work. What only leaving Java can save is Java’s own share: about 180 MB per awake server, plus the cost of each background job.

### Security

Java already prevents the memory errors Rust is famous for preventing. None of the 21 headline findings I read in your audit of 28 October was one. They were:

| Kind of finding | Examples | What prevents it in the new design |
| --- | --- | --- |
| Someone could read or do too much | B1, B3, B4 | One permission check that every request must pass; no request can be written without it |
| A name or path from outside was trusted | F1, F2, D1, I1 | Checked types for names and paths; no command lines to other programs |
| Hostile files | C1, C2 | An XML reader that never fetches outside addresses; files read in a restricted process |
| The server could be exhausted | H1, H2, H5 | Limits on time, size and memory for every request from the first day |
| Work lost or skipped | E1–E6, E8, K1 | Permanent segment IDs and one database per project |
| Personal data | G1 | People stored once and referred to by ID |

Rust adds a smaller program, no Java or plugins to keep patched, and fewer mistakes when many people work at once. The outside penetration test is still needed.

### What it costs

The Java source is 308,319 lines, plus 112,126 lines of tests. Of the source, 150,003 lines are in files that are yours; the rest came with OmegaT. Two large Java libraries have no Rust equal:

- **Okapi** (InDesign, FrameMaker, Trados and others): each format has to be written again.
- **LanguageTool** (grammar): it can only be used as an optional outside program, and takes about 390 MB there.

## Foundations

The Editor, PM app and server are three thin programs over one shared core, as your two apps and server are today.

*Diagram: Three programs share one core, so a feature is written once (how the parts fit together)*

OmegaQ Editor · Linguists. Works alone · or with a server.\
OmegaQ PM · The editor, plus projects, · people and resources.\
OmegaQ Server · One per customer. · Decides who may do what.\
both apps,\
by HTTPS\
The core (no windows, tested on its own)\
Segments and workflow · Roles, drafts, history, LQA\
File formats · Read, cut, write back\
Translation memories · Matches, concordance, counts\
Term bases · Entries, matching rules\
QA and tags · Checks, regex tags, limits\
Projects · Languages, people, updates\
On disk · One database per project, with every language in it. One index file per TM, shared by all projects. · The original documents, unchanged. TMX, TBX and TSV for exchange with other tools.

A local project is worked on directly. A server project goes through the server, which holds the only true copy.

### Design choices that remove old problems

1. **Every segment gets a permanent ID when it is first read.** Today a segment is recognised by its text and neighbours, so keys had to be migrated, remapped and repaired. That whole layer goes away.
2. **One project holds all its languages.** An Excel file with every language filled in then becomes an ordinary export. Today it is only possible through Google Sheets.
3. **Changes are saved one by one, as they happen.** No rewriting of whole files, no lock files between programs.
4. **Server projects are not copies that get replaced.** The app keeps a local store and exchanges changes with the server, so unsent work is never at risk from a fresh checkout.
5. **Every text of the interface is in a text file from the first day.** The roughly 876 texts written in the Java code are not repeated here, and customer versions become possible.

### Building blocks

Versions are those published on 24 December 2026.

| Need | Choice | Watch out for |
| --- | --- | --- |
| Windows and controls | [GPUI Kit](https://fosspost.org/gpui-kit-reaches-1-0-the-first-stable-release-of-the-rust-desktop-ui-toolkit/) 1.1, free licence (Apache 2.0) | Its 1.0 is only days old, and [GPUI underneath is still pre-1.0](https://crates.io/crates/gpui). Tested in module 0 |
| Second choice for windows | Tauri 2 (the system’s web view) | Mature text handling, but [more memory](https://betterstack.com/community/guides/scaling-nodejs/tauri-vs-electron-vs-deno-vs-electrobun/): 109 MB for a small app in one test |
| Project database | SQLite (`rusqlite`) | None known; crash-safe and very widely used |
| TM index | SQLite with our own word index (module 3), not the file format of the test | Nothing to rebuild after a crash; as small in memory as the test |
| XML, ZIP, Office files | `quick-xml`, `zip`; Excel read with `calamine` | Translations are written into the original file, never into a rebuilt one |
| Your regex rules | `regex`, and `fancy-regex` where a rule looks ahead or behind | Rules are now in Java’s dialect; each is checked when it is moved |
| Word and sentence cutting | ICU4X, Snowball stemmers, our own SRX reader | The ready-made [SRX library](https://docs.rs/crate/srx/latest) says it is not fully compliant, and dates from 2023 |
| Spelling | `spellbook`, which reads Hunspell dictionaries | Check your language pairs early |
| Server | `axum`, `rustls`, `openidconnect` for company sign-in | None beyond normal updates |

Two other known choices were set aside. Slint has [no component for editing formatted text](https://github.com/omerdn/secondbrainv4/issues/876), according to a team that had to write its own. Iced’s [support for screen readers is still open work](https://gpui-kit.com/docs/comparison/), according to GPUI Kit’s own comparison.

## Roadmap at a glance

*Diagram: Editor first, then PM, then server, with three gates (roadmap · 14 modules, 3 releases, 3 gates)*

Proof · 0 Editor test answer key · A · Typing in every script, tags, 50,000 rows, screen reader, memory\
Release 1: OmegaQ Editor for one translator\
1 Core and project file\
2 First working editor\
3 Translation memory\
4 Everyday file formats\
5 Terms, tags and QA\
6 Complete editor\
B\
One real, paid job done entirely in the new Editor\
Release 2: OmegaQ PM on one computer · 7 Projects, resources · 8 Advanced PM work\
Release 3: OmegaQ Server for teams and customers · 9 Server, permissions · 10 Working together · 11 Running for customers · C · Load, attack and outside penetration tests\
Alongside, in small pieces · 12 Remaining file formats: any time after module 4, one format at a time · 13 memoQ features OmegaQ never had: after release 1, each one your choice

The Editor comes before the server for two reasons. It holds the largest technical risk, and you have no customer servers running yet that need replacing.

| Module | What you can do when it is done | Size |
| --- | --- | --- |
| 0 Editor test and answer key | Type in a trial grid with real tags, and see whether it feels right | Small |
| 1 Core and project file | Turn a PO or XLIFF file into a project and back, from one command | Medium |
| 2 First working editor | Open a PO or XLIFF file, translate, confirm, export | Large |
| 3 Translation memory | Get matches, concordance and analysis from your TMX files | Medium |
| 4 Everyday file formats | Translate Word, Excel, PowerPoint, HTML, JSON and XML | Large |
| 5 Terms, tags and QA | Pick terms, protect tags by rule, run QA | Large |
| 6 Complete editor | Do a whole job without opening the Java version | Medium |
| 7 Projects and resources | Set up a multilingual project with the wizard and the library | Large |
| 8 Advanced PM work | Update documents, slice, automate, exchange with memoQ and others | Very large |
| 9 Server and permissions | Sign in to a server; everyone sees only what they may | Large |
| 10 Working together | Assign, translate, review and deliver with several people at once | Large |
| 11 Running for customers | Set up, update, back up and monitor a customer’s server | Medium |
| 12 Remaining file formats | InDesign, Trados, subtitles and the rest, one by one | Very large |
| 13 memoQ features OmegaQ never had | Your choice from a list | Open |

Sizes compare modules with each other. They come from how much Java each part has today and how much has to be written new. They are not durations.

## The modules

Each module lists what goes in, the memoQ pages it follows, and what must be true before it counts as done.

### 0. Editor test and answer key

A throwaway trial grid answers the hardest question first: can a Rust window toolkit carry a professional translation editor?

- A two-column grid of 50,000 segments with tag chips, built in GPUI Kit. If it fails, the same grid in Tauri.
- The answer key: a small addition to the Java version writes out what it reads and calculates. That covers segments of every sample file, match scores, word counts and QA findings.
- The empty Rust project, with automatic builds and tests on Windows, Linux and macOS from the first day.

**Gate A, done when** you have typed in the grid yourself and all of these hold:

- Japanese or Chinese input, and Arabic or Hebrew mixed with tags, behave correctly.
- A key press shows within 16 ms, and scrolling 50,000 rows stays smooth.
- Windows Narrator reads a segment aloud.
- The grid uses less than 150 MB.

If neither toolkit passes, the project stops here, having cost one small module.

**Passed on 24 December 2026, with GPUI Kit.** On Guido’s computer, 50,000 rows took 124 MB, and 95% of key presses
showed within 10 ms. Japanese, Chinese, Hebrew, Arabic, Narrator and scrolling were tried by hand. One part of GPUI Kit
had to be corrected for right-to-left text with tags.

### 1. Core and project file

The segment model that everything else uses, and a project saved safely on disk.

- Segments with permanent IDs, tags, history, comments, locks and context.
- Roles, confirmations, drafts and LQA as in your decisions: Translator, Reviewer 1, Reviewer 2, LQA.
- Sentence cutting by SRX rules, per project and per document, plus join and split.
- PO and XLIFF 1.2 read and written.
- A `omegaq` command that imports, lists and exports without any window.

**Done when** PO and XLIFF samples give the same segments as Java, come back byte for byte when nothing was translated, and a project survives the program being killed mid-save.

**Built on 24 December 2026**, and tried on Guido's Windows the same night: the exported files are the same as on Linux, byte for byte.

### 2. First working editor

The trial grid is replaced by a real editor on the real core.

- Side-by-side grid, tags as blocks, short tags, broken tags shown in place.
- Ctrl+Enter confirms, every other exit keeps a draft, your own keys and Tab behaviour.
- A setting for right-to-left languages, for each user: in a Hebrew or Arabic sentence with English words or numbers
  in it, the arrow keys follow the reading order (the default, as in Windows) or always go where they point (as on a
  Mac). The settings page has a sample sentence to try both.
- Join and split, multi-segment commands, locked segments, undo.
- The look from your UI specification, light and dark, from `tokens.json`; the ribbon.

**memoQ:** [Translation editor](https://docs.memoq.com/current/en/Workspace/translation-editor.html), [keyboard sheet](https://docs.memoq.com/helpcenter/memoQ-desktop-app/Getting-Started/Keyboard-Cheat-Sheet.htm).

**Done when** you have translated and delivered a small PO or XLIFF file with it. From here, the pace of modules 0–2 gives the first honest dates.

### 3. Translation memory

- The TM index from the test, made safe for daily changes; TMX import and export.
- 100%, 101% and 102% matches, fuzzy matches, differences shown, patched insert, Ctrl+1 to Ctrl+9.
- Concordance, the match column, analysis with memoQ’s bands, new/edited/deleted words in fuzzies, pre-translation.

**memoQ:** [Match rates](https://docs-memoq-com.azurewebsites.net/current/en/Concepts/concepts-match-rates-from-translation-m.html), [double context](https://docs-memoq-com.azurewebsites.net/current/en/Concepts/concepts-double-context-matches.html), [Translation results](https://docs-memoq-com.azurewebsites.net/current/en/Workspace/translation-results-list.html).

**Done when** 1,000 texts searched in a real TM give the same hits and scores as Java, every difference being explained. A 1,000,000-entry TM must hold under 50 MB of its own memory.

**Built on 25 December 2026**; Guido has not used it yet. 2,000 texts in two real TMs give the hits and scores of Java;
one text has one hit more. The analysis of nine documents gives the same segments in each band, and the same added,
edited and deleted words. A made-up TM of 1,000,000 entries: the test program held 34 MB in all, half of the searches
took under 1.6 ms and 95 of 100 under 3.4 ms, on Linux with 2 processors. With it came two things that Guido asked for
after module 2: tags marked by ready-made rules or one of your own (the rest of the regex tags stays in module 5).

### 4. Everyday file formats

- Word, Excel, PowerPoint; HTML; structured JSON and XML; Java properties, YAML, plain text, Android, RESX.
- Multilingual Excel, CSV and TSV, now built in, with columns per sheet and your column guesser. One file can be exported with every language filled.
- memoQ and Phrase bilingual files (MQXLIFF, MXLIFF), so work can be exchanged from the start.
- Import settings per document, context IDs and length limits from any field.

**memoQ:** [Supported formats](https://docs.memoq.com/current/en/Concepts/concepts-supported-source-document-form.html), [import settings](https://docs.memoq.com/current/en/Workspace/document-import-settings.html).

**Done when** each format passes the same round-trip test you have today, and ten of your own real documents open correctly in Word, Excel, PowerPoint, memoQ or Phrase afterwards.

**Built on 25 December 2026.** Guido checked PO, DOCX, XLSX, JSON, MQXLZ, HTML, XML and CSV on Windows the same day; then
XLIFF 2, bold and italics as they look, line breaks as tags, pseudo-translation and the choice of what is exported came
with it. Fourteen formats: Word, Excel, PowerPoint, HTML, JSON, XML,
Android, RESX, properties, YAML, plain text, CSV/TSV, MQXLIFF, MXLIFF, beside PO and XLIFF. The samples give the texts of
Java, every difference being explained in the tests; the column guesser gives the same answer for 1,500 tables and 2,620
headings. XLIFF 2 checked on 26 December. Left for Guido: PowerPoint.

### 5. Terms, tags and QA

- Term bases in your TSV format, CSV and TBX; the entry window; term picking; matching per term; terms by context ID.
- Regex tags (the simple part came with module 3): your sample rules, pairs, order, preview, detection, removal, import from regex101.com.
- All QA checks, profiles, ignoring, the QA window, character and pixel limits.
- Find and replace, the filter bar, sorting, AutoPick, spelling, optional LanguageTool.

**memoQ:** [QA settings](https://docs.memoq.com/current/en/Workspace/edit-qa-settings.html), [Regex tagger](https://docs.memoq.com/current/en/Workspace/regex-tagger.html), [AutoPick](https://docs.memoq.com/current/en/Workspace/autopick.html).

**Done when** QA on a finished project lists the same findings as Java, and every regex rule you use has been checked.

**First half built on 26 December 2026**: term bases, terms, and QA without pixel limits. QA gives the same findings as Java
in all 1,200 test pairs. Tried by Guido on Windows. **The same day:** the filter bar, sorting, find and replace, and the
labels of charts; tag rules with pairs, order, preview, suggestions, files and removal; then spelling with dictionaries for
ten languages and regions, AutoPick, and pixel limits; then TBX files that can be changed, expressions of other programs
(from regex101.com by copying, not by link), and LanguageTool as an outside program. **All of module 5 is built**; seen on a virtual
Linux screen, not on Windows yet.

### 6. Complete editor

- Tracked changes, highlights, review files (DOCX, XLSX, XLIFF), views in the editor.
- Panes, tabs, layouts, the shortcuts window, high-resolution screens.
- Installers for Windows, macOS and Linux, signed, with updates; a portable version.
- **Moving over:** existing OmegaQ projects, TMs, term bases and settings are imported, with history and confirmations.

**Gate B, done when** you have done one real, paid job entirely in the Rust Editor, and would rather do the next one in it too. This is release 1.

**First part built on 26 December 2026**: tracked changes, highlights and review files. Seen on a virtual Linux screen, not on
Windows yet. **Second part, the same day**: views, panes and layouts, and the page with the keys. **Third
part, the same day**: the inside of a tag (F7), installer, portable version and Linux archive, made by GitHub (`RELEASING.md`). **Still
open:** moving over (Guido, 2026-12-26: not yet), signing (when the repository is public), and the Mac.

### 7. Projects and resources

- The new-project wizard, templates, project home, languages added later.
- The library: TMs, term bases, rules, their history, safe rename and delete; TM and term base editors.
- Statistics, weighted counts, pre-translation, export, the unfinished-work check. (Pseudo-translation came with module 4.)
- **Segmentation when documents come in**, as in your Java version: ready-made rules (after a line break, at empty lines, after `\n` as written, a tab, a semicolon...), “split after” and “never split after” whatever you type (P.A.N.I.C., e.g.), saved sets, and a box to try them. Per document. (Whole paragraphs or cells, and line breaks as tags, came with module 4.)
- Dashboard, timeline and “Needs attention”.

**memoQ:** [Resources](https://docs.memoq.com/current/en/Concepts/concepts-resources.html), [Project home](https://docs.memoq.com/current/en/Workspace/project-home-translations-pm.html), [Pre-translate and statistics](https://docs.memoq.com/current/en/Workspace/pre-translate-and-statistics.html).

**Done when** you have set up a project in several languages from a template, and its analysis equals Java’s word for word.

**First part built on 26 December 2026**: segmentation rules of one's own when documents come in, the page of the project (progress,
languages added later, documents renamed, removed and put back), and weighted words. Seen on a virtual Linux screen, not on Windows yet.
**Second part, the same day**: the library as a folder, new projects in four steps, templates, pre-translation of all languages.
**27 December 2026**, from Guido's first tests: Find in tags, comments and string IDs; a window for the tag rules, with one rule for both
halves of a pair; Undo for drafts; whether an earlier role may change what a later one confirmed.
**Third part, 27 December 2026**: the page of the library, with the entries of TMs and term bases, earlier versions, who uses what.
**Fourth and fifth part, the same day**: the chosen ideas of this module (below), term lists with other columns, the page with all projects
(list, timeline, "Needs attention", deadline, words since the start), and plural and gender forms as segments.

### 8. Advanced PM work

- Translate+, with its preview, earlier versions and the 102% rule.
- Slices, views, automated actions, master TM, conflicts.
- Translation kits, term extraction, alignment, comparison, progress reports.
- Query sheets at Google, then in SharePoint and OneDrive, then in Dropbox: each person says in the wizard where theirs is. (Guido, 27 December: only for
  queries for now. Linked sheets as documents, and a sheet with a project's languages and credits, are not built; if they come, a wizard asks where everything goes.)

**First part written on 27 December 2026**: Translate+ with its preview, the 102% rule, earlier versions, tables whose columns moved, the filter
and the QA check for changed sources (7).
**Slices, automated actions and the master TM written, the same day**: a document cut for several people; actions when documents are added, updated or
finished; one TM that gets only finished work.
**Translation kits, two versions of a segment (conflicts) and progress reports written, the same day.**
**Term extraction with guessed translations, alignment, and the comparison of what reviewers changed written, the same day.** 
**LQA written, the same day**: errors with corrections that somebody accepts, or that go in at once where the project says so; the score; the LQA report for
Excel; and corrections back into the client's table (3).
**Query sheets at Google written on 27 December**, tried with a stand-in for Google; the real one needs OmegaQ to be registered there first
([how](REGISTERING.md)).
**Query sheets in SharePoint, OneDrive and Dropbox written, the same day**, also tried with stand-ins only. With that all parts of this module are written.

**memoQ:** [Views](https://docs.memoq.com/current/en/Concepts/concepts-views.html).

**Done when** a real project has gone through two source updates without losing or misplacing a translation. This is release 2.

### 9. Server and permissions

- Accounts, sign-in, sessions, HTTPS; company sign-in and a second factor planned in from the start.
- One permission check in front of every request, with your rules for roles, managers, slices and locks.
- The project store, TMs and library served to many people; limits on size, time and memory.

**Done when** your permission tests and the attack scripts of 28 October and 3 November have been rewritten for the new server, and all are refused.

**First part, 2026-12-28:** the server itself (`omegaq-server`): accounts, sign-ins, HTTPS with a certificate of its own, one check in front of every request, limits, and a store of projects. Your permission rules and the attack scripts of both days are tests now, and all of them are refused. The editor has a page for it: connect, sign in, put a project there, say who does what, and see what one may see. **Second part, the same day:** the library, with TMs and term bases, what projects use of it, matches, a search in the TMs and terms, each behind the same check. **Still open here:** a company's own sign-in and a second factor (their places are there, the ways themselves are not); they wait until a customer needs them.

### 10. Working together

- Assignments, deadlines, steps at the same time, delivery and undo, My assignments.
- Changes exchanged as they happen, live locks, conflicts kept for the manager.
- Working offline and sending later; a local project sent to a server.
- Matches, concordance and terms from the server.

**memoQ:** [Check out an online project](https://docs.memoq.com/current/en/Workspace/check-out-online-project.html), [online project settings](https://docs.memoq.com/current/en/Workspace/edit-template-online-project-settings.html), [assigning](https://docs.memoq.com/current/en/Workspace/assign-selected-documents-online.html).

**Done when** a PM, a translator and a reviewer on three computers finish a project together, including one cut connection and one conflict.

**State (2026-12-28):** the first part is written: my work with deadlines and how far each piece is, opening it in the grid, sending and receiving while people work, working without a connection, two versions of a segment, handing in and opening again, and matches, concordance and terms from the server. The second part is written too: joining, splitting, locking, LQA and exporting in projects of a server, and seeing who is in which segment. The third part as well: documents, new versions, languages and slices for a project that is on a server already, and pre-translation there. The fourth part as well: the settings of such a project, with its query sheet, its screenshots and what people say about single segments. The whole scenario was run with three editors on one computer on 28 December, with a cut connection and a conflict; two faults that it found are corrected. Guido's own run (`tools/three-people.cmd`) and one with a second computer are still to do.

### 11. Running for customers

- Set-up of a customer in one command, version check between apps and server, app updates from the server.
- Backups with restore tests, logs, “Forget a person”, disk limits, monitoring.
- Customer versions: name, logo, colours, texts and default settings from one folder.
- Your sleeping-server gate only if still needed: an idle Rust server may be small enough to leave running.

**Gate C, done when** the 69-person load simulation loses nothing, uses less memory than Java’s run, and an outside penetration test finds nothing serious. This is release 3.

**State (2026-12-28):** the first part is written: a backup every night that is looked through when it is made, reading one again, making a server of one, taking a single project out of one, putting back or deleting for good what was taken away, and a limit for the room on the disk. An administrator sees all of it on the page of the server. The second part too: a customer is set up, updated and taken away with one command on a Linux computer (`docs/HOSTING.md`), editor and server say to each other which version they have, and a server hands out signed new versions of the editor. The set-up was tried with real servers in a folder that stands for a computer; it is not yet tried on a rented one. The third part too: a log without names, "Forget a person", an address that says whether a server is well and a command that asks all of them, and customer versions of the editor (name, icon, logo, colours, texts, server and default settings from one folder, `docs/CUSTOMERS.md`). The fourth part (2026-12-29): the load simulation, with the data of the Java version. 69 people work for 20 minutes on one server: 15,382 confirmed texts, none lost, also when the server is ended hard in the middle; at most 817 MB of memory, where Java needed 1,876 MB and 719 MB for its jobs (on another computer; `tools\load.cmd` repeats it on Windows). It also showed where people waited, and that is mended. **Of gate C two of three points are met here; the test by somebody from outside is open**, and so is a real computer to rent.

### 12. Remaining file formats

One format at a time, in the order your customers send them. InDesign (IDML) first, then Trados (SDLXLIFF, SDLPPX), subtitles, OpenDocument, FrameMaker, EPUB, and the small ones.

Until a format is ready, the Java version can turn such a file into XLIFF and back. Today’s list has 83 working formats, some of them duplicates of each other. Several may never be asked for again.

**Done when**, for each format, a real file from a real job has made the round trip.

### 13. memoQ features OmegaQ never had

The first five are open ideas in your own notes. The last three come from memoQ’s documentation.

- Preview of the document while translating.
- Predictive typing (Muses).
- Fragment assembly from TM and terms ([memoQ](https://docs.memoq.com/current/en/Workspace/fragment-assembly-settings.html)).
- Non-translatables lists.
- Learning from reviewers’ changes.
- LiveDocs: reference documents searched like a TM.
- AutoCorrect lists.
- An editor in the browser. If gate A ends with Tauri, this becomes much easier.

### Wished for, low priority

Asked for by Guido on 25 December 2026. They have no date; each can go with the module it is nearest to.

- **LQA report** (near modules 5 and 6): an export with the string ID, the source, the original translation, the
  translation after LQA with what changed in colour, the LQA comment, and the status of the report. Guido can give a
  sample template. It needs the recording of LQA errors in the editor first.
- **Query sheet** (near module 8, Google Sheets): a segment is connected, by its string ID or its source, to a sheet of
  queries, in Google Sheets or in an XLSX file, and information goes both ways. Translators see at once whether there is
  a query for that string, or add one with a click. **Written on 27 December for Excel, CSV and TSV**, with a wizard for the columns; Google
  Sheets comes with the linked Google Sheets.

### Ideas from other tools

Looked up on 27 December 2026 (Cattitude, Phrase, Crowdin, Weblate). The roadmap as a Claude Doc has all 19 with their sources.
**Guido chose, the same day:**

- Sorting by string ID, A to Z and Z to A (8): the filter bar has it already ("ID or context"). Right after the library page: any command by its name (9; Ctrl+Shift+P, as Ctrl+K is the
  concordance).
- **Written on 27 December:** 9, 19, 5, 6, 11, 18, 15 and 20: all of these for module 7.
- Module 7: terms per platform, with a list of platforms in the project and a QA check (5); known terms put into a fuzzy match (6); search
  and replace in several TMs, also by string ID (19); a pane with the segment in the other languages, off by default (11); how the number
  of words has changed since the project was made (18).
- Module 8: "the source changed after this was confirmed", as filter and QA check (7); the query sheet (4); screenshots beside the string (2;
  **written on 27 December**: from a folder, also one of a cloud, from links, and from pictures in Excel files and query sheets).
- With the LQA report: corrections back into the client's sheet by string ID (3).
- **Not:** matches that respect the length limit (1), copying only the tags (10), kinds of comments (12), special characters (13), QA
  corrections with one click (14), time per segment (16), all languages side by side (17), anything that needs an AI service.
- **Plural and gender forms of ICU messages as segments of their own (15)**: yes, with many tests and samples made for it, so that no file
  is broken on export.

### New translation technology

Looked up on 27 December 2026; items 20 to 29 with sources and advice are in the Claude Doc.
**Guido chose the same day:** plurals and genders in XLIFF 2.2 (20): yes, with the ICU messages (15). MessageFormat 2 (21) and TM search by
meaning (23): later. All the others: no, so OmegaQ gets no AI model, neither a
service nor a local one. What they were: without AI: plurals and
genders in XLIFF 2.2 (20), MessageFormat 2 (21), a door for assistants, MCP (22), TM search by meaning (23). With a model on the person's
computer or a service: suggestions from a model of one's choice (24), a local model (25), our QA as a check of its suggestions (26),
shortening to the limit (27), a second reader for LQA (28), errors in screenshots (29).

## What is carried over, and what is left behind

Most of what you have built is knowledge, not Java, and it carries over.

**Carried over as it is**

- Your decisions, the UI specification, colour tokens, icons and shortcut lists.
- Test data: the format samples, the load-simulation data, the attack scripts, the 619 regex patterns.
- The 116 hand-test checks, which become the acceptance list for each release.

**Written again, checked against Java**

- Everything in FEATURES.md, by module. The appendix shows where each entry goes.

**Left behind, unless you object**

| Part | Why | Instead |
| --- | --- | --- |
| Scripting (Groovy, JavaScript) | Needs Java, and runs any code on the user’s PC | The `omegaq` command and automated actions |
| Plugins loaded as code | The main way to run foreign code inside the program | Formats built in; safe add-ons can come later |
| Team projects over Git and SVN | Replaced by your own server | OmegaQ Server |
| OmegaT’s project folder as the working format | One language per folder caused much of the complexity | Imported once, in module 6 |
| Key migration, checkouts of copies, lock files | Not needed with permanent IDs and one database | Nothing |
| Dictionary pane (StarDict, Lingvo) | Little used in your notes | Web search; can return on request |
| Machine translation connectors | Off by default, by your decision | One connector later, if a customer asks |

## Risks

The largest risk is not Rust. It is having two unfinished programs instead of one finished one.

| Risk | How likely | Answer |
| --- | --- | --- |
| Features pile up faster than you can try them | High: it has already happened, with many entries marked “not seen in the running app” | A module closes only when you have used it; the next one waits |
| The window toolkit cannot carry the editor | Medium | Gate A, with a second toolkit ready |
| The toolkit changes under us | Medium: GPUI Kit is new | All its use kept in one layer; versions fixed and updated on purpose |
| Office and InDesign files come back damaged | Medium | Text is written into the original file; real files tested, not only samples |
| Match counts differ from Java or memoQ, and so do prices | Medium | The answer key from module 0; differences listed and explained |
| The Java version needs attention meanwhile | High | It stays frozen: security and serious bugs only |
| No customer revenue until release 3 | Yours to judge | If a customer comes sooner, the Java server can serve them, and is moved over later |

## Decisions and first steps

OmegaQ will be open source (Guido, 24 December 2026). The other decisions have a default that applies unless you say otherwise.

| Decision | Default | Why it matters |
| --- | --- | --- |
| **Which open-source licence?** | GPL-3, as OmegaT | See below |
| Which comes first, Editor or server? | Editor | Server first saves hosting money sooner, but the editor risk stays hidden longer |
| What is left behind? | The table above | Anything you miss is cheaper to plan now |
| What happens to the Java version? | Frozen, in use until each release replaces it | Two living versions would double the work |
| macOS from the first release? | Built and tested automatically, released once someone has tried it | It has never been tested in Java |

### The licence

Open source under the GPL makes the rewrite easier: OmegaT’s code may be read and translated into the new version, with its copyright notices kept.

- **Customers may share what they receive.** Whoever gets the apps may also have the source and pass it on. What you sell is hosting, set-up, support and customer versions.
- **GPL or AGPL for the server.** Under the GPL, another company may run a changed OmegaQ server without publishing its changes. The AGPL closes that gap.
- **Okapi’s filters** are open source too (Apache 2.0) and can serve as a model for the remaining formats.
- **memoQ is a model for behaviour only.** Its texts, icons and code are not copied.
- **Questions for a lawyer:** GPL or AGPL, the name “OmegaQ” beside “OmegaT”, and whether the patent on [in-context exact matching](https://patents.google.com/patent/US8874427B2) (the idea behind 101% matches) still matters.

This is not legal advice.

### First steps

- [ ] Guido: choose GPL-3 or AGPL-3 for the server.
- [ ] Guido: record in `DECISIONS.md` that Rust is taken up again, replacing the note of 10 November.
- [ ] Guido: pick ten real documents and one real TM that may be used for testing.
- [x] Claude: create the Rust project in `Documents\OmegaRust`, with automatic builds on three systems.
- [x] Claude: write the answer key from the Java version.
- [x] Claude: build the trial grid in GPUI Kit, for you to type in.

### Still needed for later modules

- The Multilingual filter’s source, only if it is newer than the one inside the Java app: module 4 follows that one.
- Real Trados files: TTX, SDLXLIFF and SDLPPX (module 12). Your notes list them as missing too.

## Appendix: where each current feature goes

Every feature entry of FEATURES.md has a module, or is replaced by the new design.

| Module | Entries in FEATURES.md |
| --- | --- |
| 1 Core and project file | Roles, confirming, drafts, LQA; join and split (the logic); locked segments (the logic); PO fields and comments; XLIFF; segmentation per document; language headers and es-XL |
| 2 First working editor | Side-by-side editor; tags as blocks, short tags; broken tags; F4 source editing; join and split in the editor; commands on several segments; speed guard; look, themes, icons; menus and ribbon; interface texts |
| 3 Translation memory | Translation results, match differences, patched insert; match column; concordance; new words in fuzzy matches; analysis and pre-translate (the logic) |
| 4 Everyday file formats | Multilingual Excel/CSV/TSV; structured XML; structured JSON; memoQ and Phrase files; file filter per document; length limits (reading them); round-trip tests; Office, HTML and the common software formats |
| 5 Terms, tags and QA | Glossary pane, term picking, entry window; terms by context ID; matching per term; regex filters; tag detector; remove tags; QA; pixel limits; AutoPick; find and replace; filter bar; sorting; web search |
| 6 Complete editor | Highlights, tracked changes, review files; editor home page; closable panes, tabs, layouts; shortcuts window; Export menu (editor); portable Editor; progress window |
| 7 Projects and resources | Two applications; Workspace window, dashboard, timeline, alerts; wizard, library, import with options; add target languages; Resources window; TM and term base editors; term base import; weighted counts; pseudo-translation; recycle bin and project backups; Export menu (PM) |
| 8 Advanced PM work | Reading, updating and exporting documents; Translate+; slices; views; automated actions; lock by conditions; conflicts; master TM, term extraction, alignment, comparison, kits; progress report; Google Sheets and Drive; Project Hub |
| 9 Server and permissions | Server, accounts, sessions; HTTPS; permissions; all hardening and audit fixes; uploads to disk; server TMs; resources on the server |
| 10 Working together | Assign, auto-assign, deliver; My assignments and sending; live locks and newer texts; translators’ terms to the server |
| 11 Running for customers | Server administration, jobs, logs; Docker; disk space; idle data; the gate; server backups; forget a person; machine translation policy |
| 12 Remaining file formats | Okapi formats; Valve KeyValues; the less common OmegaT formats |
| Replaced by the design | Java 25 and Java memory options; key migration; copies replaced at checkout; table lock files; the Okapi plugin jar; most items of the resources audit |

The user guide, overview and hand tests are written along with each module.
