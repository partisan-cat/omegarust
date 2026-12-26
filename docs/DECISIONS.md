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
- **What nobody has confirmed goes in the exported file, or stays out**: each person chooses it (Settings > Export; Guido,
  2026-12-25). It goes in at first, drafts too, as the grid shows it; until then drafts stayed out, as in Java. When it
  stays out, the file is as if it was not translated. What came with the file and nobody changed stays either way; a
  guess of the file stays marked as one.
- **A paragraph translated in part** is exported with its other sentences in the source language, and marked: `fuzzy` in PO,
  `needs-translation` in XLIFF where the file uses states.
- XLIFF states, only where the file already has them: `translated`; `signed-off` when a reviewer confirmed.
- An XLIFF target equal to its source, with no state or `new`, counts as not translated.
- PO: `Language` and `Plural-Forms` in the header are set for the target, and the plural forms it needs are added or
  removed, as in Java. A file in an old encoding that lacks a character becomes UTF-8, and its header says so.
- **The header of a PO file is a segment** (Guido, 2026-12-25): the English PO is uploaded, and its header is translated
  in its segment. It is always one segment; Java cut it at the "?" of its plural rule. What is typed there stays: a
  `Language` of the target language, and `Plural-Forms` if they were changed, also when they have another number of
  forms (the segments of the plurals follow at once). What was left as in the original is set for the target.
- **A `msgid` is always the source text** (Guido, 2026-12-25). For an hour or two of module 3 the program guessed that some
  PO files have names there; that guess is gone. Which part of an entry is what comes with the options of the formats.
- **XLIFF 2.0, 2.1 and 2.2** (2026-12-25): units, segments and what is between them, codes, notes, `translate`,
  `canResegment` and the size restriction. A unit with one segment is cut by the sentence rules, one with several is
  not. States: `translated`, `reviewed` (reviewer 1), `final` (reviewer 2). The 78 valid files of the standard's own test
  suite come back as they were, and translated they are valid by its schema (two use elements of 2.2 that the schema of
  2.0 lacks).
- **A line break in a text** can stay there as a tag, `\n`, and then starts no new segment (Guido, 2026-12-25). It is chosen
  when documents are added, as is a segment for each whole paragraph, entry or cell.
- **Not yet:** choosing what each PO comment is for (context, length limit), as Java's PO fields; it comes with the
  import options.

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
- **The scroll bar is about the whole document** (Guido, 2026-12-25), always there, and no longer or shorter while one
  scrolls. Rows with a short text take one line; the others are laid out after opening, some in each picture (about 1 ms
  a row), and have a guess until then. The toolkit's list alone only knows the rows it has drawn.
