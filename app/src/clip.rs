//! Watching the clipboard and writing to it.
use crate::app::{self, store};
use crate::media;
use crate::util::{in_background, log, now, on_main, on_main_after};
use magpie_core::engine::Fx;
use magpie_core::library::Library;
use magpie_core::model::*;
use magpie_core::settings::is_private_type;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::sel;
use objc2_app_kit::*;
use objc2_foundation::*;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::SeqCst};
use std::sync::mpsc;
use std::sync::OnceLock;

/// The clipboard's own counter, as of the last time we looked.
static SEEN: AtomicIsize = AtomicIsize::new(-1);
pub static BLOCKED: AtomicBool = AtomicBool::new(false);
const PAGE_NAME: &str = "public.url-name";

fn board() -> Retained<NSPasteboard> {
    NSPasteboard::generalPasteboard()
}

/// Whether macOS lets us read copies made in other apps (a choice since macOS 15.4).
fn may_read(pb: &NSPasteboard) -> bool {
    if !pb.respondsToSelector(sel!(accessBehavior)) {
        return true;
    }
    let b = pb.accessBehavior();
    b != NSPasteboardAccessBehavior::AlwaysDeny && b != NSPasteboardAccessBehavior::Ask
}

fn unsaved(why: String) {
    app::act(move |e, _| {
        e.lib.on_clipboard = None;
        e.lib.unsaved = Some(why);
        e.refresh()
    });
}

/// Looks a few times in the next moments, for right after a copy. All of them, since some apps change the
/// clipboard twice for one copy. A look that finds nothing new costs a few millionths of a second.
pub fn soon(at: &'static [i64]) {
    for ms in at {
        on_main_after(*ms, look);
    }
}

/// Some apps empty the clipboard first and fill it a moment later, without macOS counting that as another
/// change. So an empty clipboard is looked at again before it is believed. False once that was done.
fn look_again(n: isize) -> bool {
    static LAST: AtomicIsize = AtomicIsize::new(-1);
    static TRIES: AtomicIsize = AtomicIsize::new(0);
    if LAST.swap(n, SeqCst) != n {
        TRIES.store(0, SeqCst);
    }
    let t = TRIES.fetch_add(1, SeqCst);
    if t >= 3 {
        return false;
    }
    on_main_after([40, 150, 500][t as usize], move || {
        if board().changeCount() == n {
            SEEN.compare_exchange(n, n - 1, SeqCst, SeqCst).ok();
            look();
        }
    });
    true
}

