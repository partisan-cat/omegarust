# The answer key

What the Java version reads, finds and writes, so that the Rust version can be checked against it. `AnswerKey.java` only
calls the classes of the installed Java version (`C:\OmegaQ\Source\build\install\OmegaQ_PM`) and changes nothing there.

The key is in `samples/answer-key/`, which is **not in Git**: it holds the texts of the samples (`docs/SAMPLES.md`).
To make it again: `tools\answer-key\make-answer-key.cmd` (about a minute). It has to be made again only when the samples
or the Java version change.

## What is in it

| Where | What |
|---|---|
| `about.json` | the Java version it came from, and counts |
| `documents.json` | each document: the filter that read it, segments, words; how the written files differ from the originals |
| `segments/<project>/<document>.jsonl` | one line per segment: text, id, neighbours, tags and their code, words, the translation in the file, comment |
| `written/<project>/untranslated/` | the files the program writes when nothing is translated |
| `written/<project>/marked/` | the same with every text between `«ñ ` and ` 字»` |
| `sentences/` | the sentence rules (SRX) and 1,258 paragraphs with the sentences they were cut into |
| `tm/*.entries.jsonl`, `tm/*.matches.jsonl` | two TMs as read; 1,000 texts searched in each, with every match from 50% and its score |
| `tm/analysis-*.json` | the analysis of the nine English documents against each TM |
| `tm/words.jsonl`, `tm/concordance.jsonl` | how texts are cut into words; 148 concordance searches |
| `tm/stems-en.txt`, `tm/stems-es.txt` | every text of both TMs with the words that Lucene compares it by (`stems/StemKey.java`, added for module 3) |
| `columns/columns.jsonl` | what the column guesser says of 1,500 tables and 2,620 headings (`columns/Key.java`, added for module 4) |
| `tags/*.json` | what the 42 ready-made tag rules find in the documents and in `tags/*.txt` here, each alone; the rules that the detector suggests, and what those find together (`tags/TagKey.java`, added for module 5) |
| `qa/<document>.jsonl` | QA findings on the translations in the documents, with the terms of `terms.tsv` |
| `qa/cases*.jsonl` | 1,200 pairs, each with a known fault or none, and the findings |

Projects: `en-es` (nine documents), `en-es-plain-excel` (the workbook read as plain Excel), `ar-en` (the Arabic one),
`formats` (small files of other formats, in `formats/` here, from the Java version's test data).

## Using it

- A difference is not always a mistake in Rust. Known weak spots of the Java version, to decide on when their module comes:
  - sentences: it cuts after "p." in "p. 12", "Av." in "Av. Corrientes" and "EE." in "EE. UU.", and not after "؟";
  - an entry cut into several sentences loses the translation it had in the file, and its "fuzzy" mark;
  - each sentence of an entry lists every `%s` of the whole entry;
  - an approved XLIFF unit shows its translation as the source; a file whose `target-language` is another one than the
    project's comes back without the translations;
  - a Latin-1 PO is written in UTF-8 while its header still says Latin-1;
  - it writes most documents a little differently even when nothing is translated.
- Word, PowerPoint, Excel and OpenDocument files are compared part by part: the time stamps in the ZIP differ each time.
  MQXLIFF and MXLIFF files hold the date they were written.
- `translation` in `segments/` is the document's own; the QA and the analysis also use the translation a repeated text
  gets from another document of the project.
- Checked on 2026-12-24: the 31,304 segments of `en-es` and the files written untranslated are the same as those of the
  program itself started in the normal way; made twice, the key is the same.
- `columns/Dump.java` made `crates/omegaq-core/data/language-names.txt` and `language-samples.txt` from the Multilingual
  filter (version of 2026-11-06), whose classes it reads.
- The three `corners` files were written for module 1 and added to the key later the same day.
- The Rust tests that use the key are `crates/omegaq-core/tests/answer_key_*.rs`. Where there is no key (on GitHub) they
  say "skipped" and pass.