- **Not yet:** recording LQA errors (the role only reads and comments); editing the tags themselves as text (Java's F7);
  the filter bar, find and replace, and closable panes come with their modules.

## Tags by rule (asked for after module 2, 2026-12-25)

- Eleven ready-made rules, most from the Java version, and one regular expression of one's own. When a document is added,
  the rules that surely find tags are chosen already; square brackets, entities and escapes are only offered.
- They can be changed at any time for documents that are in the project: characters, translations and confirmations stay.
  Undo does not go back over it.
- Such a tag is one piece: `<b>` and `</b>` are not known as a pair yet. Pairs, several rules of one's own, their order and
  the preview come in module 5.

## TM (module 3, 2026-12-25)

- **A TM is one file** (`.omegatm`, an SQLite database) for one pair of languages, wherever one likes. Several projects can
  use it at once on one computer. Not over a network folder: that is what the server is for (module 9). This replaces the
  "own file format" of the roadmap: SQLite needs no repair after a crash, and is as small in memory.
- **The score is Java's**, which is OmegaT's: words without capitals, endings, small words ("the") and numbers; 100% only
  for the very same text. So "Open {0} files" and "Open file" are 99%: look at the tags. Endings and small words are known
  for English and Spanish sources; in other languages every word counts as it is written, and scores differ from Java's.
- **101%**: the same text with the same name or the same neighbours; **102%**: both.
- **Matches come from all TMs of the project and from the project itself**, its segment itself left out. Under 60% they
  are not shown. A click or Ctrl+1 to Ctrl+9 puts one in: always with the segment's own tags, and with its numbers when
  only numbers differ (so there is no separate "patched" command).
- **Confirming writes to the TMs** that are set to take it: the first one of a project is, others are only read unless one
  says so. The same text in the same place gets the new translation; elsewhere it is a new entry. Taking back a
  confirmation does not take the entry out.
- **Concordance** (Ctrl+K) looks on both sides, with what is selected in the segment, and guesses the translation.
- **Pre-translation** is one change: one Ctrl+Z takes all of it back. It confirms only what is asked, and never when another
  translation is as good or a tag is missing.
- **Analysis**: memoQ's bands, all documents together, so a text of one document is a repetition in the next. Words inside
  tags do not count (Java counted them), nor do no-break spaces as characters.
- **TMX** in and out, any encoding; names and neighbours as memoQ writes them. A damaged file leaves the TM as it was.
- **Not yet:** a TM editor and settings per TM (module 7); the tag weight and weighted words of the analysis (module 7);
  automatic insertion of the best match when a segment is opened.

## Everyday file formats (module 4, 2026-12-25)

- **Only what is translated is written.** Every format goes back into the file's own bytes: with nothing translated the
  file is the same to the last byte, and in Word, Excel and PowerPoint the other parts of the package are not even
  unpacked. Java writes most of these files a little differently.
- **What is guessed when a document comes in is kept with it** (the columns, the fields, the encoding), so that it is always
  read the same way, also by a later version.
- **JSON and XML** are made of entries with fields: text, name (context ID), comment, length limit. Java's guess is used, and
  each field can be set by hand. Texts of a list under a name are taken too (Java left them out), and texts that are in no
  entry are listed, so that nobody misses them.
- **Tables** (Excel, CSV, TSV): Java's column guesser, with the same answers. New: a language without a column gets a new one
  when the file is exported, with its code above it. A cell that has a translation or a length limit is one segment; the
  others are cut into sentences.
- **An Excel file is a table only if its headings say so** (a source, and a translation or a name). Otherwise it is a
  document, and all its texts are translated. One can choose the other. Java took every Excel file for a table.
- **Word and PowerPoint**: the look that most of a paragraph has is the text's own, and every other one is a pair of tags
  with a readable name (`<b>`, `<link>`). Differences that nobody sees (language, spelling marks, the spacing of letters)
  make no tags: the Arabic sample has 339 pairs, where Java had 5,471. Links or formats around a whole paragraph make none.
  - The table of contents is not translated twice: its lines get the translations of the headings.
  - The names that Office gives to pictures and the prompts of slide layouts ("Click to edit...") are no texts;
    alternative texts are.
  - For Arabic, Hebrew and the like, paragraphs, tables and slides turn to the right; from those into other languages, to
    the left. Bold, italics and size have a second name in Word for these scripts, which is set too.
  - Tracked changes count as accepted in the paragraphs that are translated. Accept or reject them before.
- **Bold, italics, underlined and struck through are shown as they look**, not as tags (Guido, 2026-12-25), in Word,
  PowerPoint, Excel, HTML, and where a bilingual file says that a tag is one of them. Sizes, colours, fonts and links
  stay tags. The look of a whole paragraph is shown too, also when it comes from a style of Word, a cell of Excel or a
  heading of HTML. In the project file they still are pairs of tags; only the text box hides them (`faces.rs`).
  - The translation can be bold where the source is not, and the other way round, in those four formats; in the others
    only as often as the source is.
  - Keys: Ctrl+Shift+B, I and U, since Ctrl+B goes to the next segment that is not confirmed, as in Java.
  - Ctrl+Z takes back what was typed, not a change of bold; the same key again does.
  - Not known: bold that comes from the layout of a slide or the style of a table.
  - On Linux, a full stop right after a bold Arabic or Hebrew word is drawn on its wrong side: `cosmic-text` puts the parts
    of one word in the order of reading (`ShapeWord::build`). Windows and macOS draw text by themselves. To be reported.
- **A length limit counts** the characters without the tags and the marks of direction, as in Java; until 2026-12-25 the
  editor counted the short names of the tags too.
- **Pseudo-translation** is Java's: accented letters, 30% longer, brackets, and the segments over their limit. It writes
  files in the folder `pseudo` beside the project and changes nothing in it.
- **Excel documents**: a text that many cells share is one segment. The names of the columns of a table, and the formulas
  that use them, follow the translated headings; otherwise Excel says that the file is damaged. Formulas are worked out
  again when the file is opened.
- **HTML**: titles, alternative texts, buttons, the description for search engines. `translate="no"` is kept out. The language
  and the direction of the page change.
- **Android**: the names of the strings are their context IDs, the comments their notes; `translatable="false"` stays out;
  `\'` is shown as `'`. Java took the comments for texts. Plural forms are those that the file has.
- **YAML**: numbers, yes and no are no texts. What is written is read once more, so that a translation with a colon does not
  break the file.
- **memoQ and Phrase**: memoQ's segments stay as they are. Confirmations come in with the person's name and go out as memoQ's
  statuses (translator, reviewer 1, reviewer 2); Phrase's never further than the step the file is for. Locked rows are left
  out, as in Java. Rows that nobody touched keep their status and history.
- **Encodings**: UTF-8 unless the file says another one; text, CSV and HTML that are not valid UTF-8 are read as
  windows-1252, old properties as ISO 8859-1. One can choose another.
- **Libraries**: `zip` and `flate2` (packages), `saphyr-parser` (YAML), all MIT or Apache-2.0.
- **Not yet:** which PO comment is what; the root key of Rails' YAML (`en:`) stays `en:`; more plural forms than the file has,
  in Android; comments and hidden texts of Office files; regex tags in pairs (module 5); INI, subtitles and OpenDocument
  (module 12).