/// Looks at the clipboard, and keeps what is new. Cheap when nothing changed.
pub fn look() {
    if app::DEMO.load(SeqCst) {
        return;
    }
    let pb = board();
    let n = pb.changeCount();
    if n == SEEN.load(SeqCst) || store().is_none() {
        return;
    }
    SEEN.store(n, SeqCst);
    if !may_read(&pb) {
        if !BLOCKED.swap(true, SeqCst) {
            log("macOS does not let us read the clipboard");
            app::window_changed();
        }
        return unsaved("A copy macOS did not let Magpie see".into());
    }
    if BLOCKED.swap(false, SeqCst) {
        app::window_changed();
    }
    let types: Vec<String> = pb.types().map(|t| t.iter().map(|s| s.to_string()).collect()).unwrap_or_default();
    if types.iter().any(|t| t == uti::OWN) {
        // We put this there. After a restart we no longer know which entry it was.
        if app::with(|e| e.lib.on_clipboard.is_none() && e.lib.unsaved.is_none()).unwrap_or(false) {
            unsaved("What you pasted last".into());
        }
        return;
    }
    if types.is_empty() {
        if look_again(n) {
            return;
        }
        app::act(|e, _| {
            e.lib.on_clipboard = None;
            e.lib.unsaved = None;
            e.refresh()
        });
        return;
    }
    if types.iter().any(|t| is_private_type(t)) {
        return unsaved("A private copy, like a password".into());
    }
    let front = NSWorkspace::sharedWorkspace().frontmostApplication();
    let app_name = front.as_ref().and_then(|a| a.localizedName()).map(|s| s.to_string()).unwrap_or_default();
    let app_id = front.as_ref().and_then(|a| a.bundleIdentifier()).map(|s| s.to_string()).unwrap_or_default();
    let (paused, skip, max) = app::with(|e| (e.cfg.paused, e.cfg.skip_apps.contains(&app_id), e.cfg.max_item_mb * 1_000_000)).unwrap_or((false, false, 50_000_000));
    if paused {
        return unsaved("Copied while recording is paused".into());
    }
    if skip {
        return unsaved(format!("A copy from {app_name}, which Magpie never keeps"));
    }

    let mut c = NewContent { app: app_name, app_id, ..Default::default() };
    c.files = file_paths(&pb);
    let get = |t: &str| pb.dataForType(&NSString::from_str(t)).map(|d| d.to_vec()).filter(|d| !d.is_empty());
    if c.files.is_empty() {
        c.text = pb.stringForType(&NSString::from_str(uti::TEXT)).map(|s| s.to_string());
        let texty = c.text.as_deref().is_some_and(|t| !t.trim().is_empty());
        if texty && types.iter().any(|t| t == PAGE_NAME) {
            // Some browsers hand over the page's name together with its address.
            c.page = pb.stringForType(&NSString::from_str(PAGE_NAME)).map(|s| s.to_string()).unwrap_or_default();
        }
        if texty {
            for t in [uti::HTML, uti::RTF, uti::RTFD, uti::URL] {
                if types.iter().any(|x| x == t) {
                    // A huge styled copy of a short text is not worth its space.
                    c.reps.extend(get(t).filter(|d| d.len() < 4_000_000).map(|d| (t.to_string(), d)));
                }
            }
        } else {
            for t in [uti::PDF, uti::GIF, uti::PNG, uti::JPEG, uti::TIFF] {
                if types.iter().any(|x| x == t) {
                    if let Some(d) = get(t) {
                        c.reps.push((t.to_string(), d));
                        break;
                    }
                }
            }
        }
    }
    if pb.changeCount() != n {
        SEEN.store(-1, SeqCst); // It changed while we were reading, so look again right away.
        return on_main_after(10, look);
    }
    if c.is_empty() {
        if look_again(n) {
            return unsaved("The newest copy".into());
        }
        return unsaved("Something Magpie can't show".into());
    }
    if c.size() > max {
        return unsaved(format!("A large copy, {}, too big to keep", human_bytes(c.size())));
    }
    // Until it is stored, the first row stands for "what is on the clipboard", so a quick ⌘V is right.
    if !c.reps.is_empty() && c.text.is_none() || !c.files.is_empty() {
        app::act(|e, _| {
            e.lib.on_clipboard = None;
            e.lib.unsaved = Some("The newest copy".into());
            e.refresh()
        });
    }
    let _ = keeper().send((c, n));
}

fn file_paths(pb: &NSPasteboard) -> Vec<String> {
    let mut out = vec![];
    if let Some(items) = pb.pasteboardItems() {
        for i in items.iter() {
            if let Some(s) = i.stringForType(&NSString::from_str(uti::FILE_URL)) {
                // Finder hands out numbered references; ask for the real path.
                let path = NSURL::URLWithString(&s).and_then(|u| u.filePathURL()).and_then(|u| u.path());
                if let Some(p) = path {
                    out.push(p.to_string());
                }
            }
        }
    }
    out
}

/// One worker keeps copies in the order they were made.
fn keeper() -> mpsc::Sender<(NewContent, isize)> {
    static TX: OnceLock<std::sync::Mutex<mpsc::Sender<(NewContent, isize)>>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<(NewContent, isize)>();
        std::thread::spawn(move || {
            while let Ok((c, n)) = rx.recv() {
                objc2::rc::autoreleasepool(|_| {
                    crate::util::guard("keeping a copy", || keep(c, Some(n)));
                });
            }
        });
        std::sync::Mutex::new(tx)
    })
    .lock()
    .unwrap_or_else(|e| e.into_inner())
    .clone()
}

/// Adds sizes and small pictures. Slow for big pictures, so never on the main thread.
fn enrich(c: &mut NewContent) {
    if !c.files.is_empty() {
        // Folders are left out: adding one up can take minutes.
        c.weight = c.files.iter().map(|f| std::fs::metadata(f).ok().filter(|m| m.is_file()).map(|m| m.len())).sum();
    }
    if let [f] = &c.files[..] {
        let small = std::fs::metadata(f).is_ok_and(|m| m.is_file() && m.len() < 100_000_000);
        if small && has_ext(f, IMAGE_EXT) {
            if let Ok(d) = std::fs::read(f) {
                c.pixels = media::pixel_size(&d);
                c.thumb = media::thumb(&d);
            }
        } else if small && has_ext(f, &["pdf"]) {
            if let Ok(d) = std::fs::read(f) {
                c.pages = media::pdf_pages(&d);
                c.thumb = media::pdf(&d).and_then(|d| media::pdf_page_image(&d, 0, 128.0));
            }
        }
        return;
    }
    if c.text.as_deref().is_some_and(|t| !t.trim().is_empty()) {
        return;
    }
    let Some((t, d)) = c.reps.first_mut() else { return };
    if t == uti::PDF {
        c.pages = c.pages.or_else(|| media::pdf_pages(d));
        c.thumb = c.thumb.take().or_else(|| media::pdf(d).and_then(|d| media::pdf_page_image(&d, 0, 128.0)));
    } else {
        if t == uti::TIFF {
            // TIFF is unpacked and very large; PNG holds the same picture in far less.
            if let Some(p) = media::to_png(d) {
                *t = uti::PNG.into();
                *d = p;
            }
        }
        c.pixels = c.pixels.or_else(|| media::pixel_size(d));
        c.thumb = c.thumb.take().or_else(|| media::thumb(d));
    }
}

