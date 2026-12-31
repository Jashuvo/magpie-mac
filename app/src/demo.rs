//! Pictures of Magpie's own windows, filled with made-up items, so they can be shown to someone. While they
//! are taken, the real history is put aside whole: nothing of it is read, shown or saved.
use crate::app::{self, World};
use crate::kit::*;
use crate::prefs::Tab;
use crate::util::{guard, in_background, log, now, on_main, on_main_after, Carry};
use crate::{dialogs, history, media, panels, paste_list, prefs, setup, sys};
use magpie_core::engine::*;
use magpie_core::library::Library;
use magpie_core::model::*;
use magpie_core::settings::{Look, Settings};
use magpie_core::store::{new_key, Store};
use objc2::rc::Retained;
use objc2::{AllocAnyThread, MainThreadOnly};
use objc2_app_kit::*;
use objc2_core_foundation::{CFArray, CGRect};
use objc2_core_graphics::CGImage;
use objc2_foundation::*;
use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;

struct Shoot {
    real: Option<World>,
    dir: PathBuf,
    to: PathBuf,
    behind: Retained<NSWindow>,
    look: Look,
    was_open: (bool, bool, bool),
    how: &'static str,
}

thread_local!(static SHOOT: RefCell<Option<Shoot>> = const { RefCell::new(None) });

/// A drawing to stand for a photo.
fn painting(w: u32, h: u32, sky: (f64, f64, f64), hill: (f64, f64, f64)) -> Option<Vec<u8>> {
    let c = |(r, g, b): (f64, f64, f64)| NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0);
    let rep = media::drawn(w, h, &|r| {
        let (w, h) = (r.size.width, r.size.height);
        c(sky).setFill();
        NSBezierPath::fillRect(r);
        c((1.0, 0.93, 0.7)).setFill();
        NSBezierPath::bezierPathWithOvalInRect(NSRect::new(NSPoint::new(w * 0.62, h * 0.58), size(h * 0.24, h * 0.24))).fill();
        for (i, up) in [0.5, 0.36, 0.22].into_iter().enumerate() {
            let k = 1.0 - i as f64 * 0.24;
            c((hill.0 * k, hill.1 * k, hill.2 * k)).setFill();
            let p = NSBezierPath::bezierPath();
            p.moveToPoint(NSPoint::new(0.0, 0.0));
            p.lineToPoint(NSPoint::new(0.0, h * up));
            p.curveToPoint_controlPoint1_controlPoint2(NSPoint::new(w, h * (up - 0.05)), NSPoint::new(w * (0.2 + i as f64 * 0.12), h * (up + 0.3)), NSPoint::new(w * 0.7, h * (up - 0.22)));
            p.lineToPoint(NSPoint::new(w, 0.0));
            p.closePath();
            p.fill();
        }
    })?;
    unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.map(|d| d.to_vec())
}

