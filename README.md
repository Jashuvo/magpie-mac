![Magpie: copy it once, find it again whenever you need it](docs/pictures/banner.png)

# Magpie

[![Tests](https://github.com/Jashuvo/magpie-mac/actions/workflows/ci.yml/badge.svg)](https://github.com/Jashuvo/magpie-mac/actions)
![macOS: 14 or later](https://img.shields.io/badge/macOS-14_or_later-black)
![Rust: Apple controls](https://img.shields.io/badge/Rust-Apple_controls-b7410e)
![Chips: Apple and Intel](https://img.shields.io/badge/Chips-Apple_and_Intel-555)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)

[Screenshots](#screenshots) · [What it does](#what-it-does) · [Status](#status) · [Privacy](#privacy) · [Build it](#build-it)

A clipboard history for the Mac that you use without leaving the keyboard. Hold **⌘**, tap **V** to go through what you copied, let go to paste. A quick ⌘V stays the ordinary paste. No account, no statistics, no subscription.

| Who it is for | What you get |
|---|---|
| You copy a second thing and lose the first | The last 500 copies, one key away |
| You fill in forms from emails and invoices | Just the total, the date or the address, picked out for you |
| You worry what a clipboard app keeps | An encrypted history on your own Mac, and no copies that password managers mark as private |

## How it works

```mermaid
flowchart LR
  A[You copy something] --> B{Marked private?}
  B -- yes --> C[Not kept]
  B -- no --> D[(Encrypted history<br/>on this Mac)]
  D --> E[Hold ⌘, tap V] --> F[Let go: pasted]
```

## Screenshots

### The list, while you hold ⌘

![The list over another window, with a copied sentence picked](docs/pictures/1-list.png)

### Paste just one part

![An invoice text split into its total, number and date](docs/pictures/2-one-part.png)

### The whole history

![The history window with kinds and collections on the left](docs/pictures/3-history.png)

![The history window in dark colours](docs/pictures/4-history-dark.png)

These are Magpie's own windows on a Mac, showing made-up copies. **Help > Save Pictures of Magpie…** makes the same set on your Mac.

## What it does

- **Paste anything from before:** text, links, pictures, files, colours and code, sorted by kind.
- **Find it:** search as you type, also by your own notes and by the words inside copied pictures.
- **Paste several:** pick a few and paste them together, or one after the other.
- **Change it first:** without formatting, in capitals, text out of a picture, single pages of a PDF.
- **Pick out a part:** the total, the date or the email address of a longer text.
- **Keep it in order:** pins and collections, and an undo for what you deleted.
- **Your keys:** every key can be changed.

| Key while the list is open | What it does |
|---|---|
| V, arrows | go through the history |
| let go of ⌘ | paste |
| A | paste without formatting |
| F | search |
| T | one kind only: links, pictures, code |
| M | pick several |
| Space | see it full size |
| / | show every key |

## Status

Please read this before you rely on it.

- **3.1.0, the version here,** passes its 101 tests and builds with Apple's tools on macOS 27, for Apple chips and Intel. Its windows have been opened on one Mac with macOS 27, in a test copy with made-up data, which is where the pictures come from. Nobody has used it for real work yet, so its keys, pasting and clipboard watching are not checked.
- **3.0.3** ran on one Mac with an Apple chip and macOS 27.
- Nobody has tried it on an Intel Mac or on macOS 14, 15 or 26, though it is built to run there.

## Privacy

Everything stays on your Mac. The history is encrypted, with its key in your keychain, and by default holds 500 copies for 30 days. Copies that password managers mark as private are never kept. Magpie goes online for one thing only, the names of links you copied, and only after you turn that on. More in [SECURITY.md](SECURITY.md).

## Build it

You need a Mac with macOS 14 or later, Apple's Command Line Tools (`xcode-select --install`) and [Rust](https://rustup.rs). For the current look of macOS, use the tools for macOS 26 or later.

```sh
scripts/build-app.sh               # for your kind of Mac
scripts/build-app.sh --universal   # Apple chips and Intel in one app
```

Then drag `build/Magpie.app` into **Applications** and open it. It shows which permission it needs and why. Without the permission it works too: ⌃⌘V opens the list, Return copies your pick, and ⌘V pastes it.

macOS forgets that permission after every new build unless you sign with a certificate of your own. [docs/SIGNING.md](docs/SIGNING.md) shows how, in three steps.

To run the tests, on any system: `cargo test -p magpie-core`

## Take it off again

Quit Magpie, move the app to the Trash, and delete `~/Library/Application Support/Magpie`, `~/Library/Caches/Magpie` and `~/Library/Logs/Magpie.log`. In Keychain Access, delete the entry **Magpie history**.

## More

- [docs/HOW-IT-WORKS.md](docs/HOW-IT-WORKS.md): how the code is laid out, and what was learned on the way
- [CONTRIBUTING.md](CONTRIBUTING.md), [CHANGELOG.md](CHANGELOG.md)
- Licence: [MIT](LICENSE). The libraries it uses: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)

Written with Claude, Anthropic's AI assistant.

Magpie is not made or endorsed by Apple or by any app it can paste into.
