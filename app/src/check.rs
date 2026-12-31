//! The self-check: tries each part on the Mac it runs on. Its report holds no copied content.
use crate::{app, clip, guardian, history, keychain, kit, media, panels, paste_list, prefs, setup, sys, tap, util};
use magpie_core::engine::*;
use magpie_core::library::Library;
use magpie_core::model::*;
use magpie_core::store::*;
use objc2_app_kit::*;
use objc2_foundation::*;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Instant;

type Row = (bool, String);

pub fn sample_picture() -> Option<Vec<u8>> {
    let rep = media::drawn(900, 260, &|r| {
        NSColor::whiteColor().setFill();
        NSBezierPath::fillRect(r);
        let f = NSFont::systemFontOfSize(64.0);
        let c = NSColor::blackColor();
        let (f, c): (&objc2::runtime::AnyObject, &objc2::runtime::AnyObject) = (&f, &c);
        let a = unsafe { NSDictionary::from_slices(&[NSFontAttributeName, NSForegroundColorAttributeName], &[f, c]) };
        unsafe { NSString::from_str("Magpie total 4273").drawAtPoint_withAttributes(NSPoint::new(60.0, 90.0), Some(&a)) };
    })?;
    unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.map(|d| d.to_vec())
}

/// Set when it runs in Terminal. Then each part is named before it is tried, so that a sudden end tells where.
static ALOUD: AtomicBool = AtomicBool::new(false);

fn say(what: &str) {
    if ALOUD.load(SeqCst) {
        println!("trying: {what}");
    }
}

fn test(rows: &mut Vec<Row>, what: &str, f: impl FnOnce() -> Result<String, String>) {
    say(what);
    let t = Instant::now();
    let r = util::guard("self-check", f).unwrap_or_else(|| Err("macOS refused".into()));
    let ms = t.elapsed().as_millis();
    rows.push(match r {
        Ok(n) if n.is_empty() => (true, format!("{what} ({ms} ms)")),
        Ok(n) => (true, format!("{what}: {n} ({ms} ms)")),
        Err(e) => (false, format!("{what}: {e}")),
    });
}

/// The parts that draw nothing. Reading a picture takes macOS many seconds the first time, so Magpie runs these
/// beside everything else and stays usable.
pub fn quiet_part(pic: Option<Vec<u8>>) -> Vec<Row> {
    let mut rows = vec![];
    test(&mut rows, "Clipboard writes and reads", || {
        // On a private clipboard, so what you copied is left alone.
        let pb = NSPasteboard::pasteboardWithUniqueName();
        let ok = clip::put_on(&pb, &vec![vec![(uti::TEXT.into(), "আমি & me".into()), (uti::HTML.into(), b"<b>x</b>".to_vec())]]);
        let back = pb.stringForType(&NSString::from_str(uti::TEXT)).map(|s| s.to_string());
        let own = pb.dataForType(&NSString::from_str(uti::OWN)).is_some();
        if ok && back.as_deref() == Some("আমি & me") && own { Ok(String::new()) } else { Err(format!("wrote {ok}, same text {}, marked {own}", back.is_some())) }
    });
    test(&mut rows, "History locks and opens", || {
        let d = std::env::temp_dir().join(format!("magpie-check-{}", util::now()));
        let k = new_key();
        let r = (|| -> std::io::Result<bool> {
            let (s, i, _) = Store::open(&d, &k)?;
            let mut l = Library::new(i);
            l.add(NewContent::text("x".repeat(40_000)), &s, 1)?;
            s.save_index(&serde_json::to_vec(&l.index).unwrap_or_default())?;
            let (s, i, how) = Store::open(&d, &k)?;
            Ok(how == Opened::Good && magpie_core::library::full_text(&i.items[0], &s).len() == 40_000)
        })();
        let _ = std::fs::remove_dir_all(&d);
        match r {
            Ok(true) => Ok(String::new()),
            Ok(false) => Err("came back different".into()),
            Err(e) => Err(format!("{:?}", e.kind())),
        }
    });
    test(&mut rows, "Keychain key", || match keychain::read() {
        keychain::Key::Found(_) => Ok(String::new()),
        keychain::Key::Missing => Err("not there yet".into()),
        keychain::Key::Refused(c) => Err(format!("refused, code {c}")),
    });
    test(&mut rows, "Pictures", || {
        let p = pic.as_ref().ok_or("could not draw one")?;
        let size = media::pixel_size(p);
        let small = media::thumb(p).and_then(|t| media::pixel_size(&t));
        if size == Some((900, 260)) && small.is_some_and(|s| s.0 == 128) { Ok(String::new()) } else { Err(format!("sizes {size:?} {small:?}")) }
    });
    test(&mut rows, "Text from pictures", || {
        let t = media::read_picture(pic.as_ref().ok_or("no picture")?, false)?;
        if t.contains("4273") { Ok(media::reading_languages().map_or(String::new(), |(n, bn)| format!("{n} languages, Bangla {}", if bn { "yes" } else { "no" }))) } else { Err("read it wrongly".into()) }
    });
    test(&mut rows, "PDFs", || {
        let p = pic.clone().ok_or("no picture")?;
        let d = std::env::temp_dir().join(format!("magpie-check-pdf-{}", util::now()));
        let (s, i, _) = Store::open(&d, &new_key()).map_err(|e| format!("{:?}", e.kind()))?;
        let mut l = Library::new(i);
        let id = l.add(NewContent { reps: vec![(uti::PNG.into(), p)], ..Default::default() }, &s, 1).ok().flatten().ok_or("store")?;
        let it = l.get(id).cloned().ok_or("store")?;
        let made = media::run(Job::Make { action: magpie_core::transforms::Action::ToPdf, items: vec![it.clone(), it] }, &s);
        let _ = std::fs::remove_dir_all(&d);
        match made {
            Made::Things(v) if v[0].pages == Some(2) => Ok(String::new()),
            Made::Things(v) => Err(format!("made {:?} pages, not 2", v[0].pages)),
            Made::Failed(e) => Err(e),
            Made::Text(_) => Err("wrong kind".into()),
        }
    });
    rows
}

