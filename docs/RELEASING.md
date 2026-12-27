# Making a version for people

## What there is

| File | For |
|---|---|
| `OmegaQ-Editor-X-setup.exe` | Windows 10 and 11: installs for one person, without administrator rights; opens `.omegaq` projects; can be uninstalled |
| `OmegaQ-Editor-X-portable.zip` | The same: a folder that needs no installing; its settings are in `OmegaQ data` beside the program |
| `OmegaQ-Editor-X-linux-x86_64.tar.gz` | Linux, Ubuntu 22.04 or newer: a folder with `install.sh` |

A Mac version comes when the editor has been tried on a Mac.

`crates/omegaq-pack` makes them: it builds the programs, collects the licences of all libraries in `THIRD-PARTY.txt`, and
packs. On your own computer: `tools\pack.cmd` (the installer needs [NSIS](https://nsis.sourceforge.io); without it there is only the
portable version).

## A new version

1. The number: `version` in `Cargo.toml`, and `version = "..."` of our own crates in `crates/*/Cargo.toml`. 0.6.0 is module 6.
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
over an older version keeps everything. Updates by themselves come with the server (module 11), which will say which version
its people should have.
