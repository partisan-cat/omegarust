# Audits of OmegaQ in Rust

Four audits made on 2026-12-26 and 27 in another conversation, on a separate Linux copy of this folder. That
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

What changed in this folder after 20:14 UTC on 26 December is not audited: the batch of 03:56 UTC on the 27th (tag
rule pairs, Find in more places, Undo for drafts, earlier roles) and the rest of module 7. On that batch the
project's checks and all tests here were run: `an_xliff_review_file_is_one_change_to_take_back` passes now (finding
2 of module 6 is fixed), the other 25 tests still fail.

## Using the tests

Every test fails until its finding is fixed (one passes now, see above), so they are kept here, where they are not
built. Move a test in together
with its fix. They are formatted and pass clippy.

    cargo test --release -p omegaq-core --test audit_regressions
    cargo test -p omegaq-core --test audit_module5
    cargo test -p omegaq-net --test audit_module5
    cargo test -p omegaq-core --test audit_module6
    cargo test -p omegaq-core --test audit_module7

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

## Checks on Windows

`tools/check-all.cmd` runs the project's own checks on Windows and writes what they say to
`samples/audit/results.txt`. It changes nothing in the project.