/// The parts that need the main thread: how everything looks, and how fast it is.
pub fn main_part() -> Vec<Row> {
    let mut rows = looks();
    rows.extend(speed());
    test(&mut rows, "File previews", || if sys::need("QuickLookUI") { Ok(String::new()) } else { Err("Quick Look is missing".into()) });
    test(&mut rows, "Zip tool", || if media::has_tool_zip() { Ok(String::new()) } else { Err("not found".into()) });
    if let Some(at) = guardian::stopped_at() {
        rows.push((false, format!("The start before this one stopped at: {at}")));
    }
    let on = tap::is_on();
    let n = |x: &std::sync::atomic::AtomicU32| x.load(SeqCst);
    rows.push((on && !tap::seems_deaf(), format!("Keys: {}, {} presses heard", if on { "listening" } else { "not listening" }, tap::heard())));
    rows.push((
        n(&tap::RESTARTED) < 5,
        format!("In the background: {} times asleep or locked and back, keys paused by macOS {} times and started again {} times, opened again after a crash {} times this week", n(&app::BREAKS), n(&tap::PAUSED), n(&tap::RESTARTED), n(&guardian::REVIVED)),
    ));
    rows.push((
        true,
        format!(
            "Held back so nothing pasted twice: {} repeats of a held key, {} bounces. ⌘V by other programs: {}. Let through while busy: {}",
            n(&tap::REPEATS), n(&tap::BOUNCES), n(&tap::OTHERS), n(&tap::BUSY)
        ),
    ));
    let last = crate::paste::last_pastes();
    rows.push((true, if last.is_empty() { "Last pastes: none yet".into() } else { format!("Last pastes, newest first: {}", last.join("; ")) }));
    let k = app::keys_now();
    rows.push((true, format!("Shortcuts: {}, and {} to keep the list open. Paste is key {}", k.main.text(), k.open.map_or("none".into(), |c| c.text()), sys::paste_key())));
    rows
}

fn ms(t: std::time::Duration) -> f64 {
    t.as_secs_f64() * 1000.0
}

/// Which look macOS gives Magpie, and what seems out of place in its windows.
fn looks() -> Vec<Row> {
    let mut rows = vec![];
    let w = NSWorkspace::sharedWorkspace();
    let back = |b| if b == kit::Back::Glass { "glass" } else { "frosted" };
    let list = paste_list::panel().map(|p| p.1);
    rows.push((
        list.is_some(),
        format!(
            "Look: made for macOS {}, list on {}, small bar on {}, front look kept by {}",
            sys::made_for().unwrap_or("?".into()),
            list.map_or("nothing, it was not built", back),
            panels::back_in_use().map_or("nothing", back),
            match panels::lit() { l if l.is_empty() => "nothing".to_string(), l => l.join(", ") },
        ),
    ));
    let yes = |b: bool| if b { "on" } else { "off" };
    rows.push((
        true,
        format!("Display settings: reduce transparency {}, increase contrast {}, reduce motion {}", yes(w.accessibilityDisplayShouldReduceTransparency()), yes(w.accessibilityDisplayShouldIncreaseContrast()), yes(w.accessibilityDisplayShouldReduceMotion())),
    ));
    let missing = kit::missing();
    rows.push((missing.is_empty(), if missing.is_empty() { "Symbols: all there".into() } else { format!("Symbols this Mac lacks: {}", missing.join(", ")) }));
    // Built now if they never were, though not shown, so that anything macOS refuses comes to light here.
    for (name, make) in [("history", history::ready as fn() -> bool), ("settings", prefs::ready), ("set-up", setup::ready)] {
        say(name);
        if util::guard(name, make) != Some(true) {
            rows.push((false, format!("The {name} window could not be built")));
        }
    }
    let windows = [("list", paste_list::panel().map(|p| p.0)), ("history", history::window()), ("settings", prefs::window()), ("set up", setup::window())];
    for (name, w) in windows {
        say(&format!("layout of {name}"));
        let Some(v) = w.and_then(|w| {
            w.layoutIfNeeded();
            w.contentView()
        }) else {
            continue;
        };
        let bad = kit::look_over(&v);
        let n = bad.len();
        for t in kit::tables(&v) {
            if t.unused() > 60.0 {
                rows.push((false, format!("Layout of {name}: a list uses only part of its width, {:.0} points are left over", t.unused())));
            }
        }
        // Worth a look, though not a fault by itself.
        rows.push((true, if n == 0 { format!("Layout of {name}: nothing out of place") } else { format!("Layout of {name}: {n} odd. {}", bad.into_iter().take(6).collect::<Vec<_>>().join("; ")) }));
    }
    rows
}

