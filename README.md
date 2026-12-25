# OmegaQ in Rust

A translation (CAT) tool with an editor, a project manager app and a server, written from scratch in Rust.
It will replace the Java version of OmegaQ, which stays in use meanwhile.

**State:** module 3. The editor opens PO and XLIFF 1.2 files, and they go out again translated, with matches from TMs (TMX in
and out), concordance, analysis and pre-translation. There are no other formats, terms or QA yet.

- [Roadmap](docs/ROADMAP.md): 14 modules, three releases, three gates
- [Decisions](docs/DECISIONS.md)

## Build and test

    cargo test --workspace
    cargo run -p omegaq-cli -- help
    cargo run --release -p omegaq-editor

## Licence

GNU General Public License, version 3 or later (see [LICENSE](LICENSE)).