/// Stores a copy. `at` is the clipboard's counter when it was read, or None for something we just pasted.
pub fn keep(mut c: NewContent, at: Option<isize>) {
    enrich(&mut c);
    let _one = loop {
        // While made-up items are shown, a real copy waits for the real history.
        while app::DEMO.load(SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let g = app::SAVING.lock().unwrap_or_else(|e| e.into_inner());
        if !app::DEMO.load(SeqCst) {
            break g;
        }
    };
    let Some(st) = store() else { return };
    let it = match Library::prepare(c, &st, now()) {
        Ok(Some(i)) => i,
        Ok(None) => return,
        Err(e) => {
            log(&format!("could not write to the history: {:?}", e.kind()));
            app::trouble(Some("The history could not be saved. Your disk may be full.".into()));
            return;
        }
    };
    let still = at.is_none_or(|n| SEEN.load(SeqCst) == n);
    let to_read = wants_reading(&it) && at.is_some();
    let nameless = (it.kind == Kind::Link && it.page.is_empty()).then(|| it.text.clone());
    app::act(move |e, t| {
        let id = e.lib.insert(it);
        if still {
            e.lib.on_clipboard = Some(id);
            e.lib.unsaved = None;
        }
        let cfg = e.cfg.clone();
        e.lib.trim(&cfg, t);
        let mut fx = e.refresh();
        fx.push(Fx::Save);
        if let (Some(u), true) = (nameless, cfg.ask_titles && at.is_some()) {
            in_background("page name", move || ask_name(id, &u));
        }
        if to_read && cfg.read_pictures {
            let _ = reader().send((id, 1500));
        }
        fx
    });
}

// ---- words in pictures ------------------------------------------------------------------------------------

/// Pictures to read, one after another, by a helper that nobody waits for.
fn reader() -> mpsc::Sender<(ItemId, u64)> {
    static TX: OnceLock<std::sync::Mutex<mpsc::Sender<(ItemId, u64)>>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<(ItemId, u64)>();
        let _ = std::thread::Builder::new().name("reading pictures".into()).spawn(move || {
            crate::sys::go_calmly();
            while let Ok((id, rest)) = rx.recv() {
                std::thread::sleep(std::time::Duration::from_millis(rest));
                objc2::rc::autoreleasepool(|_| {
                    crate::util::guard("reading a picture", || read_words(id));
                });
            }
        });
        std::sync::Mutex::new(tx)
    })
    .lock()
    .unwrap_or_else(|e| e.into_inner())
    .clone()
}

fn wants_reading(i: &Item) -> bool {
    i.found_text.is_none() && (i.kind == Kind::Image || i.is_image_file())
}

fn read_words(id: ItemId) {
    if app::DEMO.load(SeqCst) {
        return;
    }
    let Some(Some(it)) = app::with(|e| e.lib.get(id).filter(|i| e.cfg.read_pictures && wants_reading(i)).cloned()) else { return };
    if it.files.first().is_some_and(|f| !std::fs::metadata(f).is_ok_and(|m| m.is_file() && m.len() < 30_000_000)) {
        return;
    }
    let Some(d) = store().and_then(|s| media::bytes_of(&it, &s)) else { return };
    match media::read_picture(&d, true) {
        Ok(t) => app::act(move |e, _| if app::DEMO.load(SeqCst) { vec![] } else { e.picture_read(id, &t) }),
        Err(_) => {}
    }
}

/// Reads the pictures that were copied before Magpie did this by itself, the newest first, with long rests.
pub fn read_older() {
    let ids: Vec<ItemId> = app::with(|e| if e.cfg.read_pictures { e.lib.index.items.iter().filter(|i| wants_reading(i)).take(60).map(|i| i.id).collect() } else { vec![] }).unwrap_or_default();
    let tx = reader();
    for id in ids {
        let _ = tx.send((id, 4000));
    }
}

