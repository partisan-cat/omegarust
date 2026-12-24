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