fn made_up(dir: &std::path::Path) -> Option<World> {
    let (store, mut index, _) = Store::open(dir, &new_key()).ok()?;
    // Numbers no real entry has, so nothing that is still on its way can end up under one of these.
    index.next_id = 1 << 40;
    index.collections = vec!["Work".into(), "Recipes".into(), "Trip".into()];
    let mut l = Library::new(index);
    let t = now();
    let min = 60_000;
    let mut add = |c: NewContent, app: &str, id: &str, ago: i64| l.add(NewContent { app: app.into(), app_id: id.into(), ..c }, &store, t - ago).ok().flatten();
    let text = NewContent::text;
    let pic = |w, h, a, b| painting(w, h, a, b).map(|d| NewContent { pixels: Some((w, h)), thumb: media::thumb(&d), reps: vec![(uti::PNG.into(), d)], ..Default::default() });
    let (safari, notes, code, mail) = ("com.apple.Safari", "com.apple.Notes", "com.apple.dt.Xcode", "com.apple.mail");
    add(text("Buy oat milk, limes and two lemons on the way home"), "Notes", notes, 9 * 24 * 60 * min);
    add(text("https://example.org/bread/no-knead-loaf?serves=4"), "Safari", safari, 3 * 24 * 60 * min);
    add(text("+44 20 7946 0018"), "Mail", mail, 2 * 24 * 60 * min);
    if let Some(p) = pic(1200, 900, (0.55, 0.78, 0.94), (0.30, 0.62, 0.42)) {
        add(p, "Photos", "com.apple.Photos", 26 * 60 * min);
    }
    add(text("#2F6FDE"), "Safari", safari, 25 * 60 * min);
    add(text("#E8663C"), "Safari", safari, 25 * 60 * min + 1);
    add(text("#3BA776"), "Safari", safari, 25 * 60 * min + 2);
    add(text("আজ বিকেল ৫টায় দেখা হবে"), "Messages", "com.apple.MobileSMS", 5 * 60 * min);
    add(NewContent { files: vec!["/System/Applications/Calendar.app".into()], ..Default::default() }, "Finder", "com.apple.finder", 4 * 60 * min);
    if let Some(p) = pic(1600, 1000, (0.98, 0.72, 0.52), (0.52, 0.34, 0.56)) {
        add(p, "Preview", "com.apple.Preview", 3 * 60 * min);
    }
    add(text("fn area(w: f64, h: f64) -> f64 {\n    // Both in metres\n    let edge = 0.5;\n    (w - edge) * (h - edge)\n}\n\nlet name = \"garden\";"), "Xcode", code, 55 * min);
    let mail_ = add(text("sam@example.com"), "Mail", mail, 40 * min);
    let pin = add(text("Meeting link for Thursdays: https://meet.example.com/weekly"), "Notes", notes, 30 * min);
    add(text("Total due: $184.50\nInvoice no. 20417\nPlease pay by 14 March 2027"), "Mail", mail, 12 * min);
    add(NewContent { page: "How to grow herbs on a windowsill".into(), ..text("https://www.example.com/garden/herbs?light=low") }, "Safari", safari, 4 * min);
    let top = add(text("Thanks for the notes. I moved the review to Tuesday at 3 PM so everyone can join."), "Mail", mail, min / 2);
    if let Some(p) = pin {
        l.toggle_pin(p);
    }
    if let Some(m) = mail_ {
        l.set_note(m, "Ask about the garden plan");
        l.toggle_filed(m, 1);
    }
    l.on_clipboard = top;
    let cfg = app::with(|e| Settings { frosted: e.cfg.frosted, keys: e.cfg.keys.clone(), look: e.cfg.look, tint: e.cfg.tint, setup_done: true, motion: false, ..Default::default() })?;
    Some(World { engine: Some(Engine::new(l, cfg)), store: Some(store), saver: None })
}

/// Asks where to, then takes the pictures one after another.
pub fn start() {
    if SHOOT.with(|x| x.borrow().is_some()) {
        return;
    }
    let Some(folder) = dialogs::pick_folder("Magpie takes pictures of its own windows, filled with made-up items, and saves them here as one zip file. It takes about 15 seconds.") else { return };
    let dir = std::env::temp_dir().join(format!("magpie-pictures-{}", now()));
    let shots = dir.join("Magpie pictures");
    if std::fs::create_dir_all(&shots).is_err() {
        return dialogs::tell("The Pictures Could Not Be Saved", "Magpie could not make a folder for them.");
    }
    let report = setup::report();
    let _ = std::fs::write(shots.join("report.txt"), report);
    let Some(world) = guard("the made-up items", || made_up(&dir.join("items"))).flatten() else {
        return dialogs::tell("The Pictures Could Not Be Taken", "The made-up items could not be built. The check report says more.");
    };
    let look = app::with(|e| e.cfg.look).unwrap_or_default();
    let was_open = (history::is_open(), prefs::is_open(), setup::is_open());
    let Some(real) = app::swap_world(world, true) else {
        return dialogs::tell("The List Is in Use", "Close the paste list first, then try again.");
    };
    SHOOT.with(|x| *x.borrow_mut() = Some(Shoot { real: Some(real), dir, to: PathBuf::from(folder), behind: backdrop(), look, was_open, how: "" }));
    step(0);
}

/// Something ordinary to lie under the list, so its glass has something to show.
fn backdrop() -> Retained<NSWindow> {
    let m = mtm();
    let w = unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(m), area(1000.0, 680.0), NSWindowStyleMask::Borderless, NSBackingStoreType::Buffered, false) };
    unsafe { w.setReleasedWhenClosed(false) };
    let v = plain(m);
    v.setFrame(area(1000.0, 680.0));
    v.setTranslatesAutoresizingMaskIntoConstraints(true);
    let img = painting(1000, 680, (0.44, 0.70, 0.93), (0.24, 0.55, 0.45)).and_then(|d| NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&d)));
    let i = image_view(img.as_deref());
    i.setImageScaling(NSImageScaling::ScaleAxesIndependently);
    pin(&i, &v, 0.0, 0.0, 0.0, 0.0);
    w.setContentView(Some(&v));
    w.setContentSize(size(1000.0, 680.0));
    w.center();
    w
}

