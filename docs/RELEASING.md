# Making a version for people

## What there is

| File | For |
|---|---|
| `OmegaQ-Editor-X-setup.exe` | Windows 10 and 11: installs for one person, without administrator rights; opens `.omegaq` projects; can be uninstalled |
| `OmegaQ-Editor-X-portable.zip` | The same: a folder that needs no installing; its settings are in `OmegaQ data` beside the program |
| `OmegaQ-Editor-X-linux-x86_64.tar.gz` | Linux, Ubuntu 22.04 or newer: a folder with `install.sh` |
| `OmegaQ-Editor-X.omegaq-update` | All of these in one signed file, for servers that hand out the editor |
| `OmegaQ-Server-X-linux-x86_64.tar.gz`, `…-windows-x86_64.zip` | The server; see [HOSTING.md](HOSTING.md) |

With the name, logo and colours of a customer: `tools\pack.cmd NAME`, see [CUSTOMERS.md](CUSTOMERS.md).

A Mac version comes when the editor has been tried on a Mac.

`crates/omegaq-pack` makes them: it builds the programs, collects the licences of all libraries in `THIRD-PARTY.txt`, and
packs. On your own computer: `tools\pack.cmd` (the installer needs [NSIS](https://nsis.sourceforge.io); without it there is only the
portable version).

## A new version

1. The number: `tools\version.cmd 0.7.0` writes it in every file that has it. 0.6.0 is module 6.
2. `git commit`, then `git tag v0.6.0`, then `git push --follow-tags` (or `git push origin v0.6.0`).
3. GitHub makes the files (Actions > Release, about 20 to 40 minutes) and puts them in a **draft** under Releases. Only
   you see it.
4. Try the files. Then write what is new, and press *Publish release*.

To try it all without a version: Actions > Release > *Run workflow*. The files are in a draft called "test", which you can
delete.

## Signing

Without a signature, Windows says "Windows protected your PC" the first time (*More info > Run anyway*), and some companies do not
let it run at all.

- **[SignPath Foundation](https://signpath.org)** signs free software for nothing. It wants a public repository with a free licence, and
  releases that GitHub builds from it. Windows then names "SignPath Foundation" as the publisher. **This is the one to ask for,
  once the repository is public.**
- Microsoft's Artifact Signing costs 9.99 dollars a month. It is for companies, and for persons only in some countries.

The step goes in `.github/workflows/release.yml`, between building and packing: first the two programs are signed, then the
installer.

## Newer versions

The editor never asks the internet by itself. *Settings > About > Look for a newer version* opens the page with the releases. Installing
over an older version keeps everything.

**With a server**, an administrator puts one file there, and every editor that signs in offers the new version: *Update now*
fetches it, puts it in its place and starts again. The file is signed, and an editor takes only what was signed with a key
that it knows, so that nobody who gets into a server gets into the computers of its people.

- **The key** is made by `tools\pack.cmd` the first time (`omegaq-pack key`): `%APPDATA%\OmegaQ Rust\release.key`. It is a secret:
  it never goes to GitHub, and **a copy of it belongs in a safe place**. Without it there are no more updates for the
  editors that know only this one. Its public half is a line in `crates/omegaq-net/data/release-keys.txt`: commit that file.
  Editors that were built before that take no updates.
- **The file:** `tools\pack.cmd` makes it for this computer's kind. For all kinds: download the files of the release from
  GitHub into one folder, then `cargo run --locked -p omegaq-pack -- sign --out FOLDER --version X`.
- **Another key:** `omegaq-pack key` adds a line; keep the old one until everybody has an editor that knows both.
- An editor that is too old for the server can still sign in and update.
