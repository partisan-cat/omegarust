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

- Translator, Reviewer 1, Reviewer 2 confirm, in that order. LQA confirms nothing; whether it can correct texts is said for each project (2026-12-27).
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
- **Not yet:** editing the tags themselves as text (Java's F7);
  closable panes.

## Tags by rule (asked for after module 2, 2026-12-25)

- They can be changed at any time for documents that are in the project: characters, translations and confirmations stay.
  Undo does not go back over it.
- **The 42 ready-made rules of the Java version** (since 2026-12-26; eleven before), with these differences: the rules for
  `%s` and its relatives do not take a space ("50% discount" has no tag), and `</>` belongs to the HTML rule too.
  Compared with Java on nine documents and 57 made-up lines: 6,652 matches of single rules and 7,134 tags of rules one after the
  other, all the same.
- **One rule for both halves of a pair** (Guido, 2026-12-27): `[b]` and `[/b]`, `{b}` and `{/b}` are found by one ready-made rule, where
  Java has two, so there were 39; one for signs in braces, as `{+}` and `{ASTRALS[2+]}`, came from a file of Guido's. An opening one that is never closed is a tag by itself (`[icon]`). A rule for one half
  only can still be written. Java's rules, older projects and templates are read as they are, and their halves are joined.
- **The rules have a window of their own** (Guido, 2026-12-27) when a project is made or documents are added: the page only says which ones
  are on. In a project, *Tags in the texts...* is a page as before.
- **Rules go from top to bottom**, and what would take a part of an earlier one's tag is left. A ready-made rule is put
  where it loses nothing: `{{name}}` before `{name}`, `<a href="{url}">` before `{url}`. One can move it.
- **Pairs**: an opening and a closing tag of the same name have the same number, and the wrong order, or crossing, is
  told. `</>` closes the last one open. A project's old marks get their pairs when its rules are applied again.
- **Suggestions** are Java's tag detector: ready-made rules that find something, and new ones for the document's own codes
  (`[icon:sword]`, `~r~`). When a document is added, the rules that hardly ever find text are on already, the others
  are only offered. One `{0}` is enough for those; others must find two.
- **Files of rules** are those of the Java version's library, and its `regex-filters.json` can be opened.
- **Taking tags out** deletes the marked text from the translations in all languages, with the spaces that would be too
  many, and turns the rules off; confirmations stay, locked segments stay as they are. Undo does not go back over it,
  so it counts first. Turning tags back into text is unticking the rules.
- Expressions from regex101.com and other programs: see *Expressions of other programs* below.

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
- **Not yet:** a TM editor and settings per TM (module 7);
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
  in Android; comments and hidden texts of Office files; INI, subtitles and OpenDocument
  (module 12).

## Terms and QA (module 5, first half, 2026-12-26)

- **A term base is a file** and stays one: tab-separated (`.tsv`, `.txt`), CSV, or TBX (see *TBX files* below). The columns are
  the Java version's, so both read and change the same files. A change reads the file again and replaces only its own
  lines; an entry that somebody else changed meanwhile is not written over.
  - A project uses any number of them for each language, and new terms go into one. Without any, the first term makes one
    beside the project.
  - Keys: Ctrl+E opens the window of an entry with what is selected on both sides, Ctrl+G adds it at once, as in Java. The
    terms are numbered after the matches, for Ctrl+1 to 9.
- **Finding a term** follows Java's rules (`TermMatcher`): capitals, endings, similar words, patterns with memoQ's signs,
  words between, and terms only for some segment IDs (`[ID: PS]` in the note). One difference: other endings are found by
  the same rules as in the TMs, which Java meant to do too but misses ("animaciones" for "animación", "saving" for "save").
  An accent that is missing does not count as another word.
- **QA makes Java's checks**, 27 of them: the 1,200 pairs of the answer key give the same findings with the same words. In the two real
  documents every difference was looked at: repeated texts (Java's list has the translation of another place there) and the
  endings above.
  - The header of a PO and locked segments are not looked at. Digits of other scripts are the same numbers. Bold that
    only the translation has is no extra tag where the format allows it.
  - What is ignored is kept in the project, by segment, check and translation: when the translation changes, it is told
    again. All of a kind can be ignored; for warnings that holds for new ones too, for errors not.
  - The checks are the project's, or a language's own. The file is Java's `qa-profile.json`.
  - **A placeholder counts as a word** when spaces are checked: `{name}.` has no space before the full stop. Java leaves the tag
    out and says there is one: 42 false warnings in the two real documents.
  - **Errors do not stop an export** unless one says so in the QA settings; the message says how many there are. Java stops it.
    A translator alone often exports to look at the file.
- **Library**: `jiff` (Unlicense or MIT) for the local time in the term base; the window's toolkit has it already.
- **The labels of charts** in Word and PowerPoint are translated, on the slide and in the Excel table inside the chart, so
  that they stay translated when somebody opens the chart's data. Java leaves them. A project has them only for documents
  added since; when two labels would get the same text in a table, that table stays as it is.

## Filter, order, find and replace (module 5, 2026-12-26)

- **The filter bar** is above the segments and can be hidden (View). Words in the source and in the translation (both must
  be there), where to look, states (one of those ticked is enough) and the order. It stays on from document to document.
  - A row keeps the number that it has in the document, and does not go away while it is being worked on: only when the
    filter is changed or cleared. Going to a segment that is hidden (F8, Ctrl+G and so on) shows it too.
  - Ctrl+Enter goes on in the order shown. The document's own order is never changed: export, matches and context do not
    know about the filter.
  - *With QA findings* means those of the last QA (F8) and of the segments confirmed since.
  - A new order begins at its first segment. An order by match rate turns the match column on and is made again when
    all rates are there.
- **Find and replace** is a panel under the segments (Ctrl+F, Ctrl+H, F3). Only translations are changed.
- **Find looks in three more places** if one ticks them (Guido, 2026-12-27): the inside of tags, comments and the notes of the file, and the
  string ID with its context. As in Java, these are only found, never replaced. What is beside the text opens in its pane.
  - *Replace all* first lists every change, with ticks. What is locked, or confirmed by a later role, is in the list but
    cannot be ticked. The new texts are drafts, and one Undo takes all of them back.
  - No tag is ever lost: words with a tag in the middle of them are not found.
  - Without *All documents* it looks only in the segments that the filter shows.
  - The filter finds a tag that is written in the text, too: `%s to`.

## Spelling and AutoPick (module 5, 2026-12-26)

- **Dictionaries come with the program** for English (US, UK), Spanish (Spain, Argentina, Mexico), French, German, Italian and
  Portuguese (Brazil, Portugal): 3.7 MB, packed, read when a language is opened. Where a region has none, another one of
  its language is used. Others are added in Settings > Spelling: a `.dic` with its `.aff`, or LibreOffice's `.oxt`.
  - They are the usual Hunspell ones, each under its own licence (`crates/omegaq-core/data/dictionaries/README.md`). The Argentine one
    lacks "podés" and all of them lack "zoom" or "email", in the Java version too: `more.txt` there is our own list of such words.
- **What is not marked**: tags, addresses, words with digits or underscores, words all in capitals or with capitals inside, single
  letters, the words of the term bases, and capitalised words that the source has too (names). The word at the cursor is
  marked once it is finished.
- **A word can be right in two ways**: *Add to my words* (every project, all regions of the language, a plain text file in the
  person's folder) or *right in this project*. The second is the same as *Ignore all of these* in the QA list.
- **Spelling is a check of QA**, a warning. The Java version has no such check, and leaves its settings in the profile as they are.
- **The guesses** are the dictionary's, and after the first three the same words with an accent: "arvoles" gives "arboles", then "árboles".
- **AutoPick** (Ctrl+Shift+Q, as in Java) opens a list at the cursor: the tags, numbers, addresses and terms of the source, in its
  order, with a tick at those that the translation has already. Typing narrows the list; what is already typed before the
  cursor is replaced ("esp" and "espada dorada"). With something selected, a pair of tags goes around it. Numbers go in as the
  source has them.
- **Also corrected in QA**: a translation that ends or starts with a tag that is read as a word was said to have a space there, and
  "a {n} a" to be a word written twice.
- **Library**: `spellbook` (MPL-2.0), which reads Hunspell's files without any C code.

## Length limits, in characters and in pixels (module 5, 2026-12-26)

- **Off until somebody wants it**, as Guido decided for the Java version: without text styles and rules nothing is measured,
  read or shown. Project > Length limits.
- **A text style** is a font file, its size in pixels, and the box: its width and number of lines. **Rules** say which segments have
  which style, width or number of characters: by their name or context, by their comments, or all; for one document or all.
  - What the document itself says goes first: a column or field *Length limit (pixels)* or *Text style*, and `maxwidth` in XLIFF,
    whose unit is pixels unless the file says characters.
  - Rules work at once on documents that are there already. Java reads the document again.
- **The width is that of the font's own letters**, the same as in Java: 23,492 texts in eight fonts (Latin, Arabic, Hebrew, Thai,
  Devanagari, Japanese, Chinese) took the same number of whole pixels, but for six that were rounded the other way. Letters are not moved closer together (kerning), as in
  Java; so where a game does that, its texts are a little narrower than here.
- **Lines** are broken by Unicode's rules, also where a language has no spaces. Different from Java: a word that is wider than the box is
  told (Java cuts it), and the space where a line ends takes no room. Tags take no room; those for a line break (`\n`, `<br>`) break the line.
- **What Java does not have:** a letter that the font lacks is an error of QA. In a game it would be an empty square.
- **A font that is not found** is not replaced by another one: nothing is measured, and QA says so once. Java measures with a font of the
  computer, which gives wrong numbers.
- **Fonts are not put in the project**, since they often may not be passed on. The project knows their path; on another computer they are
  looked for beside the project, or in a folder `fonts` there.
- The limits are for a segment. A paragraph that is cut into sentences is not added up yet.
- **Libraries**: `harfrust` (MIT), `icu_segmenter` (Unicode-3.0) and `unicode-script` (MIT or Apache-2.0); the window's toolkit had them already.
- The project file is version 5. Older programs do not open it; it opens older ones and adds what is new.

## TBX files (module 5, 2026-12-26)

- **They are changed as the other term bases are**; the Java version only reads them. Versions 2 (`martif`) and 3 (`tbx`).
- **A change goes only where the thing is.** Other languages, notes that OmegaQ does not know, comments, spaces and line ends stay as
  they are, so a client gets back his own file with what was changed. An entry that has other languages stays when it is deleted here:
  only its two languages go.
- A new entry has the language's code as the file writes it: `es` where the file has `es`, also in a project for `es-AR`.
- What TBX has no word for (client, project, *only for*, how a term is matched) goes in notes named `x-omegaq-...`, which other programs
  pass over.
- **A TBX that is added gets no new terms by itself**, since it is mostly somebody else's; the switch *New terms go here* turns it on.
  *Save as...* on the page of a term base writes it as TSV, CSV or TBX.

## Expressions of other programs (module 5, 2026-12-26)

- **Tags in the texts > From another program**: one pastes the expression, with its flags, and says whose it is (PCRE, JavaScript, Python,
  .NET, Go, Rust, Java). It is rewritten so that it finds the same in OmegaQ, whose rules have Java's way of writing. What has no equal
  (such as recursion) is refused by its name, never dropped.
  - Compared on 615 expressions and flags with Node, Python, PHP and Java themselves: the same finds, but for six that find nothing at all
    (matches without a letter), which are no tags anyway.
- **A link to regex101.com is not read.** Its interface for programs is not documented and its `robots.txt` asks programs to stay away
  from it, so it could stop working, or be blocked, any day. With a link pasted, the window says so and opens the page. The Java version
  does read it. Guido may decide otherwise.

## LanguageTool (module 5, 2026-12-26)

- **It is a program of its own that the person installs**, off until then. Inside OmegaQ it would be 390 MB and need Java. Settings > Grammar
  takes either its file `languagetool-server.jar`, which OmegaQ starts when it is first needed and ends with its window, or the address of
  a server that is running already, for a whole team.
- **Never the public server** of LanguageTool: it does not allow programs, and a client's texts would leave the company. Its address is
  refused with that reason. Addresses with `https` do not work yet; that comes with the server module.
- **It is a check of QA**, a warning. F8 shows the other checks at once and LanguageTool's as they come, with their number; a segment is also
  looked at when it is confirmed. *Ignore all of these* turns off that one rule, in that project.
- **What it is told**: the translation, with the tags as such; names in tags count as one word. The language of the source goes with it (for false friends), not its text. Not asked for: double spaces,
  capitals at the start and spaces at commas (labels in programs are no sentences), spelling if OmegaQ has a dictionary, and words
  written twice, which QA has itself.
- **Java 24 and newer** refuse the size of LanguageTool's own rule files; OmegaQ starts it with those limits lifted. The first Java that can
  do it is used: `JAVA_HOME`, then the `PATH`.
- It lives in a crate of its own, `omegaq-net`, the only one that uses the network. **Library**: `ureq` (MIT or Apache-2.0), without the
  parts for `https`.
- With this, **module 5 is complete**, except for what Guido finds when he tries it.

## Tracked changes and highlights (module 6, first part, 2026-12-26)

- **As memoQ shows them**, and as Guido asked for the Java version (2026-10-14): what was added is underlined in the colour of
  who did it, what was taken out stands struck through in its place; also in the open segment, while one types.
- **What was taken out is never in the text**, also not in the open box: it is drawn between the letters. So it cannot be edited,
  copied, counted, checked or exported by mistake. In Java it was a special character in the text, which had to be taken out
  again in many places.
- **Whose changes are tracked:** those of the reviewers, by default, as in Java. *Track changes* turns it on or off for the role
  that works, and the project keeps it.
- **By words**, with the rules of the Java version and these differences: what a person changes several times is one change, compared
  with the text before their first one, so something typed and typed back is no change; one word for another is one change to
  accept or reject; what one person added and another took out is known to be both.
- **Accepting changes no text**, so confirmations stay. **Rejecting does**: the old text comes back as a draft. Both can be undone,
  also for a whole document.
- *Accept in document* is about the rows that the filter shows. The filter has two more states: *With tracked changes* and *With
  highlights*.
- Of a long part that was taken out, the text shows the beginning and the end; the pane has all of it.
- **Highlights**: five colours, Alt+1 to Alt+5, Alt+0 for none, in the source too. Without a selection, the word at the cursor. They are
  beside the text and never exported, except to a Word review file. When the text changes they are looked for again near their place.
- The project file is version 6.

## Review files (module 6, first part, 2026-12-26)

- **Word, Excel, XLIFF 1.2, 2.0 and 2.2**, in the shape of the Java version. For the open document, for what the filter shows of it, or
  for all documents, one file each, in a folder `review` beside the project. A file that is there is not written over: it may be
  the one that came back.
- **Word** has the tracked changes as Word's own, Word's tracking turned on, comments, highlights, and each tag locked; only the translations
  can be changed. **Excel comes back too** (in Java it does not), with the texts only. **XLIFF** has each tag as a code with its own text; a
  state in it confirms at the role of who imports.
- **Rows are found by a hidden key**, whatever was done to the layout, and only if the segment still has the same source.
- **What was changed here since the file was made is not written over**: both versions are kept (see "Translation kits, two versions").
- What comes back is a draft with tracked changes under the reviewer's name. Changes that the file does not track are under the
  name of who imports.
- A review file that is dropped on the window is imported, and not added as a document.
- Checked by saving the files of two projects (9,504 segments) anew with LibreOffice: nothing came back changed. Word and Excel
  themselves were not tried.

## Views (module 6, second part, 2026-12-26)

- **Segments of several documents as one list**, as in the Java version and memoQ. A view has only the ids of its segments: the work
  stays in the documents, and nothing is copied.
- **Personal** (Guido, 2026-10-27), and each is for one language. The PM's views for others come with the project manager's app.
- Made from the documents one after the other, from repeated sources (one of each, or all), from a range of numbers of one document,
  from what the filter shows, in its order, or from what *Find all* found.
- *Make again* finds the segments again by the same choices. A view of segments that were found and listed keeps those.
- Rows are numbered through the view; the pane and the status line say the document and the number there. *This document*, in exports
  for example, is the document of the open segment. QA, pre-translation, find and review files work on the view.
- A split segment stays in its views as two. Joining is only possible when the next segment of the document stands right after.
- The project file is version 7.

## Panes, layouts and keys (module 6, second part, 2026-12-26)

- The parts of the side column are panes: closed, moved, beside the segments or under them, alone or together, one under the other or
  as tabs. The lines between them are dragged. No dragging of panes themselves: each has a menu, which works with the keyboard too.
- Three ready-made layouts, and own ones by name. They are the person's, not the project's.
- The page with the keys looks for commands and keys. A key that another command has can be taken from it at once.
- The window opens where it was, unless that is on no screen any more.

## The inside of a tag (module 6, third part, 2026-12-26)

- **F7 opens a box with one tag** (memoQ's *Edit inline tag*): the one at the cursor, or the next one that can be changed. In Java, F7 made
  all tags of the segment plain text, where half a tag could be deleted.
- **Only where the file takes it as it is**: HTML, Android, and what rules or the format mark in texts (`%s`, `{0}`). In Office documents a tag
  only stands for something, and the tags of XLIFF, memoQ and Phrase files belong to the program that made them.
- **Nothing that would break the file:** the element stays the same one, and the attributes must be written right. The end of a pair is not
  changed: its beginning is.
- A changed tag is no mistake: the row says it, and QA has a warning of its own for it ("Tags changed inside").
- When a translation is edited, its own tags count, and not the source's with the same number. Before, a link that the document
  itself had translated went back to the source's when somebody typed in the segment.

## What people install (module 6, third part, 2026-12-26)

- **Windows:** an installer (NSIS) for one person, without administrator rights, and a portable version: the same files, and `portable.txt`,
  which makes the program keep everything in `OmegaQ data` beside itself. **Linux:** an archive with a small install script. **Mac:**
  when the editor has been tried on one.
- `crates/omegaq-pack` makes them, with the licences of all libraries. GitHub runs it for each version tag, installs, starts and uninstalls
  the result on Windows, and puts the files in a draft that Guido publishes. See `RELEASING.md`.
- Microsoft's C library is inside the program, so nothing else has to be installed.
- **Not signed yet.** SignPath Foundation does it for nothing for public projects with a free licence: to be asked when the repository is
  public.
- **No updates by itself, and no question to the internet**: a button opens the page with the releases. The server (module 11) will say which
  version its people should have.
- The version is 0.6.0 for module 6; 1.0.0 is release 1.
- The icon, an omega with the tail of a Q, was drawn for this version and is easily changed (`crates/omegaq-editor/data/icon.svg`).

## Segmentation rules of one's own (module 7, first part, 2026-12-26)

- When documents come in, they can have their own rules: the ready-made ones of the Java version, "split after" and "never split after" any
  text, and regular expressions. A box shows at once how a text would be cut; it starts with a text of the first document.
- "Never" goes before "split", and both before the rules for sentences, which can be left out.
- **They are kept in the project** as an SRX file, for the documents that came in with them, so that the project cuts the same on any
  computer. Sets with a name are the person's, for the next project.
- As before, segments are not cut again once a document is in: remove the document and add it again.

## The page of the project (module 7, first part, 2026-12-26)

- **A language can come later.** All documents get it, with the segments of the import and the translations into it that their files have.
  A table uses its column for that language, or gets a new one when it is exported.
- A column "of the project's only language" becomes that language's own as soon as there is a second one. Otherwise the second
  one would be written over the first.
- **A removed document stays in the project file** with all its work until somebody deletes it for good. Its name is free, so the same
  file can come in again, cut in another way.
- Documents can have another name, with the same ending: the ending says what kind of file it is.
- Progress is in segments, as in the status line; 100% only when it is all.
- The project file is version 8.

## Weighted words (module 7, first part, 2026-12-26)

- The weights of the Java version, which are memoQ's: 0% for 101%, repetitions and 100%; 60% from 75 to 99%; 100% below. They can be
  changed, and are the person's, not the project's.
- A tag can count as some words among the added, edited and deleted ones (0 at first, as in Java).

## The library, templates and new projects (module 7, second part, 2026-12-26)

- **The library is a folder** (`OmegaQ Library` among the person's documents, or another one, which may be shared): `tm`, `terms` and
  `templates`. The files are the usual ones; what is known about a TM or term base (languages, client, project, who made it) is in a
  small JSON file beside it, as in Java. One that somebody puts there by hand works too.
- **New projects get a TM and a term base for each language**, called `{project}-TM-{lang}` and `{project}-TB-{lang}` as in Java, unless
  somebody turns that off; the next project does as the last one did. If the library has one of that name for these languages, it is used.
- Confirmed translations go into the new TM; the ones that are used besides are only read. Without a new one, they go into the first.
- **A template** has the languages, how documents are read and cut, tag rules, TMs and term bases, QA, length limits, tracked changes and
  pre-translation. It is made from the form of a new project or from a project that works well.
- A template decides which tags are marked; what else the program finds in the documents is only suggested.
- The new project is one form in four steps, in any order, and it can be created from any of them. No step has to be seen.
- What the library cannot give is said, and the project is made all the same.
- Pre-translation can go through all languages at once.
- **Not from Java's wizard:** who does which step, and the Project Hub. They come with module 8 and the server.

## Undo and roles (Guido's first tests, 2026-12-27)

- **Undo takes back drafts too**, one step for each time that somebody was in the segment: not each saving, and nothing if the text ended
  as it was. Inside the text box, Ctrl+Z goes back through the typing first. The history does not tell of drafts that were taken back.
- **An earlier role may change what a later one has confirmed, if the project says so**: a tick in step 4 of a new project, on the
  project's page and in templates. Usually it may not (as in Java). If the text changes, the later confirmations are taken back;
  if the same text is confirmed again, they stay.
- **What is selected in the source and in the translation stays highlighted in both** (Guido): it is what a new term is made of. Going to
  another segment or a find clears it.

## The page of the library (module 7, third part, 2026-12-27)

- **Everything that Java's Resources window has for TMs, term bases and project templates**, on one page that opens without a project too:
  new, from a file, entries, add a file's entries, export, copy, rename, delete; who uses it, what was done, earlier versions.
- **Renaming reaches the projects and templates that use it.** A project is a file anywhere here, not a folder in one place, so the program
  knows those that were opened on this computer (the last 300). Others say that the TM is missing.
- **Deleting is in two steps**, as for documents of a project: it can be put back until somebody deletes it for good. In Java it was gone.
- **Earlier versions**: a copy before entries are changed, deleted or added from a file (for corrections one by one: once for each time the
  page is opened, and only for TMs). The last ten stay; Java kept all.
- **A TM is one file while nobody has it open.** Before it is moved, its journal goes into it; if another window has it, that is said.
- **Corrections in a TM are saved at once**, also when one goes to another entry or leaves. There is no Save for the whole, as in Java.
- **"Duplicates" are Java's**: the same source and translation, whatever the string ID. Keeping only the newest loses the contexts of the
  others, so it is never done by itself.
- **Term bases: duplicates are merged**, not deleted: the newest gets the terms and notes of the others. Entries for other segment IDs
  (`[ID: PS]`) are no duplicates.
- The checks of Java's *Check...* (no text, tags that do not match, translation the same as the source, several translations) are choices of
  the list, so that one sees the entries and not only how many there are.
- **Not yet**: Java's file filter templates, language sets. Its automation sets are the actions of a template (module 8).

## Ideas from other tools (module 7, fourth part, 2026-12-27)

- **Any command by its name**: Ctrl+Shift+P, on every page. The last five that were used come first. A command of the grid leaves the page
  that is open.
- **Search and replace in several TMs**: first the list, then the change, only in the entries with a tick. One can look only at entries with
  some string ID or context. The library keeps the earlier version of each of its TMs; taking words out without others for them asks twice.
- **Platforms are a list in the project** (and in templates): a name and the words that its string IDs have. A term is for a platform by
  its name in the rule that was there before (`[ID: PlayStation]`), so term bases stay as they were; in a project without the list, or in
  the Java version, the name is only a word of the ID. "Switch" is not among the usual words: IDs like `Switch_Weapon` have it too.
- The QA check "Term of another platform used" (a warning) says nothing when the ID of the segment names no platform, or when the same
  words are right there by another entry.
- **Known terms go into matches under 100%** when the text has another term at the same place and the term bases know both. Only terms
  written as in the term base (but for capitals), and only when the translation has the old one as often as the source: with another ending
  nobody knows which one the translation needs. Articles are not changed. The rate stays; what was put in is underlined. A switch in the
  settings turns it off. Pre-translation and the rows' rates do not use it yet.
- **The segment in the other languages** is a pane that is off until somebody opens it (View > Other languages). A language that is cut in
  another way shows all of its segments that share a part with this one.
- **zbus 5** (Linux only, through the window toolkit) has a published hole, RUSTSEC-2026-0724, without a corrected version 5: cargo-deny
  fails until the toolkit takes version 6. No exception was made in `deny.toml`; that is for Guido to decide.

## Term lists, the projects page, plural and gender forms (module 7, fifth part, 2026-12-27)

- **A term list with other columns** (CSV, TSV, Excel) gets a page where each column says what it is. The program guesses from the headings,
  those of a memoQ export among them, and one can correct it. Rows with the same ID are one entry. What will happen is counted before
  anything is written: new, changed, the same, without a term in one of the languages. A term base file is never written over: a list that is
  attached to a project becomes a new `.tsv` beside the project.
- **The projects page** shows the projects that were opened on this computer, without opening them for writing: a project that another window
  has open is shown as it was last seen. "Needs attention" is overdue, due within a day, behind (translated a quarter less than the time that has gone by), or
  grown in the last two weeks.
- **Words since the start** are counted from a day after the first document came, so that putting the documents in is not "growth". Deleting
  a document for good is remembered, so that its words count as taken out. "Count from now" starts again. Words are the source words of the
  first language; the page of a project shows them for each language, as some have more plural forms.
- **Plural and gender forms are segments of their own** (ideas 15 and 20), whatever the file's format, when a text can be read by the rules
  of ICU messages. Each language sees the forms that it needs (Unicode's CLDR 49), and the words around the choice are in each form, so that
  nobody translates half a sentence. "Many" of Spanish, French, Italian and Portuguese (whole millions) comes only if the file has it.
- **Left whole**, on purpose: two plurals side by side, a plural in a plural, `choice`, a message with tags of the file inside, and `#` with
  an offset that would move into a select. Splitting them would mean rewriting more of the message than is safe.
- **The export checks itself**: each message is read again before it goes into the file; if it does not have the same choices and
  placeholders, the export stops with an error instead of writing it. 16,000 random messages were written twice and read by the real ICU
  library: 960,000 filled-in texts, no difference. A form that nobody translated goes out with the source text.
- **Documents that are already in a project stay as they were** (messages whole); it is a choice when documents are added, in templates, and
  `--whole-messages` in the command.
- **XLIFF 2.2** with plurals and genders (`pgs`) is read and written by the published text of the standard; its schema files could not be
  reached, so it has not been checked against them.

## New versions of documents (module 8, first part, 2026-12-27)

- **A segment that is still there stays the same segment**, reworded or not: it keeps its id, and with it its comments, history, LQA errors
  and place in views. In Java the new version had other keys, and everything had to follow. The rules of what belongs to what are Java's
  (`Reimport`), but for one: names that only count the texts (1, 2, 3...) are not trusted, since one new text at the top would give each text
  the name of another.
- **102%, 101% and 100%** as in Java: without string IDs, one neighbour with the same text makes it the same place. The same text somewhere
  else keeps its translation, and somebody has to confirm it again.
- **A segment whose source changed begins again.** The old source and translation stay with it: in the Segment pane with what is different, and
  as a match. One can choose that it begins with the old translation, not confirmed.
- **Idea 7**: the filter "Source changed by a new version" shows those until somebody confirms them; QA says when the translation is still the one
  of the old source.
- **The old version is kept whole**, as a document that nobody sees, with a copy of its translations and with the segments that are gone
  and all that belongs to them. Going back to it is an update like any other: first one sees what would change. "Translations from" takes
  them from any version kept. An update cannot be undone with Ctrl+Z, since it has this.
- **Columns of a table follow their headings**, sheets too. When the column of the source, a translation or the ID is not there any more,
  nothing goes on until somebody says what the columns are.
- **Segments that somebody joined or split** stay when their paragraph is as it was. In one that changed, the rules cut again: a joined one is
  offered as the old translation, the parts of a split one are put together. In Java they were only dropped.
- **The header of a PO** keeps its translation when only its dates change; it has to be confirmed again.
- Tried with 8,000 random updates of documents with work in them (nothing lost, the old version as it was, the project in order), and with
  each sample document updated with itself: all 102%, and the same export. 100,000 segments take about five seconds.
- **Schema 9**: `documents.version_of` and `version`, and the table `earlier`.
- **Not yet**: a new version from Google Sheets.

## Query sheets (module 8, 2026-12-27)

- **OmegaQ knows nobody's sheet.** A wizard in a window of its own asks what each column is, which tabs have queries, what the words of the
  status column mean, and which projects this is for. It guesses what it can from headings in six languages; everything can be changed.
  Columns it has no use for are never touched.
- **The format and the file are two things.** The format is for all projects (kept in the library's folder as `query-sheet.json`, so a team
  that shares the library shares it), or of one project, or of a template and the projects made with it. The file is each project's; a template
  can name one for all its projects. A format that all projects have is only replaced when somebody says so.
- **Columns are found by their headings**, so that a column can move, or others can come, without setting it up again.
- **Which segment a query is about:** the string ID, then the context, then the source text, narrowed by the columns with the file and the
  source if there are any. A query by its text alone is about every segment with that text. What fits nothing stands apart in the page, and can be
  connected by hand to the open segment.
- **Whose queries:** those of the own language and those without one (or with a word that is no language, as "All"). The ones of other
  languages have a grey mark and can be read, but are no news, wait for nothing in the filter and are nothing for QA.
- **News** is what somebody else wrote since the person last saw it: a new query, a new answer, another status. It stays under the grid until it has
  been seen. The first time a sheet is read, nothing in it is news.
- **The sheet is looked at every 20 seconds**, in the background, and read only if the file has changed.
- **Asking writes one row** at the end of the right tab: the look of the row above, dates in the way the sheet writes them, the next number,
  the word for a new query. A table of Excel grows with it. Everything else in the file stays as it is.
- **If somebody has the file open in Excel** (or it cannot be written for another reason), the question stays in the project and is written
  later, by itself. OmegaQ never writes over a file that Excel has open.
- **Answers are not written from OmegaQ**: they are the client's and the project manager's.
- **QA** warns of a query without an answer, also when the segment is confirmed.
- **Google Sheets** use the same formats; only where the rows come from is another matter (see "Query sheets at Google" below).

## Screenshots (module 8, 2026-12-27)

- **OmegaQ keeps no pictures.** The project says where they are and what a person said about them; the pictures stay in the client's folder, in
  the Excel file, or on the web.
- **A cloud is a folder.** Google Drive, OneDrive and Dropbox show theirs on the computer, and fetch a file when it is opened. So nobody
  signs in to anything in OmegaQ, and every cloud works. Where the folder is somewhere else on another person's computer (`G:` here,
  `H:` there), they show it once; the part of the path that differs is remembered for the other projects and for query sheets too.
- **Links are fetched only if the person says so**, once, on their own computer; the project cannot decide it for them. Only `https`, without
  signing in, and nothing about the project goes along. A picture that needs signing in opens in the browser. Copies stay on the
  computer (500 MB, a week), unless that is turned off. The system's own encryption is used (`native-tls`), so that a company's certificates count.
- **Signing in to Google** is left for the linked Google Sheets: to read a whole folder an app needs a permission that Google restricts.
- **What belongs to what:** what a person said, then a list, then the rows of Excel documents, then the names of the files. In a name the
  longest string ID counts; an ID of one word counts only if it is the whole name, and a number if it is long. All of a folder that is called
  like a string is of that string.
- **Nobody has to say the columns** of an Excel document: they are known by the string IDs and sources that they have. For a list the same is
  proposed, and can be changed.
- **Pictures in Excel files** are read when they are over the cells, in a cell (Excel 365), in a cell by WPS (`DISPIMG`), or named by a link, `IMAGE` or
  `HYPERLINK`. One that begins at the foot of a row is of the next row.
- **Queries** show the pictures and links of their row. A new question takes the name or link of the first screenshot with it if the sheet has a column for it.
  OmegaQ puts no pictures into Excel files.
- **New ones** (pasted, or dropped on the segments) go into the folder, called like the string, so that the others get them too. "Not of this one" deletes nothing.
- **The pane has a place of its own**, larger than the others, and opens by itself the first time that a project has screenshots.
- **Not yet:** marking a place in a picture, reading the text of a picture (Guido: no), several sizes of the same picture.

## Slices (module 8, 2026-12-27)

- **A slice begins with a paragraph**, and not with any segment as in Java. So joining and splitting segments never touches a border, and a
  document is cut in the same way in every language. Who works on a slice is said for each language.
- **Equal slices** are measured in words, segments or characters. The border goes where it is nearest to the equal share (Java's rule).
- **It works like a document of its own**: pre-translation, QA ("this document") and review files take only the slice that is open. Numbers are those of the
  document, so that two people mean the same segment. Export writes the whole document, since a part of a file is no file.
- **The name of a slice** ("2") is its place. After a new version of the document each slice goes where most of its texts went.
- **The names of people say who does what, and hold nobody back.** That needs the server (module 9).

## Automated actions and the master TM (module 8, 2026-12-27)

- **An action is "when" and "what"**, done in the order of the list. When: documents are added, get a new version, or are finished by the
  translator, reviewer 1 or reviewer 2. What: pre-translate, write an analysis, write a QA report, send to the master TM, export. These are Java's; that
  each step can finish a document is new.
- **A document is finished** in a language when all its segments are confirmed at that step. Locked ones do not count, since nobody can confirm
  them. If somebody changes a segment of a finished document and confirms it again, the actions are done again.
- **They are done by whoever is at the computer** when it happens, in the background: in the editor and in `omegaq import`, `update`, `confirm` and
  `review-in`. With the server, it will do them.
- **Reports** go into the folder `reports` beside the project, with the date and time in their names; none is ever replaced. Exports go where
  exports always go, a folder for each language. A document with QA errors is not exported if the QA settings hold it back.
- **Pre-translation by an action fills only empty segments**, and none that somebody worked on while it was running.
- **What was done is kept** in the project (the last 200 lines), and shown on the page.
- **One that fails does not stop the others.** Stop in the progress bar ends them all.
- **An action of a newer OmegaQ** is kept and not done.
- **The master TM** is one of the project's TMs, one for each language. Its matches are used like the others'. Confirmed segments do not go into it one
  by one: it cannot be the master TM and the one that gets them. It gets translations from an action or the button on the page *TMs*.
- **A translation takes the place** of the one for the same source in the same context; a newer one in the master TM stays.
- **A template** can give its projects a master TM by name (`{client}-Master-{lang}`): the first project makes it in the library, the next ones use it.

## Translation kits, two versions, progress report (module 8, 2026-12-27)

- **A kit** is one zip for one person in one language, at one step: XLIFF files with up to three matches for each segment, the same matches as TMX,
  the terms of these documents as TBX and CSV, and a page that says what to do. These are Java's; that slices go into a kit, and that a kit can
  be XLIFF 2.0 or 2.2, is new. The files are OmegaQ's review files, so one program reads both.
- **XLIFF 1.2 is proposed**, since nearly all programs open it. In 2.0 and 2.2 the matches are only in the TMX.
- **For a reviewer** a segment counts as open until a reviewer has confirmed it, whatever the translator did. So their program shows what is
  left to do.
- **It comes back as the work of the person** it was for, whoever takes it back: the history says their name. What their program calls translated,
  signed off or final is confirmed at their step; the rest goes in without confirming it. Confirmed segments go into the TMs that are written.
- **Which kit it is** is in the files themselves; one XLIFF of it is enough, and other files in the zip do no harm.
- **Newer work is never written over.** If a segment has another text here than when the kit was made, or a later step has confirmed it, both
  versions stay, and a person chooses (*Two versions*). The same now for review files, which only told the numbers of such segments. An
  empty segment is no newer work, nor is the same person's own earlier delivery.
- **Taking the other version** makes it the work of whoever sent it, and takes back the confirmations of later steps. The text that was here is in the history.
- **What waits is kept in the project** until somebody chooses, also when its segment was joined, split or taken out: then its text can be copied. A segment
  with two versions does not go into the master TM.
- **A progress report** counts the words of the source: translated, and confirmed at each step that somebody has used in the project. It says who has a slice
  or a kit that is not back. As a web page in one file, to send or print, and as CSV. Deadlines of each person come with the server.

## Term extraction, alignment, what was changed (module 8, 2026-12-27)

- **Candidates for the term base** are found as in Java: words, and up to eight words in a row, that come back at least so many times, that do not
  begin or end with "the", "of" and the like, and that are not only a part of a longer candidate. In Chinese, Japanese, Thai and other writings without
  spaces, characters in a row. New here: **a guess of the translation**, by the translations that the project has. It is only a guess: nothing goes
  into the term base until somebody has ticked it.
- **"Not a term"** is kept in the project, for everybody who opens it, and can be taken back.
- **Alignment** pairs sentences by their lengths and numbers, as Java does, and then once more by their words: those that came together in the first
  round, and those that look alike in both languages (names, "hospital"). No list of words comes with the program and no AI is used.
  Tried with 3,000 pairs out of a public TM (COVID texts, English and Spanish) after every tenth was put out of place: of the pairs that OmegaQ is sure of,
  97 of 100 were right with Java's way and 99.6 with this one, and it finds 99 of 100 instead of 86. The numbers for other languages are not known.
- **Pairs that OmegaQ is not sure of** are not ticked: somebody has to look at them. Those are the ones with more than one sentence on a side, with
  nothing on a side, or with little in common.
- **Files with string IDs** (JSON, properties, Android...) are paired by those, whatever their order. A file with both languages in it, as a PO, gives its own.
- **What goes into the TM** has the document's name, the sentences around it, and so 101% and 102% matches when the same document comes again.
- **Pairs are not kept** when the project is closed: they are for the TM. "Save for Excel" keeps them.
- **What was changed** compares each translation now with the translator's last text, the first reviewer's, or the one of a moment. A segment that nobody
  has touched counts as not changed; what a document came with counts as the first text. The percent is Java's: characters changed, of the longer text.

## LQA, its report, and corrections to the client (module 8, 2026-12-27)

- **Whether LQA corrects translations** is said for each project, or in its template (Guido). At first it does not: whoever does LQA writes the corrected text
  beside the error, and the translator or a reviewer accepts or rejects it. Where it does, that text goes into the translation at once, and LQA can also
  type in the segments.
- **LQA comes after all steps.** So what it corrects takes back no confirmation, and it confirms nothing. The change is tracked, and the history says that it was LQA.
  An accepted correction is the work of whoever proposed it; the error says who accepted it. If the segment was confirmed, the TMs get the new text.
- **An error** has a kind, how bad it is, a comment, the translation as it was, and what became of it: open, corrected or rejected. Accepting can be undone.
- **The score** is Java's: 1 less the points for each word of the source; points are those of the severity times the weight of the kind. New: a rejected
  error costs nothing. The kinds, weights, points and the score needed are the project's.
- **Who may record errors:** everyone, the reviewers and LQA, or only LQA, as in Java.
- **The LQA report** is an Excel file with the columns that Guido asked for (string ID, source, original translation, translation after LQA with the
  changes in colour, comment, status) and some more, and a second sheet with the score. A segment that LQA changed without recording an error is in it too. The
  layout can follow a template of Guido's when there is one.
- **Corrections into the client's table** (idea 3): what LQA corrected, or everything that changed since a moment, goes into the cells of the same strings of an
  Excel, CSV or TSV file. The string ID says which one it is, and where there is none, the source.
- **The client's file is never changed.** OmegaQ writes a copy in which only those cells are different.
- **A string is not written unless somebody ticks it** if its source is another one there or its cell has another text than was delivered; not at all if it is missing,
  there twice, or a formula.
- **The columns** are guessed as for documents, can be changed, and are known again for the next file with the same headings.


## From Guido's tests of 27 December (sessions 5 to 8)

- **After "Replace all" the caret goes to the translation**, so that Ctrl+Z takes all of it back; it stayed in the box with the new words before, where Ctrl+Z only undid the typing.
- **Pseudo-translation can go into the project**: into the segments without a translation, as drafts and as one change. The files are still the usual way.
- **"Take the tags out of the translations"** turns the rules off, so in the source the codes are plain text afterwards. That is meant so: with the tags still there, QA would miss all of them.

## Query sheets at Google (module 8, 2026-12-27)

- **Everybody chooses their own file.** The first step of the query sheet's wizard asks where it is: in a folder (also one that the app of SharePoint,
  OneDrive, Dropbox or Google Drive keeps on the computer) or at a service. The other steps are the same. OmegaQ knows no sheet, no layout and no company.
- **Only for queries, for now** (Guido). The Project Hub of the Java version, which writes languages from T5 and credits from C11 of one company's sheet, is left out.
  Linked documents and screenshots stay as they are.
- **OmegaQ gets the files that a person chooses, and no others.** Signing in and choosing the file are one step, on Google's own page in the browser (`drive.file` with
  `trigger_onepick`). The Java version asked to read all of Drive and to write in all sheets, which Google restricts and reviews; this permission needs no such review.
- **Each person opens the sheet once.** A project says which file it is (its ID and name) and never who is signed in. Whoever opens it on another computer presses "Sign in...", and
  Google's page shows only that file. Who may open it is decided by its owner at Google.
- **The sign-in is kept in the computer's store for passwords** (Windows Credential Manager, the keychain, the keyring), and never in the settings, the library or a project. Without such a
  store it lasts until the editor closes. "Sign out" forgets it here; at Google it can be taken back under "Third-party connections".
- **The registration of OmegaQ at Google** is a file that anybody can make ([how](REGISTERING.md)). A company chooses its own in the wizard, and it is kept in the library, so a team needs it once. A
  released version can have one built in (`OMEGAQ_GOOGLE_CLIENT` while it is built); then people only sign in. Of a program on people's computers it is no secret, says Google, but it is not in
  the repository either.
- **A Google Sheet is read as an Excel file that Google makes of it**, so dates, pictures, links and hidden tabs work as in Excel files. Google makes none of more than 10 MB.
- **A new query is a new row**, put in below the last one in one change with its cells. So two people who ask at the same moment both keep theirs, which writing in an empty row would
  not promise. Only where the next row is prefilled (a formula, tick boxes) it is written in that one. A question that begins with "=" stays a text.
- **An Excel or CSV file in Drive** is sent back whole, if nobody has changed it since it was read; Google keeps the version before.
- **It is looked at every minute**, by asking only for its version.
- **Not tried against the real Google yet**: a stand-in answers as Google's documentation says.

## Query sheets in SharePoint, OneDrive and Dropbox (module 8, 2026-12-27)

- **One way for all services** (`omegaq-net`: `cloud.rs`, `sign_in.rs`), and a file for what each does its own way. Another service is one more file and one more line in the wizard.
- **A link leads to the file.** Neither Microsoft nor Dropbox has a page where a program on a computer lets people choose one file, as Google has. The link stays in the project with the file's ID, since another person may get at
  the file only by it.
- **The permission is wider than at Google.** Both ask for all files that the person can open; the wizard says so. Microsoft's permission for chosen files needs an administrator to name each file. OmegaQ opens only the query sheet.
- **Nobody's work is written over.** Dropbox takes a new version only if the file is still the one that was read (`update` with its `rev`), and so does Microsoft (`If-Match`). If it is not, OmegaQ reads it again and tries up to five times.
- **While somebody has the file open in Excel**, Microsoft takes no other bytes for it, and a query sheet is open all day. Then the row goes in through Excel's own service, into the open file; in a table of Excel's, as a row of the table.
  A person's own OneDrive has no such service: there the question waits until the file is closed. So does one for a CSV file that is open.
- **In Dropbox, whoever has only the link can read** the sheet, but not ask in it: its owner has to share the file.
- **Dropbox comes back only to an address with a port that the registration names**, so OmegaQ always uses 47218 there. It must not change.
- **Microsoft gives a new key now and then**, and the old one ends after some months; the new one is kept each time. Keys that are too long for the store of Windows are kept in pieces.
- **Not tried against the real services yet**: stand-ins answer as the documentation of both says. **Not built:** Nextcloud and others with WebDAV, and Box.

## The server (module 9, first part, 2026-12-28)

- **A program of its own**, `omegaq-server`: one file without a window, on any computer with Windows or Linux. All of its data is in one folder: `server.db` (people, sign-ins, who does
  what, the book) and one project file for each project, the same as on people's computers. One server for each customer.
- **Libraries**: `axum`, `hyper` and `tokio` for the requests, `rustls` with `ring` and `rcgen` for HTTPS, `argon2` for passwords. All are MIT, Apache-2.0, ISC or BSD. `ring` and not `aws-lc-rs`, as that one needs more tools to build.
- **One check for every request.** The list of requests (`routes.rs`) says for each who may make it, and a function gets a pass that only the check (`gate.rs`) can make. So a request that forgets to ask cannot be written: it does
  not compile. The check runs before anything of a request is read, and once more before it is carried out.
- **The rules are those of the Java version** (`Access.java`): administrators manage everything; a project manager those projects where they are named; a linguist whom somebody names a manager is none. The others see
  the languages, documents and slices that they were given. In turn, or all at the same time; after delivering nothing is changed any more; access can end with the deadline.
- **What somebody may not see does not exist for them**: the answer is the same as for a project or a document that is not there.
- **Who did something is what the server says.** Nothing that a program sends can name another author or another time. Two people cannot have the same name, since projects keep names.
- **Passwords** are kept as Argon2id (19 MiB, two passes). The first one comes from whoever adds the account and has to be changed. A project manager adds linguists and gives them new passwords; other accounts are an administrator's. The last administrator stays.
- **Wrong passwords**: after five with one name the answer waits, up to five seconds, but nobody is locked out by somebody else; after 30 from one address in ten minutes nobody else signs in from there, and whoever is in stays in. An unknown name gets the same answer as a wrong password.
- **HTTPS without work**: the server makes its own authority once, and certificates from it for whatever name or address it is called by. A program shows the fingerprint the first time, and from then on trusts that authority for this server and nothing else. If
  another one answers there some day, nothing is sent. With a certificate from an authority (`--certificate`, `--key`) nobody has to compare anything. Without HTTPS only this computer, or a proxy on it, is answered.
- **Limits from the first day**: 32 KB and 64 lines for the head of a request, 1 MB for its body, 2 GB for a project (`--largest`), 15 to 30 seconds for the next part of anything, 900 connections and 300 from one address, 48 requests at a time and 32 of one account.
  Signing in has places of its own, so that a busy server still lets people in.
- **A project from outside is looked at before it is opened**: it has the tables of a project and nothing else (no triggers, no views), and it is whole. The places of its TMs and term bases are forgotten, since on the server they could be anybody's files.
- **HTTP/1.1 only**, no cookies and no web pages: a page in a browser cannot do anything in somebody's name. The browser editor will say what it needs.
- **Prepared, not built**: a company's own sign-in and a second factor. An account can have several ways to sign in, and the answer to a password can be "something else is needed"; programs know that answer already.
- **Taking a project away** hides it from everybody. Its file stays on the server until module 11 says how things are deleted for good.
- **The book** says who signed in, who tried to, and who changed people and projects, for 90 days. A wrong name is written as "(not an account)", since it is often a password.

## The library of the server (module 9, second part, 2026-12-28)

- **The same files as on people's computers**: a TM is an `.omegatm`, a term base a `.tsv`. They are called by their number in the server's folder `library`; the name that people see is only in the server's database, so no name can lead anywhere.
- **Who may do what is as in the Java version**: project managers and administrators keep the library and see all of it. Linguists get only what a project uses in a language that they work in: matches for the segments that they may see, a search in the
  project and its TMs, a copy of its term bases. They never get a whole TM. The search goes through the whole project, not only one's own slice, as in Java: whoever translates a slice wants to know how the others have said it.
- **What a project uses is said on the server**, for each language, and not in the project's file. A TM can get what is confirmed; one term base gets the new terms. Only managers say so. Linguists may add terms unless the project says that only managers do.
- **Who added a translation or a term is what the server says**, as everywhere.
- **A project brings its TMs and term bases with it**, if the person wants that. What the server has under the same name and for the same languages is used as it is there.
- **A file is read to its end beside the TM first**; a damaged one changes nothing. Then its entries go in, 5,000 at a time, so that others can go on confirming. The state before is kept (the last ten), and one can go back to it.
- **What comes from outside**: a TM file has the tables of a TM and nothing else; a text of more than 16 MB in a TMX is refused, on people's computers too; entities of a file are not looked up; a term base has at most 64 MB. Excel lists get their columns on the person's computer, so the server reads no Excel file.
- **A TM or term base that projects use cannot be taken away**, and what is taken away stays among the server's files until module 11.
- **Measured** in the workspace: 300,000 entries came in in 48 seconds; a search for words in them took 1.5 to 2 seconds (one and the same TM, one search at a time); the server held 86 MB then.
- **Not yet**: correcting single entries of a server's TM or term base from the editor, a TM that gets only finished work (the master TM) on the server, and clients that keep project managers apart from each other.

## Working in projects of a server (module 10, first part, 2026-12-28)

- **The grid works on a copy on the person's computer**, an ordinary project file with the same ids as on the server. So everything works as in a project of one's own (QA, search, terms, views), nobody waits for the network while typing, and
  without a connection the work goes on. There is one copy for each project and language, in the folder `copies` beside the settings.
- **A copy has only what the person may read.** The server makes it by putting that in a new file, not by taking the rest out of a copy: one language, the documents and slices that were given, their history and comments. It does not have the
  documents' files (a multilingual one holds the other languages, a slice's file the whole text), nor the project's client and what else only its managers know.
- **What is done goes to the server segment by segment, as it is in the end**, with the version that the segment had there. Every three seconds the editor sends what is new and asks what is new there; when nothing is, the server answers in about 10 ms.
- **Two people at the same segment**: whoever comes first is in it, and the other text waits beside it, in both copies and on the server, until somebody chooses. The same happens to work that comes after it was delivered, or after a later step has
  confirmed. Nobody's work is written over. Sending the same thing twice, after an answer was lost, changes nothing.
- **The server checks each segment by itself** when it arrives, by the same rules as a single change. A tag in a translation has to be in the source or in the translation that was there: otherwise a copy could put anything into the client's file.
- **When a project has other segments for the person than before** (another document, another slice), the copy is made again, and what was not sent goes over into it. If somebody has worked on segments that are not theirs any more, the older copy stays
  beside the new one, and the editor says where.
- **What was not sent when the program was closed** goes to the server when the person signs in the next time, also from copies that are not open.
- **Term bases** come with the copy, so that terms are underlined at once; new terms go to the server's term base. TMs stay on the server, which is asked for the matches of each segment and for words.
- **Handing in** sends everything first. Whoever handed it in can open it again until a later step has been handed in; a manager always can.
- **Not in a copy**: what needs the whole project is done on the server: joining and splitting, locking, LQA errors and exporting (see the second part below), and documents and languages (see the third part).
- **Measured** in the workspace, with 100,000 segments in one document: a copy is there in 0.5 to 1.5 seconds; sending 200 confirmed segments took 0.1 seconds.

## Joining, locking, LQA and exporting on the server, and who is where (module 10, second part, 2026-12-28)

- **Done at once, or not at all**: joining, splitting, locking and LQA errors change something for everybody, or give out a number that only the server can give. So they are done there while the person waits (a fraction of a second), and need a
  connection. What was not sent before goes first. Everything else works without a connection as before.
- **Joining and splitting is for managers**, as it is by default in the Java version; a project can give it to all who may change the segments. A locked segment is neither joined nor split. Only managers lock.
- **Other copies follow without being fetched again**: the server sends how the paragraphs are cut, and the segments keep their numbers. What somebody had written for a segment that is not there any more waits beside the one in its place; the texts of
  several joined segments wait as one.
- **Ctrl+Z right after joining or splitting** takes it back on the server, if nobody has worked on what came of it. One's own work on it can be taken back first, with the same key. Locking and LQA errors are not taken back with Ctrl+Z; press Ctrl+L again,
  or remove the error.
- **LQA errors**: whoever may record errors in the project does so in the segments that are theirs. Only the one who recorded an error, or a manager, changes or removes it. The translator can still accept a correction after handing in, since LQA comes last.
- **The translated document comes from the server**, with what everybody has done until then; the checks of the project run in the editor before. Linguists get a document that is wholly theirs, in their language. Of a slice there is no document, and a
  table with a column for each language has the work of others in it, so those are for managers. The first Ctrl+D asks for the place, the next ones write over the same file.
- **Who is where** is asked and said with the exchange every three seconds, and is kept nowhere: the server forgets it 12 seconds after somebody was last heard of. One sees only people in segments that one may read. It is a hint and locks nothing: two
  people can still write in the same segment, and then the second text waits beside the first.
- **Corrected from the first part**: a confirmation that somebody took back while the text stayed as it was did not reach the server.

## Documents and languages of a project that is on a server (module 10, third part, 2026-12-28)

- **A manager uses the same pages as in a project of their own**: the page of the project, documents to add, new versions, earlier versions, slices, pre-translation. The server does the work in its project, and the copies of everybody are fetched again
  by themselves. Nobody else sees these pages; the server asks again whether somebody manages the project.
- **A file is sent first and waits there** for an hour, for the person who sent it and for this project only. Then it is said what becomes of it. So what a new version would change can be looked at as often as one likes without sending the file again.
  The largest document is 200 MB.
- **A new version is compared by the server**, with what everybody has done until then, and again at the moment when it is taken. All documents of one request go in, or none.
- **What somebody was writing meanwhile is not lost**: a text for a segment whose source has changed waits beside it (Two versions), or is the match from before. A text for a segment that is gone stays in the older copy, and the editor says where that is.
- **Work that was handed in stays handed in.** The editor tells the manager how many of those have new segments; opening them again is their decision.
- **New documents belong to whoever has all documents of a language**; for the others they do not exist until they are given.
- **New languages** get a TM and a term base in the library of the server, if the manager wants it.
- **Slices are cut there**; who gets which is said in the team of the project. The names typed in the slices of a project on one's own computer mean nothing on a server.
- **Pre-translation uses the TMs of the server.** A manager has it done there, in steps of a second and a half, so that the others go on working; also in all languages. Everybody else fills in their own copy with what the server finds, and that goes the way of
  all their work. Only managers lock.
- **Corrected from module 4**: files with very many texts (flat JSON, CSV, plain text, HTML) were read or written in a time that grew with the square of their size: 100,000 texts in JSON took over a minute to export, now one second. `tests/many.rs` measures it,
  by hand.

## Settings, query sheets and screenshots of a project that is on a server (module 10, fourth part, 2026-12-28)

- **A manager changes the settings in the copy**, on the same pages as in a project of their own: client, subject, domain, description, deadline, platforms, roles, tracked changes, QA, LQA, length limits, query sheet, screenshots, automatic actions. They go to
  the server with the next exchange, and from there into all copies within seconds, which are not fetched again for it. Without a connection they wait like everything else. If two managers change the same one, the last one counts.
- **The server takes each setting by its name and reads it before it keeps it.** One that it does not know, or that is not valid, is refused by itself, and the manager is told. A linguist's program cannot send any.
- **Only managers get** the client, the description and the automatic actions.
- **The query sheet stays where it is**: in a shared folder, or at Google, Microsoft or Dropbox. Every editor reads it and writes in it by itself, with the person's own account; the server never sees it and needs no access to it. A file in a folder that is
  somewhere else on another computer is found once by hand, and then for all projects. How the sheet is made is kept in the project, since everybody has a library of their own.
- **The same for the folder and the list of screenshots.** Pictures inside the project's Excel documents come from the server, one by one and only those at the person's own segments: a copy does not have the documents.
- **What people say about single segments** goes to everybody who has them, also from work without a connection: which query is about it, which screenshots were added or taken away, and which QA warnings are right as they are. Ignoring a kind of warning in the
  whole project is a setting, so it is for managers.
- **The name of a screenshot can only be one in the folder or on the web.** Otherwise a copy could make the programs of others open any place, also one on the network.
- **When a project goes to a server**, the places of its sheet and its screenshots are written out in full, and what the person's library says for all projects goes into it.
- **Tag rules of documents that are in the project** are changed on the server, and the copies are fetched again. A text that somebody wrote before gets the tags that the rules mark now.
- **Automatic actions**: in a project on a server, pre-translation after import and after an update is done, with the TMs that are there, when a manager brings the files. The others (reports, checks, exports into folders, the master TM) need a place that the
  server does not have, so they are not done; the page says so.
- **Only in one's own copy** stay highlights and views.

## Three people on one computer, and what the first run found (2026-12-28)

- **`tools/three-people.cmd`** opens three editors, each with settings, copies and a sign-in of its own; the name of the person is in the title of the window (`window_name` in the settings file). They use the real server over HTTPS.
- **The translator is connected through a cable that can be cut**: `omegaq-cable`, a small program that passes everything on to the server, until somebody presses Enter in its window. Turning off the network of the computer would not do it: a program reaches a server on the
  same computer without it.
- **What one computer cannot show**: a firewall, a name or address that another computer does not find, a slow line, and a clock that is wrong. That still needs a second computer once.
- **A version that a manager takes stays the work of whoever wrote it**, on the server too, with the confirmation that it had. The copy says which version it took; if somebody has changed the segment meanwhile, it is a third version beside it.
- **"Deliver" counts what is missing in the open copy**, not in the list of one's work, which can be from a while ago.

## Backups, what was taken away, and room on the disk (module 11, first part, 2026-12-28)

- **A backup is a plain folder** with the server's database, its certificate, every project, and the library with its earlier versions. It becomes a server again with one command, also on another computer, and without OmegaQ it can still be read: the projects are ordinary project files.
- **One is made every night** (02:00 UTC, `--backup-at`), and soon after the start if one was missed. Fourteen stay (`--keep`). People go on working meanwhile.
- **Each file is opened and looked through when it is written**, and its sum goes into the list of the backup. The newest backup is read again every week, and whenever an administrator asks. A backup that nobody has opened is not one.
- **What nobody has changed takes up no more room**: the file of the backup before is there again (a hard link). On a disk that cannot do that it is copied. Because of this a damaged file could be in several backups, so one that was found damaged is written anew the next time.
- **A file that cannot be read does not keep the others from being there.** The backup says what it lacks, and as long as it lacks something, no older one is deleted.
- **By default the folder is beside everything else**, so that there are backups from the first day. That does not help when the disk breaks, so the program says it at the start and on the page, until `--backups` names a folder on another disk.
- **The backup has what proves to the programs that it is this server**, and the hashes of the passwords: the folder has to be as safe as the server's.
- **After a restore everybody has to sign in again.**
- **One project can be taken out of a backup.** It comes back as another project, with its team, TMs and term bases, and the one that is there now stays as it is: nobody's work since then is overwritten.
- **What somebody takes away is not deleted.** An administrator puts it back, or deletes it for good. Nothing is deleted by itself after a time.
- **With less than 2 GB of room** (`--room`) the server takes no projects, files or exports any more, and makes no backup, but keeps everything that people translate. A disk that is really full is the one thing that a database file does not forgive.
- **Times are UTC**, as everywhere on the server: a night has no hour twice.
- One more library: `fs4`, which only says how much room there is, because Rust itself cannot, and the project has no `unsafe` code.

## Customers, versions and updates (module 11, second part, 2026-12-28)

- **One Linux computer has the servers of many customers**, as the plan of the Java version says, but with fewer pieces: a service of systemd for each customer instead of a Docker container, and no gate that puts servers to sleep. A Rust server
  that does nothing is small, and starts in less than a second. `docs/HOSTING.md` says how.
- **Each customer has an account of the computer, a folder that only it can read, a port and a program version of its own.** The service gets nothing but its folder and connections to this computer.
- **Caddy has the certificates and is the only thing that is reached from outside.** The command writes a small file for each customer and one line in Caddy's own; without Caddy it says what is to be passed on.
- **`customer add` is all or nothing**: if one step does not work, nothing of the customer stays. `customer remove` deletes nothing; it puts the files aside.
- **An update copies the data first, while the server is stopped.** If the new version does not answer, the old program and the old data are there again, and the customers after it are left alone. A new version may change the databases, so the program alone could not go back.
- **Options are in `server.conf` in the server's folder**, one per line, with the names of the command line; what is typed counts more. So one folder is a whole server, and the backups have the options too.
- **On Windows a server is set up with `omegaq-server setup`, but it does not start by itself with the computer yet.** Servers for customers run on Linux; this waits until somebody needs it.

- **Each side says which version of the exchange it has** (`omegaq-speaks`, in every request and answer), and knows the oldest that it still understands (`wire::OLDEST`). Before, a program found out only when it connected for the first time. What is only added does not
  count as a new version; `OLDEST` goes up as rarely as possible, because everybody with an older program has to update then.
- **A program that is too old can still sign in and fetch the update**, and nothing else. Work in its copies goes on, and is sent after the update.

- **The server hands out the editor, but it is not trusted with it.** A version is signed with a key that is on neither the server nor GitHub, and each editor looks at the signature before it reads anything else. Otherwise, whoever gets into one server would get into
  the computers of everybody who works with it.
- **Nobody is updated without being asked.** The start page and the server's page offer the version; the person says when.
- **How a version takes the place of the old one depends on how that came**: the installer waits until the editor is closed and starts it again; the portable version and the Linux folder replace their own files, and put them back if one of them cannot be replaced. An
  editor that somebody has built updates nothing.
- **Only newer versions are offered**, so an old one with a known fault cannot be handed out again, even though its signature is genuine.
- **One key, made by `tools\pack.cmd` on the computer of whoever makes the programs** (Ed25519, with `ring`, which was there already for HTTPS). Several can be known at once, for the day when it has to change.
- **The server says no to a large file before it is sent** ("Expect: 100-continue"), since the first part of this module.

## Logs, forgetting, monitoring and customer versions (module 11, third part, 2026-12-28)

- **The log is one plain file for each day, for 30 days**, with numbers instead of names and never a text of a project, so that it can be passed on. The administrator sees in the tab Server what went wrong lately.
- **Whoever meets an error is told only that something went wrong on the server; the reason is in the log.** What a database says about itself is not for everybody.
- **Forgetting a person takes the name away and keeps the work** (decided for the Java version). A stand-in such as "person-x4k2p9" takes their place in projects, TMs, term bases and the library, so that what one person did is still seen as the work of one. An administrator does it for anybody, a project manager for linguists, nobody for themselves.
- **It cannot be undone, so the name to sign in with has to be typed once more**, and the server asks for it, not only the editor.
- **The account is empty at once; the files follow in the background**, because there can be many. A server that is ended meanwhile goes on after the next start, and if a file cannot be changed it says so and tries again every hour.
- **Names are replaced only where the program itself has put them**, never in translations, comments or other things that somebody has typed.
- **The databases are written anew afterwards**: a name that was replaced would otherwise still be in the unused parts of the file.
- **Backups are not changed.** They would not be what was written that night any more. Instead no backup but the newest gets older than 90 days, also when fewer than `--keep` are left then. A project that comes out of a backup is freed of the names before anybody sees it.
- **`/well` says yes or no to everybody and the reason to nobody**: whoever watches needs no account, and a stranger learns nothing.
- **What makes a program a customer's is one file beside it** (`customer.zip`, made of the folder `customers/NAME`). The program itself is the same for all, apart from the icon and the name that Windows shows of the file. No branches, no other source, and a correction reaches everybody.
- **The profile is looked at when packages are made**, not when the program starts: a wrong text or colour is an error there. A program whose file was damaged later starts as OmegaQ, rather than not at all.
- **Settings of a customer are only the beginning**: what a person changes counts. What is about one person or one computer is left out, so that whoever makes the profile can use their own settings file.
- **Each customer's program has its own folder for settings, by the id and not by the name**, and its own sign-in. Several can be on one computer, beside the usual one.
- **An update says for whom it was made**, inside what is signed, and a program takes only its own.
- **"Made with OmegaQ", the licence and the address of the source stay** in About, whatever a profile says: the GPL asks for it.
- One library more in the packer: `image` (the editor has it anyway), for the sizes of the icon.

## The load simulation (module 11, fourth part, 2026-12-29)

- **It is the test of the Java version, with its data**: 69 people (54 translate, 12 review, 3 manage) in three projects of 50,000, 10,000 and 3,000 strings and three languages, a TM of 300,000 entries for each, about 5 seconds for a segment, 20 minutes. `crates/omegaq-load` can also make data of the same size itself.
- **The made-up people use the same code as the editor**: a copy of their own, work that goes to the server every three seconds, matches, rates of what is in sight, concordance. Meanwhile the managers pre-translate, look at the progress, export, and take in a new version of every document.
- **"Nothing is lost" is counted, not believed**: each text that somebody confirmed and the server took is looked for in the project's file at the end, and every copy is compared with it, segment by segment.
- **The server is also ended hard in the middle** (`--kill`), as in a power cut, and started again. A small run of this kind is among the tests of the server, so it is done on every change.
- **What it showed first: one project has one thread, and that did too much.** Whoever saved something waited for somebody else's search in the TMs. Now each language of a project is searched in a thread of its own (`searching.rs`), which gets what has changed in the order in which it was saved. What is confirmed is in the TM a moment later for that reason; the project itself has it before the answer.
- **The progress of a project is counted without reading its texts**, and "what is new" looks only at the segments that somebody has touched since (`project/touched.rs`), not at all of them. The test builds of the server compare both ways each time.
- **Pre-translation searches while the project is free**, 100 segments at a time. What somebody has changed meanwhile is left alone.
- **Measured** (20 minutes; a small Linux computer with 2 processors, which the made-up people used too):

| | Java (12 processors, Windows) | Rust, first run | Rust now | Rust, ended hard in the middle |
|---|---|---|---|---|
| Texts that somebody confirmed | 13,345 | 14,329 | 15,382 | 15,379 |
| Lost | 0 | 0 | 0 | 0 |
| Memory of the server, at most | 1,876 MB, and 719 MB for its jobs | 869 MB | 817 MB | 801 MB |
| Sending work in the large project, half are under | 189 ms | 68 ms | 5 ms | 4 ms |
| The same, 95 of 100 are under | 5.5 s | 663 ms | 12 ms | 11 ms |
| Opening the large project, when 36 people do at once, half are under | about 25 s | 15 s | 0.3 s | 0.3 s |
| The same, 95 of 100 are under | | 19.5 s | 3.6 s | 2.9 s |
| Its progress | 31 ms | 2.9 s | 97 ms | 96 ms |
| Concordance | 824 ms | 263 ms | 181 ms | 184 ms |
| A new version of the large document | 45 s | 6.0 s | 3.8 s | 3.5 s |

  The computers are not the same, so the times say only how large the difference is about. `tools\load.cmd` does the run on Windows.
- **Whoever works on a segment that a new version of the document takes away keeps the work in the older copy**, and nowhere else (0 to 2 segments in a run). That is not counted as lost, but the report names it.
