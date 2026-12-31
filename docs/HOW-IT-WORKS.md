# How Magpie is made

- `core/` holds all the logic and what every screen says. It knows nothing of macOS, so its tests run anywhere.
- `app/` is the Mac side, on AppKit through the [objc2](https://github.com/madsmtm/objc2) crates.

## The core

- `engine.rs` is the heart: keys, clicks and copies go in, and what the Mac side should do comes out.
- `press.rs` follows the paste key from down to up, so that one press is one paste. `tests/press.rs` plays keyboard, engine and front app together.
- `store.rs` writes the encrypted history, `library.rs` keeps it in order, `search.rs` finds things in it.
- `classify.rs`, `fields.rs`, `names.rs`, `links.rs`, `color.rs`, `highlight.rs` work out what a copy is and what to call it.
- `keys.rs` holds which key does what, `settings.rs` the choices, `transforms.rs` the changes before pasting.
- `ui/` says what each screen shows, as plain data.

`cargo run --release -p magpie-core --example bench 2000` times the slow parts with a full history.

## The Mac side

- `app.rs` starts it all and holds the shared state. `tap.rs` hears the keys, `clip.rs` watches the clipboard, `paste.rs` pastes, `guardian.rs` opens Magpie again after a crash.
- `kit.rs` has text styles, colours, tables and the glass or frosted back of floating panels.
- `panels.rs`, `paste_list.rs` and `rows.rs` are what floats above other apps. The list never takes the keyboard.
- `history.rs` and `grid.rs` are the main window, `prefs.rs` and `form.rs` the settings, `setup.rs`, `check.rs` and `demo.rs` the set-up, the self-check and the pictures.

## Rules that keep it safe

- Build every window inside `guard`, so a refusal by macOS is logged and ⌘V stays the ordinary paste.
- Never call AppKit inside `app::with`.
- Ask `kit::has_class` or `kit::can` before using anything newer than macOS 14.
- Quick Look, PDFKit, Vision and ServiceManagement are loaded when first needed (`sys::need`). Don't name their classes before that.
- Calls Magpie can do without are looked up while it runs (`sys::find`), so a missing one never stops it from starting.
- The log and the check report never hold anything that was copied.

## Looking at it with made-up items

**Set Up and Check > Save Pictures…** fills Magpie's windows with invented items and saves pictures of them. Use those for a readme or a bug report, so nobody sees your real clipboard. `Magpie.app/Contents/MacOS/Magpie --check` runs the self-check from Terminal.

## Learned on a real Mac (macOS 27.0.1)

- macOS gives an app the current look only when it is built with a current SDK. The oldest macOS it runs on is a separate number, set in `.cargo/config.toml`.
- `NSImageResizingMode::Stretch` and `::Tile` are swapped on Apple chips in objc2-app-kit 0.3.2. A mask picture set with it made macOS end the app. The frosted back is rounded by its layer instead.
- A table column stays 100 points wide unless it is fitted. `Table::setFrameSize:` does that.
- Reading the words in a picture took 13 seconds the first time, so the check runs its slow parts beside the main thread, and pictures are read by a second, short-lived Magpie whose memory goes away with it.
- When macOS refuses to draw the list, `paste_list::give_up` empties it. Left as it is, the next drawing round would end the app outside any `guard`.
- Two clipboard apps that both catch ⌘V answer the same press. `ALSO_CATCH_PASTE` in `app.rs` lists the ones Magpie looks for, and Set Up then offers to quit the other.

## Icons

The drawings are in `art/`. To make the picture files again:

```sh
cargo build --release --manifest-path tools/iconr/Cargo.toml
mkdir -p build/icon
tools/iconr/target/release/iconr art/icon.svg build/icon 16 32 64 128 256 512 1024
python3 tools/icns.py packaging/AppIcon.icns build/icon
tools/iconr/target/release/iconr art/menu.svg build/icon 36 && cp build/icon/36.png packaging/MenuIcon.png
```

After changing a library, run `python3 tools/notices.py` to write the list of licences again.