type Then = fn() -> Option<Retained<NSWindow>>;

fn list_window() -> Option<Retained<NSWindow>> {
    paste_list::panel().map(|p| p.0)
}

fn open_list(f: impl FnOnce(&mut Engine) + Send + 'static) -> Option<Retained<NSWindow>> {
    app::act(|e, t| if e.session.is_none() { e.open_latched(t) } else { vec![] });
    app::act(|e, _| {
        f(e);
        vec![Fx::Redraw]
    });
    list_window()
}

fn at(e: &mut Engine, want: impl Fn(&Item) -> bool) {
    let i = e.session.as_ref().and_then(|s| s.rows.iter().position(|r| matches!(r, Row::Item(id) if e.lib.get(*id).is_some_and(&want))));
    if let (Some(i), Some(s)) = (i, e.session.as_mut()) {
        s.sel = i;
    }
}

const STEPS: &[(&str, Then)] = &[
    ("list", || open_list(|_| {})),
    ("list code", || open_list(|e| at(e, |i| i.kind == Kind::Code))),
    ("list picture", || open_list(|e| at(e, |i| i.kind == Kind::Image))),
    ("list picks", || {
        open_list(|e| at(e, |i| i.kind == Kind::Email));
        for _ in 0..3 {
            app::act(|e, t| e.click(Click::Key(magpie_core::keys::Act::Mark), t));
        }
        list_window()
    }),
    ("list keys", || {
        app::act(|e, t| e.click(Click::Key(magpie_core::keys::Act::Keys), t));
        list_window()
    }),
    ("list change", || {
        open_list(|e| at(e, |i| i.text.starts_with("Total due")));
        app::act(|e, t| e.click(Click::Key(magpie_core::keys::Act::Pick), t));
        list_window()
    }),
    ("history", || {
        app::act(|e, _| {
            let mut fx = vec![];
            e.close(&mut fx);
            fx
        });
        history::everything();
        history::window()
    }),
    ("history pictures", || {
        history::show_kind(Shelf::Images);
        history::window()
    }),
    ("settings general", || {
        prefs::open(Some(Tab::General));
        prefs::window()
    }),
    ("settings pasting", || {
        prefs::open(Some(Tab::Pasting));
        prefs::window()
    }),
    ("settings keys", || {
        prefs::open(Some(Tab::Keys));
        prefs::window()
    }),
    ("settings history", || {
        prefs::open(Some(Tab::History));
        prefs::window()
    }),
    ("settings privacy", || {
        prefs::open(Some(Tab::Privacy));
        prefs::window()
    }),
    ("set up", || {
        setup::open();
        setup::window()
    }),
];
/// The dark half shows only the screens where dark changes most.
const DARK: &[usize] = &[0, 2, 4, 6];

fn step(n: usize) {
    let total = STEPS.len() + DARK.len();
    if n >= total {
        return finish();
    }
    let dark = n >= STEPS.len();
    let i = if dark { DARK[n - STEPS.len()] } else { n };
    if n == 0 || n == STEPS.len() {
        app::with(|e| e.cfg.look = if dark { Look::Dark } else { Look::Light });
        panels::use_look();
        app::act(|e, _| {
            let mut fx = vec![];
            e.close(&mut fx);
            fx
        });
    }
    let (name, make) = STEPS[i];
    let list = name.starts_with("list");
    SHOOT.with(|x| {
        if let Some(x) = &*x.borrow() {
            if list { x.behind.orderFrontRegardless() } else { x.behind.orderOut(None) }
        }
    });
    let w = guard("a picture", make).flatten();
    let file = format!("{:02} {name}{}.png", n + 1, if dark { " dark" } else { "" });
    let w = w.map(Carry);
    // Room for macOS to put everything on screen, and for pictures to be read.
    on_main_after(if n == 0 { 1100 } else { 750 }, move || {
        if let Some(w) = w {
            guard("a picture", || shoot(&w.take(), &file, list));
        }
        // Even when one failed, the rest go on and the real history always comes back.
        on_main(move || step(n + 1));
    });
}

type FromArray = extern "C" fn(CGRect, *const CFArray, u32) -> *mut CGImage;