/// The times that decide how fast Magpie feels, with the history that is really on this Mac.
fn speed() -> Vec<Row> {
    say("speed");
    let n = app::with(|e| e.lib.len()).unwrap_or(0);
    let step = paste_list::step_time(n).map_or("not measured".into(), |t| format!("{t:.1} ms"));
    let t = Instant::now();
    let found = app::with(|e| magpie_core::search::search(&e.lib.ordered(0), "zq").len()).unwrap_or(0);
    let search = ms(t.elapsed());
    let real = paste_list::open_times().map_or("not opened yet".into(), |(m, w, c)| format!("{:.0} ms, slowest {:.0} ms of {c}", ms(m), ms(w)));
    vec![
        (true, format!("Speed with {n} items: next row in {step}, search {search:.1} ms, {found} found")),
        (true, app::calm_words()),
        (true, format!("The list came on screen in {real}. Magpie started in {} ms", app::READY_MS.load(SeqCst))),
    ]
}

pub struct Resting(Instant, f64, u64);

/// What Magpie costs while nothing happens.
pub fn start_resting() -> Resting {
    Resting(Instant::now(), sys::cpu_ms(), sys::memory_mb().map_or(0, |m| m.1))
}

pub fn rested(b: Resting) -> Row {
    let secs = b.0.elapsed().as_secs_f64();
    let (mb, wakes) = sys::memory_mb().unwrap_or((0.0, 0));
    let cpu = (sys::cpu_ms() - b.1) / (secs * 10.0);
    (mb > 0.0 && mb < 250.0 && cpu < 3.0, format!("At rest: {cpu:.2}% of one processor, {:.1} wake-ups a second, {mb:.0} MB of memory with this window open", wakes.saturating_sub(b.2) as f64 / secs))
}

pub fn report(rows: &[Row]) -> String {
    let (a, b, c) = sys::os_version();
    let mut s = format!(
        "Magpie {} check\nmacOS {a}.{b}.{c}, {}\nIn Applications: {}\nPermission seen: {}, keys on: {}, access: {:?}\nPosting allowed: {}\nOther clipboard app open: {}\n\n",
        util::VERSION,
        std::env::consts::ARCH,
        app::in_apps_folder(),
        sys::trusted(),
        tap::is_on(),
        app::access(),
        objc2_core_graphics::CGPreflightPostEventAccess(),
        app::other_app().map(|a| a.1).unwrap_or("no".into()),
    );
    for (ok, t) in rows {
        s.push_str(&format!("{} {t}\n", if *ok { "ok  " } else { "FAIL" }));
    }
    s.push_str("\nLog\n");
    s.push_str(&util::log_tail(60).join("\n"));
    s
}

/// `Magpie --check` in Terminal: builds every part, names each before it is tried, and prints the report.
pub fn from_terminal() {
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    ALOUD.store(true, SeqCst);
    let (a, b, c) = sys::os_version();
    println!("Magpie {} on macOS {a}.{b}.{c}, {}", util::VERSION, std::env::consts::ARCH);
    say("the app object");
    let _app = app::make(mtm);
    for (name, f) in [("the menus", crate::menus::build as fn()), ("the small bar", panels::build), ("the list", paste_list::build), ("the keyboard", sys::read_keyboard)] {
        say(name);
        if util::guard(name, f).is_none() {
            println!("FAIL {name}");
        }
    }
    let mut rows = quiet_part(sample_picture());
    rows.extend(main_part());
    println!("{}", report(&rows));
}
