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
  closable panes.

## Tags by rule (asked for after module 2, 2026-12-25)

- They can be changed at any time for documents that are in the project: characters, translations and confirmations stay.
  Undo does not go back over it.
- **The 42 ready-made rules of the Java version** (since 2026-12-26; eleven before), with these differences: the rules for
  `%s` and its relatives do not take a space ("50% discount" has no tag), and `</>` belongs to the HTML rule too.
  Compared with Java on nine documents and 57 made-up lines: 6,652 matches of single rules and 7,134 tags of rules one after the
  other, all the same.
- **One rule for both halves of a pair** (Guido, 2026-12-27): `[b]` and `[/b]`, `{b}` and `{/b}` are found by one ready-made rule, where
  Java has two, so there are 39 now. An opening one that is never closed is a tag by itself (`[icon]`). A rule for one half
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
- **What was changed here since the file was made is not written over**; those segments are listed by their numbers.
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
- **Not from Java's wizard:** deadlines, who does which step, automated actions and the Project Hub. They come with the project
  manager's app (module 8) and the server.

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
- **Not yet**: search and replace in several TMs (Guido's choice 19), term files with other columns, Java's file filter templates, language
  sets and automation sets.
