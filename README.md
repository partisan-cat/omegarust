# OmegaQ in Rust

A translation (CAT) tool with an editor, a project manager app and a server, written from scratch in Rust.
It will replace the Java version of OmegaQ, which stays in use meanwhile.

**State:** module 6, all but moving existing projects over, and module 7 (projects and resources: templates, the library with its TMs and term bases, platforms, a page with all projects, plural and gender forms as segments), and of module 8 the new versions of documents (Translate+) and query sheets in Excel, CSV or Google Sheets (in a folder, at Google, in SharePoint, OneDrive or Dropbox), screenshots beside the strings, slices, automated actions, the master TM, translation kits, progress reports, term extraction, alignment, a report of what reviewers changed, and LQA with its report and corrections into the client's table. Of module 9 there is a first server (`tools/server.cmd`), with accounts and permissions; the editor puts projects there, and of module 10 there is a first part: people open what they have to do in the grid, and their work goes to the server by itself; they see who is in which segment, and join, split, lock, record LQA errors and export there. A manager adds documents, new versions and languages there and pre-translates. The settings of such a project, its query sheet and its screenshots are in everybody's editor. The server makes a backup every night, which one command makes a server of again; one command sets up the server of a customer on a Linux computer (`docs/HOSTING.md`), and servers hand out signed new versions of the editor (module 11, first three parts); a customer can have the editor with their own name, logo, colours and server (`docs/CUSTOMERS.md`); `tools/three-people.cmd` opens three editors to try all of it alone. The editor opens Word, Excel, PowerPoint, HTML, JSON, XML, YAML, Android, RESX, properties, plain text,
CSV, PO, XLIFF 1.0 to 2.2, MQXLIFF and MXLIFF files, and they go out again translated, with matches from TMs (TMX in and out),
concordance, analysis and pre-translation, term bases (TSV, CSV, TBX), QA, a filter bar with sorting, find and replace, tag rules, spelling, AutoPick, limits in characters or pixels, LanguageTool if it is installed,
tracked changes, highlights, review files for Word, Excel and other
translation programs, views across documents, and panes and layouts.

- [Roadmap](docs/ROADMAP.md): 14 modules, three releases, three gates
- [Decisions](docs/DECISIONS.md)
- [Making a version](docs/RELEASING.md)
- [Servers for several customers](docs/HOSTING.md), and how large a computer has to be (measured with `tools/load.cmd`)
- [The editor with a customer's name](docs/CUSTOMERS.md)
- [Registering OmegaQ at Google, Microsoft and Dropbox](docs/REGISTERING.md)

## Build and test

    cargo test --workspace
    cargo run -p omegaq-cli -- help
    cargo run --release -p omegaq-editor

## Licence

GNU General Public License, version 3 or later (see [LICENSE](LICENSE)).
