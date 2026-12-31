# Magpie

<img src="docs/icon.png" width="96" alt="Magpie's icon">

A clipboard history for the Mac that you use without leaving the keyboard. Hold **⌘**, tap **V** to go through what you copied, let go to paste. A quick ⌘V stays the ordinary paste.

Written in Rust on Apple's own controls. No account, no statistics, no subscription.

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

- **3.1.0, the version here,** passes its 101 tests and builds with Apple's tools on macOS 27, for Apple chips and Intel. Nobody has opened it on a real Mac yet.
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
