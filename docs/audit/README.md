# Audits of OmegaQ in Rust

Five audits made from 2026-12-26 to 28 in another conversation, on a separate Linux copy of this folder. That
conversation wrote nothing here but this folder and `tools/check-all.cmd`.

| File | What it is about |
|---|---|
| `AUDIT.md` | Modules 1 to 4, commit `e60731e`. Eleven findings. |
| `AUDIT-module-5.md` | Module 5, the folder as it was at 14:35 UTC. Five findings. All eleven of `AUDIT.md` were still open then. |
| `tests/audit_regressions.rs` | Six tests, for findings 1, 2, 3, 4, 7 and 9 of `AUDIT.md`. Goes in `crates/omegaq-core/tests/`. |
| `tests/audit_module5.rs` | Two tests, for findings 2 and 5 of `AUDIT-module-5.md`. Goes in `crates/omegaq-core/tests/`. |
| `tests/audit_module5_net.rs` | One test, for finding 3 of `AUDIT-module-5.md`. Goes in `crates/omegaq-net/tests/` as `audit_module5.rs`. |
| `AUDIT-module-6.md` | Module 6, the folder as it was at 18:21 UTC. Seven findings. All sixteen of the first two audits were still open then. |
| `tests/audit_module6.rs` | Nine tests, for findings 1 to 7 of `AUDIT-module-6.md` and one small note. Goes in `crates/omegaq-core/tests/`. |
| `AUDIT-module-7.md` | Module 7, first and second part, the folder as it was at 20:14 UTC on the 26th. Seven findings. All 23 of the first three audits were still open then. |
| `tests/audit_module7.rs` | Eight tests, for findings 1, 2, 3, 5 and 6 of `AUDIT-module-7.md` and two small notes. Goes in `crates/omegaq-core/tests/`. |
| `AUDIT-modules-7-9.md` | The rest of module 7, module 8 and the first part of module 9 (the server), the folder as it was at 03:52 UTC on the 28th. Six findings. 29 of the 30 of the first four audits were still open then. |
| `tests/audit_modules7to9.rs` | Seven tests, for findings 1, 3, 4, 5 and 6 of `AUDIT-modules-7-9.md`. Goes in `crates/omegaq-core/tests/`. |

The project is audited as it was at 03:52 UTC on 28 December; each report says what was run and what was only
read. On those files all tests here were run:
`an_xliff_review_file_is_one_change_to_take_back` passes (finding 2 of module 6 was fixed on the 27th), the other 32
tests fail, as they should until their findings are fixed.

**Where to begin**, of all that is open: finding 1 of `AUDIT.md` together with finding 3 of `AUDIT-modules-7-9.md`
(a document's name can lead out of the project's folder, and an action now exports by itself); finding 1 of
`AUDIT-modules-7-9.md` (a new version of a JSON file can empty the document); finding 2 of `AUDIT.md` together
with finding 2 of `AUDIT-modules-7-9.md` (a very long paragraph is slow, and on the server it makes everybody wait).

## Using the tests

Every test fails until its finding is fixed (one passes now, see above), so they are kept here, where they are not
built. Move a test in together
with its fix. They are formatted and pass clippy.

    cargo test --release -p omegaq-core --test audit_regressions
    cargo test -p omegaq-core --test audit_module5
    cargo test -p omegaq-net --test audit_module5
    cargo test -p omegaq-core --test audit_module6
    cargo test -p omegaq-core --test audit_module7
    cargo test -p omegaq-core --test audit_modules7to9

The two speed tests of `audit_regressions.rs` are meant for `--release`. `a_grammar_answer_with_numbers_too_big` fails
only without `--release`.

## What needs a decision from Guido first

- Which TMs, term bases and fonts a project file may open by itself (finding 5 of `AUDIT.md`, finding 1 of
  `AUDIT-module-5.md`).
- How much a package may unpack to (finding 6 of `AUDIT.md`).
- Whether the "vos" forms go into the es-AR dictionary (finding 5 of `AUDIT-module-5.md`).
- Whether "Reject all" goes on until no change is left (finding 7 of `AUDIT-module-6.md`).
- Whether a project remembers library TMs and term bases by the library and not by a full path (finding 4 of
  `AUDIT-module-7.md`); it goes with the first decision above.
- Whether a kit that brings work for documents that were not in it is refused whole, or only those rows are left
  out (finding 5 of `AUDIT-modules-7-9.md`).
- Whether a name on the server is closed for a while after some wrong passwords (first small note of
  `AUDIT-modules-7-9.md`).
- The exception for `zbus` in `deny.toml` (`DECISIONS.md` asks for it; `cargo deny` fails until then).

## Checks on Windows

`tools/check-all.cmd` runs the project's own checks on Windows and writes what they say to
`samples/audit/results.txt`. It changes nothing in the project.
