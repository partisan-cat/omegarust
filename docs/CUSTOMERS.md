# A version of the editor for a customer

A customer can have the editor with their own name, logo, colours and texts, which already knows their server: whoever gets it
installs it and signs in. All of it is in **one folder**, `customers/NAME`. There is no other source for a customer.

`customers/example` is one to copy from. The other folders in `customers` never go to GitHub (`.gitignore`): keep a copy of them.

## The folder

| File | What it is |
|---|---|
| `customer.txt` | **The only one that has to be there.** Its lines are below |
| `icon.png` | the icon of the program: a square, 256 pixels or more. Windows' sizes are made of it |
| `logo.png` | the picture beside the name on the start page, about 36 pixels high there |
| `colours.json` | the colours that are not the usual ones, for `dark` and `light`. Their names are in `crates/omegaq-editor/data/tokens.json` |
| `texts-en.txt` | texts that are not the usual ones. Their names are in `crates/omegaq-editor/data/texts-en.txt` and `crates/omegaq-core/data/texts-en.txt` |
| `settings.json` | how the settings are at first. **The easy way:** set your own editor as they should have it, and copy your `%APPDATA%\OmegaQ Rust\editor.json`. What is about you (your name, your projects, your server, …) stays out by itself |
| `project.json` | how a new project begins: steps, tracked changes, QA, LQA, limits, actions. **The easy way:** save a template in the editor, and copy its file from `Templates` in the library |

`customer.txt`:

    id = acme
    name = Acme Translate
    server = acme.example.com
    support = Questions? Write to localization@acme.example

- **id**: up to 20 small letters, digits and hyphens. Nobody sees much of it, but the person's settings are kept in a folder of that
  name: **it stays the same for ever**. The name can change.
- **name**: letters, digits, spaces, dots and hyphens. It takes the place of "OmegaQ" in all texts.
- **server**: as people would type it. **fingerprint**: only if the server makes its own certificate; the server shows it when it starts.
  With both, nobody is asked to compare it.
- **support**: a line that is shown at the sign-in and in *Settings > About*.

*Settings > About* also says that the program is made with OmegaQ, that it is free software, and where its source is. That cannot be
changed: the licence (GPL-3.0) asks for it. **So the source has to be public, or you give it to the customer in another way, before they get the program.**

## Look at it, and make it

1. `tools\customer.cmd acme` starts the editor with that folder. Your own editor and its settings stay as they are.
2. `tools\pack.cmd acme` makes the installer, the portable version and the signed update in `dist\acme`. First it reads the folder:
   a text or a colour that the program does not have is an error, and it tells you which colours are too near to each other to be read.

The files for Linux are made on a Linux computer: `cargo run --locked -p omegaq-pack -- --customer customers/acme --out dist/acme`.

## New versions

The administrator puts `acme-X.omegaq-update` on the customer's server (*Server > OmegaQ for everybody*), as with the usual editor. Each
program takes only what was made for it: the update of one customer is offered neither to another one's program nor to the
usual one.

Several of these programs can be on one computer. Each has its own settings, copies, library folder and sign-in.