/// Asks a website for the name of a copied link. Only when the person switched this on, and only for links
/// that `links::may_ask` finds harmless, each stop on the way included.
fn ask_name(id: ItemId, url: &str) {
    let mut next = magpie_core::links::may_ask(url);
    for _ in 0..4 {
        let Some(u) = next else { return };
        // Given on its input, since what stands on a command line can be seen by other programs.
        let how = format!("url = \"{u}\"\n");
        let args = ["-q", "-s", "-g", "-K", "-", "--proto", "=http,https", "--max-time", "7", "--max-filesize", "3000000", "-A", "Mozilla/5.0 (Macintosh) Magpie", "-H", "Accept: text/html", "--compressed", "-w", "\n%{http_code} %{redirect_url}"];
        let Some((0, out)) = crate::util::tool("/usr/bin/curl", &args, Some(&how)) else { return };
        let Some((page, last)) = out.rsplit_once('\n') else { return };
        let (code, to) = last.split_once(' ').unwrap_or((last, ""));
        if code.starts_with('3') {
            next = magpie_core::links::may_ask(to);
            continue;
        }
        if code != "200" {
            return;
        }
        if let Some(name) = magpie_core::links::title_in(page.as_bytes()) {
            if app::DEMO.load(SeqCst) {
                return;
            }
            app::act(move |e, _| {
                e.lib.set_page(id, &name);
                let mut fx = e.refresh();
                fx.push(Fx::Save);
                fx
            });
        }
        return;
    }
}

// ---- writing ----------------------------------------------------------------------------------------------

/// What one trip through the clipboard holds: for each item, its forms as (type, bytes).
pub type Forms = Vec<Vec<(String, Vec<u8>)>>;

pub fn file_url(path: &str) -> String {
    NSURL::fileURLWithPath(&NSString::from_str(path)).absoluteString().map(|s| s.to_string()).unwrap_or_default()
}

/// Puts forms on the clipboard, marked as ours. Main thread only.
pub fn put(forms: &Forms) -> bool {
    let pb = board();
    let ok = put_on(&pb, forms);
    SEEN.store(pb.changeCount(), SeqCst);
    ok
}

pub fn put_on(pb: &NSPasteboard, forms: &Forms) -> bool {
    let mut items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = vec![];
    for (n, f) in forms.iter().enumerate() {
        let i = NSPasteboardItem::new();
        for (t, d) in f {
            i.setData_forType(&NSData::with_bytes(d), &NSString::from_str(t));
        }
        if n == 0 {
            i.setData_forType(&NSData::with_bytes(b"1"), &NSString::from_str(uti::OWN));
        }
        items.push(ProtocolObject::from_retained(i));
    }
    pb.clearContents();
    pb.writeObjects(&NSArray::from_retained_slice(&items))
}

/// Empties the clipboard.
pub fn clear() {
    let pb = board();
    pb.clearContents();
    SEEN.store(pb.changeCount(), SeqCst);
}

/// Copies entries without pasting them. Several of them become one copy, joined the way they are pasted.
pub fn copy_entries(its: Vec<Item>) {
    let joiner = app::with(|e| e.cfg.joiner_text()).unwrap_or("\n");
    in_background("copy", move || {
        use magpie_core::engine::{Part, Plan};
        let one = if let [i] = &its[..] { Some(i.id) } else { None };
        let ids: Vec<ItemId> = its.iter().map(|i| i.id).collect();
        let steps = Plan { parts: its.into_iter().map(|i| Part::Item(Box::new(i))).collect(), joiner, plain: false, keep: false }.steps(&|i| store().map(|s| magpie_core::library::full_text(i, &s)).unwrap_or_default());
        let mut all: Forms = vec![];
        for st in steps {
            match crate::paste::forms(st) {
                Ok(f) => all.extend(f),
                Err(m) => return on_main(move || app::flash(&m)),
            }
        }
        if all.is_empty() {
            return;
        }
        on_main(move || {
            put(&all);
            app::act(move |e, t| {
                match one {
                    Some(id) => {
                        e.lib.used(&ids, t);
                        e.lib.on_clipboard = Some(id);
                        e.lib.unsaved = None;
                    }
                    None => {
                        e.lib.on_clipboard = None;
                        e.lib.unsaved = Some(format!("{} items, copied together", ids.len()));
                    }
                }
                vec![Fx::Save]
            });
            app::flash("Copied");
        });
    });
}
