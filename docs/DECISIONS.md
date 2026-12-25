# Decisions

The decisions made for the Java version (`C:\OmegaQ\Source\docs\DECISIONS.md`) hold here too, unless this file
says otherwise. They are copied here one by one, when the module that needs them is built.

## The Rust version (2026-12-24)

- **Rust**, not Java or C#. Rust and C# were compared the same day with two small test
  programs (a TM search and a server): Rust held far less memory. Not measured on finished apps.
- **Open source.** GPL-3 or later. Still open: AGPL-3 for the server.
- **Work folder** `Documents\OmegaRust`; repository `partisan-cat/omegarust`. The Java version stays as it is in
  `C:\OmegaQ`: nothing here changes it.
- **Order:** Editor, then PM, then server. A module is finished when Guido has used it.
- OmegaT's code may be read and translated; its copyright notices are then kept in the file.

## Workflow (from the Java version; `omegaq-core/src/workflow.rs`)

- Translator, Reviewer 1, Reviewer 2 confirm, in that order. LQA confirms nothing and cannot edit.
- The steps work at the same time by default: a reviewer need not wait for the step before. A project can make them
  go in turn.
- Nobody goes back over a later step's confirmation: that step reopens the segment first.
- Changing registered text takes back the confirmation of whoever changed it and of everyone after.

## The editor (2026-12-24)

- **GPUI Kit** for the windows: gate A passed (`docs/ROADMAP.md`, module 0). Its text box needs the corrections in
  `trials/grid/vendor/gpui-base/CHANGED.md` until its authors take them.
- **Arrow keys in right-to-left text are each user's choice** (Guido): "as read", the reading order, as Windows and
  Chrome do; or "as seen", always where the arrow points, as macOS and Firefox do. For Left and Right, also with Shift.
  It matters only where Hebrew or Arabic meets English words or numbers. It is a setting of the user, not of the
  project, under Settings > Editor > Right-to-left languages, with a sample sentence to try it on. Default "as read",
  until native speakers say otherwise. Both exist in the trial grid (`set_visual_arrows`). Built in module 2.
- In right-to-left text the arrow of a short tag name turns, as a bracket does: `◂1` opens, `1▸` closes.

## Core and project file (module 1, 2026-12-24)

- **What nobody translated stays as it was, to the last byte.** A document is kept whole in the project, and the export
  puts the changed paragraphs into those same bytes. It does not write the file anew, as the Java version does.
- **A project is one file** (`.omegaq`, an SQLite database), not a folder. Each change is on the disk before the program
  goes on. One program at a time has it open. While it is open there is a second file beside it, `-wal`, which belongs to
  it: do not copy or sync the project then.
- **A tag is one character** of the text, with its code beside it. So a tag cannot be cut or half deleted. `%s` in a PO
  file is a tag too, as in Java; in XLIFF it is not, as in Java.
- **Segments have a number for good.** A joined or split one is new and knows what it was made of, so its history goes
  on; the ones beside it keep theirs. Join and split are per target language and only inside a paragraph. A split
  leaves the translation with the first part and takes back its confirmations; a join keeps those of the steps before
  one's own, if both parts had them. Not in files that come already cut (`seg-source`).
- **Sentence rules** are OmegaT's, kept inside the project, so it cuts the same with any later version. Each document can
  have its own, or none (a segment for each paragraph).
- **Translations already in a file** are given to their sentences when source and translation have the same number of
  them; Java dropped them. If not, the segments stay empty and the export keeps what the file had. They are not
  confirmed. A "fuzzy" one is a draft; one made for an older source (`#| msgid`) is left for the TM (module 3).
- **Drafts are not exported.** A paragraph of which only some sentences are translated is exported with the others in the
  source language, and marked: `fuzzy` in PO, `needs-translation` in XLIFF where the file uses states.
- XLIFF states, only where the file already has them: `translated`; `signed-off` when a reviewer confirmed.
- An XLIFF target equal to its source, with no state or `new`, counts as not translated.
- PO: `Language` and `Plural-Forms` in the header are set for the target, and the plural forms it needs are added or
  removed, as in Java. A file in an old encoding that lacks a character becomes UTF-8, and its header says so.
- **The header of a PO file is a segment** (Guido, 2026-12-25): the English PO is uploaded, and its header is translated
  in its segment. It is always one segment; Java cut it at the "?" of its plural rule. What is typed there stays: a
  `Language` of the target language, and `Plural-Forms` if they were changed, also when they have another number of
  forms (the segments of the plurals follow at once). What was left as in the original is set for the target.
- **Not yet:** choosing what each PO comment is for (context, length limit), as Java's PO fields; it comes with the
  import options. Java's option for PO files whose `msgid` is a name, not a text.

## The first working editor (module 2, 2026-12-25)

- **One window**: start page, then the grid. A new project is made from its documents in one form; the project file goes
  beside the first one. An English PO that says `Language: en` does not make English the target.
- **Keys** as in the Java version (Ctrl+Enter, Ctrl+B, Ctrl+J, Ctrl+T, Ctrl+L, F9, F11, Ctrl+D...). Each person can change
  all of them. Ctrl+T splits where the cursor is in the source, as memoQ does; there is no separate box for it.
- **Undo**: Ctrl+Z first takes back what was typed; then, one by one, confirmations, copies, locks, joins and splits, also
  those of many segments at once. It says in which segment. It is saved, and the history says so. Up to 200 changes
  since the project was opened.
- **Drafts** are saved a second after the last key, and when leaving the segment.
- **Wrong tags** are outlined in the text and explained under it: missing, too many, not in the source, crossed, in the
  wrong order, half a pair. Confirming is still possible, with a warning.
- Level bars are green when every step used in the document is done.
- **Export** writes to a folder of the language beside the project, over the file of the last time, and says how many
  segments have no translation and how many have wrong tags. It does not stop for them.
- Settings are in `%APPDATA%\OmegaQ Rust`, apart from the Java version's.
- Icons: Lucide (ISC), the ones of the toolkit, not Tabler as in the Java version.
- Three more free licences are allowed for libraries (`deny.toml`): 0BSD, CC0-1.0, BSL-1.0. The toolkit needs them, and
  they fit GPL-3.
- **Not yet:** recording LQA errors (the role only reads and comments); editing the tags themselves as text (Java's F7);
  the filter bar, find and replace, and closable panes come with their modules.