/// A picture of our own windows, as macOS put them on the screen. Never of anyone else's.
fn from_screen(ids: &[u32], r: CGRect) -> Option<Retained<NSBitmapImageRep>> {
    let f: FromArray = sys::find(c"CGWindowListCreateImageFromArray")?;
    let vals: Vec<*const c_void> = ids.iter().map(|i| *i as usize as *const c_void).collect();
    let list = unsafe { CFArray::new(None, vals.as_ptr() as *mut *const c_void, vals.len() as isize, std::ptr::null()) }?;
    // 1 leaves out what is around the frame, 8 asks for every pixel.
    let img = std::ptr::NonNull::new(f(r, &*list, 8))?;
    let img = unsafe { objc2_core_foundation::CFRetained::from_raw(img) };
    if CGImage::width(Some(&img)) < 50 {
        return None;
    }
    Some(NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &img))
}

fn shoot(w: &NSWindow, file: &str, list: bool) {
    w.displayIfNeeded();
    let f = w.frame();
    let top = NSScreen::screens(mtm()).firstObject().map_or(0.0, |s| s.frame().size.height);
    let edge = 34.0;
    // The screen is counted from the top here, and from the bottom everywhere else.
    let r = CGRect::new(NSPoint::new(f.origin.x - edge, top - f.origin.y - f.size.height - edge), size(f.size.width + edge * 2.0, f.size.height + edge * 2.0));
    let mut ids = vec![w.windowNumber() as u32];
    if list {
        // In front first.
        SHOOT.with(|x| ids.extend(x.borrow().as_ref().map(|x| x.behind.windowNumber() as u32)));
    }
    let (rep, how) = match guard("a picture from the screen", || from_screen(&ids, r)).flatten() {
        Some(r) => (Some(r), "from the screen"),
        None => {
            // Without the glass, but every control is there.
            let v = w.contentView().map(|v| unsafe { v.superview() }.unwrap_or(v));
            let rep = v.and_then(|v| {
                let b = v.bounds();
                let rep = v.bitmapImageRepForCachingDisplayInRect(b)?;
                v.cacheDisplayInRect_toBitmapImageRep(b, &rep);
                Some(rep)
            });
            (rep, "drawn by the window")
        }
    };
    let png = rep.and_then(|r| unsafe { r.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) });
    SHOOT.with(|x| {
        if let Some(x) = &mut *x.borrow_mut() {
            x.how = how;
            let ok = png.is_some_and(|p| std::fs::write(x.dir.join("Magpie pictures").join(file), p.to_vec()).is_ok());
            if !ok {
                log(&format!("no picture of {file}"));
            }
        }
    });
}

fn finish() {
    let Some(mut x) = SHOOT.with(|x| x.borrow_mut().take()) else { return };
    app::act(|e, _| {
        let mut fx = vec![];
        e.close(&mut fx);
        fx
    });
    x.behind.orderOut(None);
    if let Some(real) = x.real.take() {
        app::swap_world(real, false);
    }
    app::with(|e| e.cfg.look = x.look);
    panels::use_look();
    history::world_changed(x.was_open.0);
    if let Some(w) = prefs::window().filter(|_| !x.was_open.1) {
        w.close();
    }
    if let Some(w) = setup::window().filter(|_| !x.was_open.2) {
        w.close();
    }
    prefs::refresh();
    setup::refresh();
    log(&format!("took pictures of the windows, {}", x.how));
    let (dir, to) = (x.dir, x.to);
    in_background("zipping the pictures", move || {
        let made = dir.join("Magpie pictures.zip");
        let ok = std::process::Command::new("/usr/bin/zip").current_dir(&dir).args(["-r", "-q", "-X", "Magpie pictures.zip", "Magpie pictures"]).status().is_ok_and(|s| s.success());
        let mut out = to.join("Magpie pictures.zip");
        for n in 2..100 {
            if !out.exists() {
                break;
            }
            out = to.join(format!("Magpie pictures {n}.zip"));
        }
        let ok = ok && std::fs::copy(&made, &out).is_ok();
        let _ = std::fs::remove_dir_all(&dir);
        on_main(move || {
            if ok {
                NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[NSURL::fileURLWithPath(&s(&out.to_string_lossy()))]));
                panels::flash("The pictures are ready to send");
            } else {
                dialogs::tell("The Pictures Could Not Be Saved", "macOS did not let Magpie write there. Try another folder, like Downloads.");
            }
        });
    });
}
