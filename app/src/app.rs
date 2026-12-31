//! Starts everything, holds what is shared, and carries out what the engine decides.
use crate::util::*;
use crate::{clip, guardian, history, keychain, kit, media, menus, panels, paste, paste_list, prefs, rows, setup, sys, tap};
use magpie_core::engine::*;
use magpie_core::keys::{self, Keys};
use magpie_core::library::Library;
use magpie_core::model::{BlobId, Item, ItemId, Kind, Ms};
use magpie_core::settings::Settings;
use magpie_core::store::{Opened, Saver, Store};
use magpie_core::ui::window::{Access, Era};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// ---- shared state -------------------------------------------------------------------------------------------

static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
static STORE: Mutex<Option<Store>> = Mutex::new(None);
/// Knows what is on disk, and which pieces the last saved history used.
static SAVER: Mutex<Option<(Saver, HashSet<BlobId>)>> = Mutex::new(None);
static TROUBLE: Mutex<Option<String>> = Mutex::new(None);
static SAVE_WANTED: AtomicBool = AtomicBool::new(false);
/// Held while saving and while a new copy is written, so tidying up never removes a piece whose entry is
/// about to be added.
pub static SAVING: Mutex<()> = Mutex::new(());
/// The permission arrived while running, but the keys still did not.
static LATE_GRANT: AtomicBool = AtomicBool::new(false);
static DEAF: AtomicBool = AtomicBool::new(false);
static LAST_TRUST: AtomicBool = AtomicBool::new(false);
/// Tries left to start listening. macOS can take a few seconds after a yes before it lets us.
static TRIES: AtomicU32 = AtomicU32::new(5);
static HOLD_WATCH: AtomicBool = AtomicBool::new(false);
/// Set while the windows are shown with made-up items. Nothing is read from the clipboard or saved then.
pub static DEMO: AtomicBool = AtomicBool::new(false);
/// Asleep, locked, or another person is using this Mac.
static AWAY: AtomicBool = AtomicBool::new(false);
/// Times this Mac slept or was locked and came back, for the report.
pub static BREAKS: AtomicU32 = AtomicU32::new(0);
/// Milliseconds from the start until the history was open and ⌘V was ours.
pub static READY_MS: AtomicU64 = AtomicU64::new(0);
pub static STARTED: Mutex<Option<Instant>> = Mutex::new(None);

pub fn store() -> Option<Store> {
    STORE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Everything the windows show and the savers write.
pub struct World {
    pub engine: Option<Engine>,
    pub store: Option<Store>,
    pub saver: Option<(Saver, HashSet<BlobId>)>,
}

/// Puts another history in place of this one, whole, and gives back the one that was there. The made-up one
/// waits its turn: None while the list is in use. The real one always comes back.
pub fn swap_world(w: World, demo: bool) -> Option<World> {
    save_now();
    // Held, so that no copy is halfway into the one while the other takes its place.
    let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    let mut e = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
    if demo && e.as_ref().is_some_and(|e| e.session.is_some() || e.queue.is_some()) {
        return None;
    }
    DEMO.store(demo, SeqCst);
    let old = World {
        engine: std::mem::replace(&mut *e, w.engine),
        store: std::mem::replace(&mut *STORE.lock().unwrap_or_else(|e| e.into_inner()), w.store),
        saver: std::mem::replace(&mut *SAVER.lock().unwrap_or_else(|e| e.into_inner()), w.saver),
    };
    drop(e);
    rows::forget_large();
    kit::forget_icons();
    crate::grid::forget();
    if !demo {
        save_soon();
    }
    Some(old)
}

/// A short turn with the engine. Nothing slow and nothing from macOS may happen inside.
pub fn with<R>(f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    let mut g = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
    let e = g.as_mut()?;
    let r = f(e);
    tap::hears(e);
    Some(r)
}

/// The same, but gives up rather than keep a key press waiting.
pub fn with_quickly<R>(limit: Duration, f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    let start = Instant::now();
    loop {
        match ENGINE.try_lock() {
            Ok(mut g) => {
                let e = g.as_mut()?;
                let r = f(e);
                tap::hears(e);
                return Some(r);
            }
            Err(std::sync::TryLockError::Poisoned(_)) => return with(f),
            Err(_) if start.elapsed() > limit => return None,
            Err(_) => std::thread::sleep(Duration::from_micros(300)),
        }
    }
}

/// Changes something and carries out what follows from it, on the main thread.
pub fn act(f: impl FnOnce(&mut Engine, Ms) -> Vec<Fx> + Send + 'static) {
    let Some(fx) = with(|e| f(e, now())) else { return };
    if MainThreadMarker::new().is_some() {
        effects(fx);
    } else if !fx.is_empty() {
        on_main(move || effects(fx));
    }
}

pub fn effects(fx: Vec<Fx>) {
    let mut draw = false;
    for f in fx {
        match f {
            Fx::Sync => {
                clip::look();
                guard("getting the list ready", paste_list::prepare);
                if !HOLD_WATCH.swap(true, SeqCst) {
                    on_main_after(600, still_held);
                }
            }
            Fx::Show => show_list(),
            Fx::Hide => {
                guard("closing the list", paste_list::close);
                if !with(|e| e.lib.can_undo()).unwrap_or(false) {
                    history::trash_emptied();
                }
                draw = false;
            }
            Fx::Redraw => draw = true,
            Fx::Preview(on) => {
                panels::look(on);
                draw = true;
            }
            Fx::Float(id) => panels::keep_on_screen(id),
            Fx::Open(id) => open_entry(id),
            Fx::WakeAt(t) => {
                // Only a few of these are ever waiting, and an early or late one does no harm.
                on_main_after(t - now() + 2, || act(|e, t| e.tick(t)));
            }
            Fx::Paste(p) => paste::run(p),
            Fx::Type(t) => paste::type_out(t),
            Fx::PasteNative => {
                if tap::is_on() {
                    paste::press_paste(paste::How::AsItIs);
                } else {
                    panels::flash("It's on the clipboard. Press ⌘V to paste it");
                }
            }
            Fx::Replay { code, mods } => on_main_after(60, move || paste::press(code, mods)),
            Fx::Job { ticket, job } => {
                let Some(st) = store() else { continue };
                in_background("making it", move || {
                    let made = objc2::rc::autoreleasepool(|_| guard("a change", || media::run(job, &st))).unwrap_or_else(|| Made::Failed("That did not work on this Mac".into()));
                    let failed = if let Made::Failed(m) = &made { Some(m.clone()) } else { None };
                    on_main(move || {
                        let open = with(|e| e.session.is_some()).unwrap_or(false);
                        act(move |e, t| e.job_done(ticket, made, t));
                        if let (Some(m), false) = (failed, open) {
                            panels::flash(&m);
                        }
                    });
                });
            }
            Fx::Busy(w) => panels::busy(w),
            Fx::Queue => panels::queue(),
            Fx::ClearClipboard => clip::clear(),
            Fx::Save => {
                save_soon();
                windows_changed();
            }
        }
    }
    if draw {
        guard("the list", paste_list::redraw);
    }
}

/// If the list can't come up for any reason, the plain paste that was asked for still happens.
fn show_list() {
    if paste_list::is_built() && guard("opening the list", paste_list::open).is_some() {
        return;
    }
    log("the list could not be shown, so this was a plain paste");
    if paste_list::is_built() {
        paste_list::give_up();
        trouble(Some("macOS refused to draw the list, so ⌘V pastes as always for now. Quit Magpie and open it again, then run the check and send the report.".into()));
    }
    with(|e| {
        let held = e.session.as_ref().is_some_and(|s| !s.latched);
        e.close(&mut vec![]);
        held
    })
    .filter(|held| *held && tap::is_on())
    .inspect(|_| paste::press_paste(paste::How::AsItIs));
}

/// Brings Magpie's own windows up to date, those that can be seen.
/// A moment later, so that a control is never taken away while it is being used, and many changes at once
/// count as one.
pub fn windows_changed() {
    static WAITING: AtomicBool = AtomicBool::new(false);
    if WAITING.swap(true, SeqCst) {
        return;
    }
    on_main(|| {
        WAITING.store(false, SeqCst);
        guard("the history window", history::refresh);
        guard("the settings window", prefs::refresh);
        guard("the set-up window", setup::refresh);
    });
}

// ---- saving ---------------------------------------------------------------------------------------------------

fn save_soon() {
    if DEMO.load(SeqCst) {
        return;
    }
    if !SAVE_WANTED.swap(true, SeqCst) {
        on_main_after(900, || in_background("saving", save_now));
    }
}

fn save_now() {
    let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    SAVE_WANTED.store(false, SeqCst);
    if DEMO.load(SeqCst) {
        // What there is to save waits in the history that was put aside, and is saved once it is back.
        return;
    }
    let Some(st) = store() else { return };
    let mut g = SAVER.lock().unwrap_or_else(|e| e.into_inner());
    let Some((saver, before)) = g.as_mut() else { return };
    let Some((what, wipe, live)) = with(|e| {
        if !e.lib.take_dirty() {
            return None;
        }
        let wipe = e.lib.take_wipe();
        Some((saver.plan(&e.lib.index, wipe), wipe, e.lib.live_blobs()))
    })
    .flatten() else {
        return;
    };
    if let Some(Err(e)) = what.map(|w| saver.write(&w)) {
        log(&format!("saving the history failed: {:?}", e.kind()));
        with(|e| {
            e.lib.touch_dirty();
            if wipe {
                e.lib.want_wipe();
            }
        });
        return trouble(Some("The history could not be saved. Your disk may be full.".into()));
    }
    // Looking through the folder is only worth it when something is no longer used, or was deleted before it
    // was ever saved.
    if wipe || before.iter().any(|b| !live.contains(b)) {
        st.sweep(&live);
    }
    *before = live;
}

pub fn save_settings(c: &Settings) {
    if DEMO.load(SeqCst) {
        return;
    }
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    if magpie_core::store::write_whole(&dir.join("settings.json"), c.save().as_bytes()).is_err() {
        log("saving the settings failed");
    }
}

pub fn trouble(t: Option<String>) {
    *TROUBLE.lock().unwrap_or_else(|e| e.into_inner()) = t;
    window_changed();
}
pub fn current_trouble() -> Option<String> {
    TROUBLE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
pub fn window_changed() {
    windows_changed();
}

pub fn flash(t: &str) {
    panels::flash(t);
}

/// Opens a link in the browser, starts a mail, or shows files where they are.
pub fn open_entry(id: ItemId) {
    let Some(it) = with(|e| e.lib.get(id).cloned()).flatten() else { return };
    if !open_item(&it) {
        panels::flash(if it.kind == Kind::Files { "It isn't there any more" } else { "macOS could not open that" });
    }
}

fn open_item(it: &Item) -> bool {
    let ws = NSWorkspace::sharedWorkspace();
    if it.kind == Kind::Files {
        let there: Vec<_> = it.files.iter().filter(|f| std::path::Path::new(f).exists()).map(|f| NSURL::fileURLWithPath(&NSString::from_str(f))).collect();
        ws.activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&there));
        return !there.is_empty();
    }
    let t = it.text.trim();
    let u = match it.kind {
        Kind::Email if !t.to_ascii_lowercase().starts_with("mailto:") => format!("mailto:{t}"),
        _ => t.to_string(),
    };
    let low = u.to_ascii_lowercase();
    let u = if ["http://", "https://", "mailto:"].iter().any(|s| low.starts_with(s)) {
        u
    } else if low.contains("://") || it.kind != Kind::Link {
        // Other kinds of address can start programs, so those stay a matter of pasting.
        return false;
    } else {
        format!("https://{u}")
    };
    NSURL::URLWithString(&NSString::from_str(&u)).is_some_and(|u| ws.openURL(&u))
}

/// The keys in use.
pub fn keys_now() -> Keys {
    with(|e| e.cfg.keys.clone()).unwrap_or_default()
}

/// Takes the chosen keys into use. False when another app already has the shortcut that opens the list.
pub fn use_keys() -> bool {
    let k = keys_now();
    tap::listen_for(k.main);
    sys::set_open_key(k.open)
}

pub fn toggle_list() {
    act(|e, t| e.open_latched(t));
}

// ---- opening the history ---------------------------------------------------------------------------------------

/// Reads the key and the history. Until it is done, ⌘V is the ordinary one.
fn open_history() {
    let dir = data_dir();
    let key = match keychain::read() {
        keychain::Key::Found(k) => Some(k),
        keychain::Key::Missing => {
            if Store::exists(&dir) {
                log("the history is there but its key is not");
            }
            keychain::create()
        }
        keychain::Key::Refused(c) => {
            log(&format!("the keychain said no: {c}"));
            None
        }
    };
    let Some(key) = key else {
        trouble(Some("Your Mac's keychain would not open, so the history stays locked and new copies are not kept. Restart Magpie to try again.".into()));
        // ⌘V still works for what is on the clipboard.
        *ENGINE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Engine::new(Library::new(Default::default()), load_settings()));
        return;
    };
    match Store::open(&dir, &key) {
        Ok((st, index, how)) => {
            log(&format!("history open: {} entries, {}", index.items.len(), match &how { Opened::New => "new", Opened::Good => "good", Opened::FromBackup => "from the backup", Opened::SetAside(_) => "old one set aside" }));
            if let Opened::SetAside(p) = &how {
                trouble(Some(format!("The old history could not be read. It is kept in a folder named {}, and a new one was started.", p.file_name().unwrap_or_default().to_string_lossy())));
            }
            let saver = Saver::new(&st, &index);
            let mut lib = Library::new(index);
            let cfg = load_settings();
            lib.trim(&cfg, now());
            let live = lib.live_blobs();
            st.sweep(&live);
            *SAVER.lock().unwrap_or_else(|e| e.into_inner()) = Some((saver, live));
            *STORE.lock().unwrap_or_else(|e| e.into_inner()) = Some(st);
            *ENGINE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Engine::new(lib, cfg));
        }
        Err(e) => {
            log(&format!("the history folder could not be used: {:?}", e.kind()));
            trouble(Some("Magpie could not use its folder on this Mac.".into()));
        }
    }
}

fn load_settings() -> Settings {
    Settings::load(&std::fs::read_to_string(data_dir().join("settings.json")).unwrap_or_default())
}

// ---- the permission ----------------------------------------------------------------------------------------------

pub fn access() -> Access {
    if tap::is_on() {
        return if DEAF.load(SeqCst) { Access::Partial } else { Access::On };
    }
    if sys::trusted() {
        return if LATE_GRANT.load(SeqCst) { Access::NeedsRestart } else { Access::Partial };
    }
    Access::Off
}

/// Follows the permission as it comes and goes. Runs every few seconds and costs next to nothing.
fn watch_access() {
    let trusted = sys::trusted();
    let before = LAST_TRUST.swap(trusted, SeqCst);
    if tap::is_on() && !trusted {
        tap::stop();
        setup::tap_state_changed();
    } else if tap::is_on() {
        if !AWAY.load(SeqCst) {
            tap::check_up();
        }
    } else if trusted && paste_list::is_built() {
        if !before {
            TRIES.store(5, SeqCst);
        }
        let left = TRIES.load(SeqCst);
        if left > 0 {
            TRIES.store(left - 1, SeqCst);
            let ok = tap::start();
            LATE_GRANT.store(!ok, SeqCst);
            setup::tap_state_changed();
            if ok {
                let k = keys_now().main;
                panels::flash(&format!("{} is on. Hold {} and tap {}", k.text(), k.mods.text(), keys::name(k.code)));
            }
        }
    }
    let deaf = tap::seems_deaf();
    if DEAF.swap(deaf, SeqCst) != deaf {
        log(if deaf { "allowed, but no keys arrive" } else { "keys arrive" });
        if deaf {
            guard("window", setup::open);
        }
        setup::tap_state_changed();
    }
}

pub fn ask_access() {
    let (a, b, _) = sys::os_version();
    sys::ask_for_trust();
    if Era::of(a, b) == Era::Override {
        // From 27.3 this puts us under Recently Requested, and shows no question of its own.
        objc2_core_graphics::CGRequestPostEventAccess();
    }
    on_main_after(500, open_privacy);
}

pub fn open_privacy() {
    if let Some(u) = NSURL::URLWithString(&NSString::from_str("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")) {
        NSWorkspace::sharedWorkspace().openURL(&u);
    }
}

// ---- facts about this copy of the app -----------------------------------------------------------------------------

pub fn bundle_path() -> String {
    NSBundle::mainBundle().bundlePath().to_string()
}

pub fn in_apps_folder() -> bool {
    let p = bundle_path();
    p.starts_with("/Applications/") || p.starts_with(&format!("{}/Applications/", home().display()))
}

/// Clipboard apps known to catch ⌘V themselves, by the name macOS shows, in small letters. Two of them at once
/// would both answer the same press, so Set Up offers to quit the other one. Add more here.
const ALSO_CATCH_PASTE: &[&str] = &["clipen"];

/// Another clipboard app that takes ⌘V the same way.
pub fn other_app() -> Option<(Retained<NSRunningApplication>, String)> {
    NSWorkspace::sharedWorkspace().runningApplications().iter().find_map(|a| {
        let n = a.localizedName().map(|s| s.to_string()).unwrap_or_default();
        ALSO_CATCH_PASTE.contains(&n.to_lowercase().as_str()).then_some((a, n))
    })
}

pub fn restart() {
    save_now();
    let p = bundle_path();
    // Opens the new one only once this one is gone, or macOS would just bring this one back.
    let wait = "n=0; while kill -0 $1 2>/dev/null && [ $n -lt 50 ]; do sleep 0.1; n=$((n+1)); done; sleep 0.3; exec /usr/bin/open \"$0\"";
    let _ = std::process::Command::new("/bin/sh").args(["-c", wait, &p, &std::process::id().to_string()]).spawn();
    if let Some(m) = MainThreadMarker::new() {
        NSApplication::sharedApplication(m).terminate(None);
    }
}

// ---- windows --------------------------------------------------------------------------------------------------------

/// Brings Magpie itself to the front, so that a window or a question of its own can be typed in.
pub fn to_front() {
    let m = kit::mtm();
    let app = NSApplication::sharedApplication(m);
    if kit::can(&app, sel!(activate)) {
        app.activate();
    }
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
}

/// Shows one of Magpie's windows. While one is open, Magpie is an ordinary app with a Dock icon and its own
/// menus. With none open it goes back to the menu bar alone.
pub fn bring_forward(w: &NSWindow) {
    let app = NSApplication::sharedApplication(kit::mtm());
    if !app.isActive() {
        BEFORE.with(|b| *b.borrow_mut() = NSWorkspace::sharedWorkspace().frontmostApplication());
    }
    if app.activationPolicy() != NSApplicationActivationPolicy::Regular {
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        // macOS can need a moment before it shows the menus of an app that has just become an ordinary one.
        on_main_after(120, || {
            if history::is_open() || prefs::is_open() || setup::is_open() {
                to_front();
            }
        });
    }
    to_front();
    if w.isMiniaturized() {
        w.deminiaturize(None);
    }
    w.makeKeyAndOrderFront(None);
}

thread_local! {
    /// The app that was in use before one of Magpie's windows came up.
    static BEFORE: RefCell<Option<Retained<NSRunningApplication>>> = const { RefCell::new(None) };
}

/// Opened by hand: a window has to come up. The history, or else Set Up, or else a plain message.
fn show_something() {
    guard("the history window", history::open);
    if !history::is_open() {
        guard("the set-up window", setup::open);
    }
    on_main_after(1500, make_sure_of_a_window);
}

fn make_sure_of_a_window() {
    if history::is_open() || setup::is_open() || prefs::is_open() {
        return;
    }
    log("no window came up");
    guard("a message", crate::dialogs::no_window);
}

/// Whether macOS opened Magpie because the person logged in. Then it stays quietly in the menu bar.
fn opened_at_login() -> bool {
    guard("how it was opened", || unsafe {
        let four = |s: &[u8; 4]| u32::from_be_bytes(*s);
        let Some(c) = objc2::runtime::AnyClass::get(c"NSAppleEventManager") else { return false };
        let m: Option<Retained<AnyObject>> = msg_send![c, sharedAppleEventManager];
        let Some(m) = m else { return false };
        let e: Option<Retained<AnyObject>> = msg_send![&*m, currentAppleEvent];
        let Some(e) = e else { return false };
        let p: Option<Retained<AnyObject>> = msg_send![&*e, paramDescriptorForKeyword: four(b"prdt")];
        let Some(p) = p else { return false };
        let v: u32 = msg_send![&*p, enumCodeValue];
        v == four(b"lgit")
    })
    .unwrap_or(false)
}

fn settle_presence() {
    if history::is_open() || prefs::is_open() || setup::is_open() {
        return;
    }
    let app = NSApplication::sharedApplication(kit::mtm());
    // The keyboard goes back to where it was, so the next ⌘V lands where it is meant to.
    let before = BEFORE.with(|b| b.borrow_mut().take()).filter(|b| !b.isTerminated());
    if let (true, Some(b)) = (app.isActive(), before) {
        app.yieldActivationToApplication(&b);
        b.activateFromApplication_options(&NSRunningApplication::currentApplication(), NSApplicationActivationOptions::empty());
    }
    if app.activationPolicy() != NSApplicationActivationPolicy::Accessory {
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
}

/// Hands the chosen accent colour to macOS, which gives it to every control. True when it differs from the
/// one in use. macOS reads it when an app starts.
pub fn use_accent() -> bool {
    let tint = with(|e| e.cfg.tint).unwrap_or_else(|| load_settings().tint);
    let d = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str("AppleAccentColor");
    let own = d.persistentDomainForName(&NSString::from_str(APP_ID)).and_then(|d| d.objectForKey(&key)).and_then(|n| n.downcast::<NSNumber>().ok()).map(|n| n.as_i64());
    let want = tint.number();
    if own == want {
        return false;
    }
    match want {
        Some(n) => d.setInteger_forKey(n as isize, &key),
        None => d.removeObjectForKey(&key),
    }
    true
}

/// Sleep, a locked screen, another person's turn at this Mac: the list closes, and Magpie hardly looks at all.
fn went_away() {
    if AWAY.swap(true, SeqCst) {
        return;
    }
    act(|e, _| {
        let mut fx = vec![];
        e.close(&mut fx);
        fx
    });
}

/// Back again. macOS can take a few seconds before it answers truly, so this looks more than once.
fn came_back() {
    if AWAY.swap(false, SeqCst) {
        BREAKS.fetch_add(1, SeqCst);
        tap::count_afresh();
        log("awake again");
    }
    for ms in [200, 1500, 5000] {
        on_main_after(ms, || {
            watch_access();
            use_keys();
            clip::look();
        });
    }
}

// ---- the app object --------------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct DelegateIvars {
    status: OnceCell<Retained<NSStatusItem>>,
    keep: RefCell<Vec<Retained<AnyObject>>>,
    ticks: Cell<u32>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpieDelegate"]
    #[ivars = DelegateIvars]
    pub struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _n: &NSNotification) {
            guard("starting", || self.start(std::env::args().any(|a| a == "--revived")));
        }
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_reopen(&self, _a: &NSApplication, _v: bool) -> bool {
            guard("window", show_something);
            true
        }
        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn secure_restore(&self, _a: &NSApplication) -> bool {
            true
        }
        #[unsafe(method(applicationDidChangeScreenParameters:))]
        fn screens_changed(&self, _n: &NSNotification) {
            // A list left open would hang where a screen used to be.
            guard("screens", || act(|e, _| {
                let mut fx = vec![];
                e.close(&mut fx);
                fx
            }));
        }
        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _n: &NSNotification) {
            guardian::rest();
            tap::stop();
            with(|e| e.lib.empty_trash());
            save_now();
            log("closed");
        }
    }

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _n: &NSNotification) {
            guard("window", windows_changed);
        }
        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _n: &NSNotification) {
            guard("window", prefs::stop_recording);
        }
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _n: &NSNotification) {
            guard("window", prefs::stop_recording);
            on_main_after(60, || {
                if !history::is_open() {
                    history::closed();
                }
                settle_presence();
            });
            on_main_after(5000, || {
                if !(history::is_open() || prefs::is_open() || setup::is_open()) {
                    rows::forget_large();
                    in_background("tidying up", sys::give_back_memory);
                }
            });
        }
    }

    unsafe impl NSControlTextEditingDelegate for Delegate {
        #[unsafe(method(controlTextDidChange:))]
        fn text_did_change(&self, _n: &NSNotification) {
            guard("search", history::searched);
        }
    }
    unsafe impl NSTextFieldDelegate for Delegate {}
    unsafe impl NSSearchFieldDelegate for Delegate {}

    unsafe impl NSMenuDelegate for Delegate {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, m: &NSMenu) {
            guard("menu", || self.fill_menu(m));
        }
    }

    impl Delegate {
        #[unsafe(method(tick:))]
        fn tick(&self, t: Option<&NSTimer>) {
            guard("clipboard", clip::look);
            let n = self.ivars().ticks.get().wrapping_add(1);
            self.ivars().ticks.set(n);
            if n % 3 == 0 {
                guard("permission", watch_access);
                guard("what it takes", watch_calm);
            }
            // With the keys on, ⌘C is noticed at once, and a click with the mouse and opening the list make it
            // look too, so this is only for copies made some other way. Nobody there: hardly any need to look.
            use objc2_core_graphics::*;
            let since = |t| CGEventSource::seconds_since_last_event_type(CGEventSourceStateID::CombinedSessionState, t);
            if AWAY.load(SeqCst) && since(CGEventType(u32::MAX)) < 2.0 {
                // Someone is here, although macOS did not say so.
                came_back();
            }
            let wait = if AWAY.load(SeqCst) {
                15.0
            } else if since(CGEventType(u32::MAX)) > 30.0 {
                4.0
            } else if tap::is_on() {
                2.5
            } else if since(CGEventType::KeyDown) < 3.0 {
                // Without the permission Magpie can't hear ⌘C, so while someone types it looks more often.
                0.15
            } else {
                0.6
            };
            if let Some(t) = t {
                t.setFireDate(&NSDate::dateWithTimeIntervalSinceNow(wait));
                t.setTolerance(wait / 3.0);
            }
        }
        #[unsafe(method(keyboardChanged:))]
        fn keyboard_changed(&self, _n: Option<&AnyObject>) {
            on_main(|| {
                sys::read_keyboard();
                prefs::keyboard_changed();
                windows_changed();
            });
        }
        #[unsafe(method(stirred:))]
        fn stirred(&self, n: Option<&NSNotification>) {
            let Some(n) = n else { return };
            guard("sleep and wake", || unsafe {
                let name = &*n.name();
                if name == NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification {
                    panels::dress_again();
                } else if name == NSWorkspaceWillSleepNotification || name == NSWorkspaceScreensDidSleepNotification || name == NSWorkspaceSessionDidResignActiveNotification || name.to_string() == LOCKED {
                    went_away();
                } else {
                    came_back();
                }
            });
        }
        #[unsafe(method(searched:))]
        fn searched(&self, _s: Option<&AnyObject>) {
            guard("search", history::searched);
        }
        #[unsafe(method(accessChanged:))]
        fn access_changed(&self, _n: Option<&AnyObject>) {
            // The list in System Settings changed. macOS needs a moment before it answers truly.
            guard("permission", watch_access);
            on_main_after(400, watch_access);
        }
        #[unsafe(method(openList:))]
        fn open_list(&self, _s: Option<&AnyObject>) {
            on_main_after(120, toggle_list);
        }
        #[unsafe(method(openHistory:))]
        fn open_history_window(&self, _s: Option<&AnyObject>) {
            guard("a command", history::open);
        }
        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _s: Option<&AnyObject>) {
            guard("a command", || prefs::open(None));
        }
        #[unsafe(method(openSetup:))]
        fn open_setup(&self, _s: Option<&AnyObject>) {
            guard("a command", setup::open);
        }
        #[unsafe(method(runCheck:))]
        fn run_check(&self, _s: Option<&AnyObject>) {
            guard("a command", || {
                setup::open();
                setup::start_check();
            });
        }
        #[unsafe(method(savePictures:))]
        fn save_pictures(&self, _s: Option<&AnyObject>) {
            guard("a command", crate::demo::start);
        }
        #[unsafe(method(newCollection:))]
        fn new_collection(&self, _s: Option<&AnyObject>) {
            guard("a command", || {
                crate::dialogs::new_collection();
            });
        }
        #[unsafe(method(clearHistory:))]
        fn clear_history(&self, _s: Option<&AnyObject>) {
            guard("a command", crate::dialogs::clear_history);
        }
        #[unsafe(method(findItem:))]
        fn find_item(&self, _s: Option<&AnyObject>) {
            guard("a command", history::find);
        }
        #[unsafe(method(copyItem:))]
        fn copy_item(&self, _s: Option<&AnyObject>) {
            guard("a command", history::copy);
        }
        #[unsafe(method(openItem:))]
        fn open_item_(&self, _s: Option<&AnyObject>) {
            guard("a command", history::open_chosen);
        }
        #[unsafe(method(floatItem:))]
        fn float_item(&self, _s: Option<&AnyObject>) {
            guard("a command", history::float);
        }
        #[unsafe(method(pinItem:))]
        fn pin_item(&self, _s: Option<&AnyObject>) {
            guard("a command", history::pin_chosen);
        }
        #[unsafe(method(noteItem:))]
        fn note_item(&self, _s: Option<&AnyObject>) {
            guard("a command", history::note);
        }
        #[unsafe(method(deleteItem:))]
        fn delete_item(&self, _s: Option<&AnyObject>) {
            guard("a command", history::delete);
        }
        /// ⌘C with the history list in front, where no text takes it first.
        #[unsafe(method(copy:))]
        fn copy_(&self, _s: Option<&AnyObject>) {
            guard("a command", history::copy);
        }
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, i: &NSMenuItem) -> bool {
            guard("menu", || i.action().and_then(history::allowed).unwrap_or(true)).unwrap_or(true)
        }
        #[unsafe(method(validateToolbarItem:))]
        fn validate_toolbar_item(&self, i: &NSToolbarItem) -> bool {
            guard("toolbar", || i.action().and_then(history::allowed).unwrap_or(true)).unwrap_or(true)
        }
        #[unsafe(method(togglePause:))]
        fn toggle_pause(&self, _s: Option<&AnyObject>) {
            act(|e, _| {
                e.cfg.paused = !e.cfg.paused;
                save_settings(&e.cfg);
                vec![Fx::Save]
            });
        }
    }
);

const LOCKED: &str = "com.apple.screenIsLocked";
const UNLOCKED: &str = "com.apple.screenIsUnlocked";

thread_local! {
    static DELEGATE: OnceCell<Retained<Delegate>> = const { OnceCell::new() };
}

pub fn with_delegate(f: impl FnOnce(&Delegate)) {
    let d = DELEGATE.with(|d| d.get().cloned());
    if let Some(d) = d {
        f(&d);
    }
}

/// While the list is open with ⌘ (or another key) held, makes sure it really is still held. If a key-up was ever missed,
/// the list must not stay stuck on screen.
fn still_held() {
    let open = with(|e| e.session.as_ref().map(|s| s.latched)).flatten();
    let Some(latched) = open else {
        HOLD_WATCH.store(false, SeqCst);
        return;
    };
    if !latched && tap::is_on() {
        use objc2_core_graphics::*;
        let k = keys_now();
        let held = |s| k.held(tap::mods_of(CGEventSource::flags_state(s)));
        // Two views of the keyboard: one misses keys sent by remote control, the other ones from the desk.
        if !held(CGEventSourceStateID::HIDSystemState) && !held(CGEventSourceStateID::CombinedSessionState) {
            log("the held key went up unheard, closing the list");
            act(|e, t| e.cmd_lost(t));
        }
    }
    on_main_after(500, still_held);
}

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars::default());
        unsafe { msg_send![super(this), init] }
    }

    fn start(&self, revived: bool) {
        let mtm = self.mtm();
        let quiet = revived || opened_at_login();
        guardian::stage("looking around");
        let (a, b, c) = sys::os_version();
        log(&format!("Magpie {VERSION} on macOS {a}.{b}.{c}, {}", std::env::consts::ARCH));
        *STARTED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        guardian::stage("taking over from an older Magpie");
        if !guard("older copies", take_over).unwrap_or(true) {
            guardian::answers();
            crate::dialogs::older_stays();
            NSApplication::sharedApplication(mtm).terminate(None);
            return;
        }
        media::clean_out_dir();
        // Each on its own, so that one that fails takes nothing else with it.
        guardian::stage("the menu bar icon");
        guard("the menu bar icon", || self.menu_bar(mtm));
        guardian::stage("the menus");
        guard("the menus", menus::build);
        guardian::stage("the small bar");
        guard("the small bar", panels::build);
        guardian::stage("the list");
        guard("the list", paste_list::build);
        guardian::stage("the keyboard");
        guard("the keyboard", sys::read_keyboard);
        guard("the mouse", || self.watch_mouse());
        guardian::stage("listening to macOS");
        guard("listening to macOS", || self.listen());
        guardian::stage("the history");
        in_background("opening", move || {
            open_history();
            OPENED.store(true, SeqCst);
            on_main(move || opened(quiet, revived));
        });
        // From here on Magpie can speak for itself, also when the keychain keeps it waiting.
        on_main_after(6000, || {
            if !OPENED.load(SeqCst) {
                log("the history takes long to open");
                guardian::answers();
                crate::dialogs::still_waiting();
            }
        });
    }

    /// Everything macOS tells an app that asks, and the clock that looks at the clipboard.
    fn listen(&self) {
        unsafe {
            NSDistributedNotificationCenter::defaultCenter().addObserver_selector_name_object_suspensionBehavior(
                self,
                sel!(accessChanged:),
                Some(&NSString::from_str("com.apple.accessibility.api")),
                None,
                // Magpie is nearly never the app in front, and macOS would hold these back until it is.
                NSNotificationSuspensionBehavior::DeliverImmediately,
            );
            NSDistributedNotificationCenter::defaultCenter().addObserver_selector_name_object_suspensionBehavior(
                self,
                sel!(keyboardChanged:),
                Some(&NSString::from_str("com.apple.Carbon.TISNotifySelectedKeyboardInputSourceChanged")),
                None,
                NSNotificationSuspensionBehavior::DeliverImmediately,
            );
            let quiet = NSDistributedNotificationCenter::defaultCenter();
            for n in [LOCKED, UNLOCKED] {
                quiet.addObserver_selector_name_object_suspensionBehavior(self, sel!(stirred:), Some(&NSString::from_str(n)), None, NSNotificationSuspensionBehavior::DeliverImmediately);
            }
            let ws = NSWorkspace::sharedWorkspace().notificationCenter();
            for n in [
                NSWorkspaceWillSleepNotification,
                NSWorkspaceDidWakeNotification,
                NSWorkspaceScreensDidSleepNotification,
                NSWorkspaceScreensDidWakeNotification,
                NSWorkspaceSessionDidResignActiveNotification,
                NSWorkspaceSessionDidBecomeActiveNotification,
                NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
            ] {
                ws.addObserver_selector_name_object(self, sel!(stirred:), Some(n), None);
            }
            let t = NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(0.6, self, sel!(tick:), None, true);
            t.setTolerance(0.2);
            NSRunLoop::mainRunLoop().addTimer_forMode(&t, NSRunLoopCommonModes);
            // Without this, macOS slows down apps with no window, and ⌘V would feel late.
            let a = NSProcessInfo::processInfo().beginActivityWithOptions_reason(NSActivityOptions::UserInitiatedAllowingIdleSystemSleep, &NSString::from_str("Listening for the paste shortcut"));
            self.ivars().keep.borrow_mut().push(Retained::cast_unchecked(a));
        }
    }

    fn menu_bar(&self, mtm: MainThreadMarker) {
        let i = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        if let Some(b) = i.button(mtm) {
            let img = NSBundle::mainBundle().pathForResource_ofType(Some(&NSString::from_str("MenuIcon")), Some(&NSString::from_str("png"))).and_then(|p| NSImage::initWithContentsOfFile(NSImage::alloc_image(), &p));
            match img {
                Some(img) => {
                    img.setSize(NSSize::new(18.0, 18.0));
                    img.setTemplate(true);
                    b.setImage(Some(&img));
                }
                None => b.setTitle(&NSString::from_str("M")),
            }
            b.setToolTip(Some(&NSString::from_str("Magpie")));
        }
        let m = NSMenu::new(mtm);
        m.setDelegate(Some(ProtocolObject::from_ref(self)));
        i.setMenu(Some(&m));
        let _ = self.ivars().status.set(i);
    }

    fn fill_menu(&self, m: &NSMenu) {
        let mtm = self.mtm();
        m.removeAllItems();
        let add = |t: &str, s: Option<objc2::runtime::Sel>, k: &str| {
            let i = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(t), s, &NSString::from_str(k)) };
            if s.is_some_and(|s| s != sel!(terminate:)) {
                unsafe { i.setTarget(Some(self)) };
            }
            m.addItem(&i);
            i
        };
        if access() != Access::On {
            add(&format!("{} Is Off. Set It Up…", keys_now().main.text()), Some(sel!(openSetup:)), "");
            m.addItem(&NSMenuItem::separatorItem(mtm));
        }
        // The key is shown beside the words. Ones the menu can't show are left out.
        let open = keys_now().open.map(|c| (c.mods, if c.code == magpie_core::engine::key::SPACE { " ".into() } else { keys::name(c.code).to_lowercase() })).filter(|c| c.1.chars().count() == 1);
        let l = add("Open List", Some(sel!(openList:)), open.as_ref().map_or("", |c| &c.1));
        if let Some((m, _)) = open {
            let all = [(m.cmd, NSEventModifierFlags::Command), (m.ctrl, NSEventModifierFlags::Control), (m.opt, NSEventModifierFlags::Option), (m.shift, NSEventModifierFlags::Shift)];
            l.setKeyEquivalentModifierMask(all.iter().filter(|a| a.0).fold(NSEventModifierFlags::empty(), |f, a| f | a.1));
        }
        add("Show History", Some(sel!(openHistory:)), "");
        // The newest copies, to paste with one click.
        let recent = with(|e| e.lib.ordered(0).into_iter().take(8).map(|i| magpie_core::ui::list::line(i, "", now())).collect::<Vec<_>>()).unwrap_or_default();
        let ids = with(|e| e.lib.ordered(0).into_iter().take(8).map(|i| i.id).collect::<Vec<_>>()).unwrap_or_default();
        if !recent.is_empty() {
            m.addItem(&NSMenuItem::sectionHeaderWithTitle(&NSString::from_str("Paste Again"), mtm));
        }
        for (l, id) in recent.iter().zip(ids) {
            let mut t: String = l.title.trim().chars().take(44).collect();
            if l.title.trim().chars().count() > 44 {
                t.push('…');
            }
            let i = kit::menu_item(m, &t, move || {
                // Once the menu is gone and the app in front has the keyboard back.
                on_main_after(150, move || act(move |e, t| e.paste_one(id, t)));
            });
            let (img, _) = kit::icon(&l.icon, 18.0);
            i.setImage(Some(&img));
            i.setToolTip(Some(&NSString::from_str(&l.under)));
        }
        m.addItem(&NSMenuItem::separatorItem(mtm));
        add("Settings…", Some(sel!(openSettings:)), "");
        let p = add("Pause Recording", Some(sel!(togglePause:)), "");
        if with(|e| e.cfg.paused).unwrap_or(false) {
            p.setState(NSControlStateValueOn);
        }
        add("Set Up and Check…", Some(sel!(openSetup:)), "");
        m.addItem(&NSMenuItem::separatorItem(mtm));
        add("Quit Magpie", Some(sel!(terminate:)), "");
    }

    /// Clicks elsewhere close a list that was left open, and a double-click places the next item when
    /// pasting one by one. Watching the mouse this way needs no permission and never delays a click.
    fn watch_mouse(&self) {
        let down = block2::RcBlock::new(|_e: std::ptr::NonNull<NSEvent>| {
            if with(|e| e.session.as_ref().is_some_and(|s| s.latched)).unwrap_or(false) {
                act(|e, _| e.click_outside());
            }
        });
        let up = block2::RcBlock::new(|e: std::ptr::NonNull<NSEvent>| {
            // Many copies are made with the mouse, from a menu or a button.
            clip::soon(&[60, 180, 400, 800]);
            let twice = unsafe { e.as_ref() }.r#type() == NSEventType::LeftMouseUp && unsafe { e.as_ref() }.clickCount() == 2;
            if twice && with(|e| e.queue.is_some()).unwrap_or(false) {
                // Let the app in front put its cursor there first.
                on_main_after(130, || act(|e, t| e.double_click(t)));
            }
        });
        let mut k = self.ivars().keep.borrow_mut();
        k.extend(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown, &down));
        k.extend(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp, &up));
    }
}

static OPENED: AtomicBool = AtomicBool::new(false);

/// What Magpie took over the last quarter of an hour with no window open: memory in tenths of a megabyte, and
/// processor time and wake-ups as they stood then. For the report.
static CALM: Mutex<Option<Calm>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct Calm {
    since: Instant,
    cpu: f64,
    wakes: u64,
    /// Set once enough time has passed: memory, percent of one processor, wake-ups a second, minutes.
    told: Option<(f64, f64, f64, f64)>,
}

/// Looks at that now and then. With a window open the count starts over.
fn watch_calm() {
    let open = history::is_open() || prefs::is_open() || setup::is_open();
    let mut c = CALM.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mb, wakes)) = sys::memory_mb() else { return };
    let told = c.and_then(|c| c.told);
    let fresh = Calm { since: Instant::now(), cpu: sys::cpu_ms(), wakes, told };
    let Some(old) = c.filter(|_| !open) else {
        *c = Some(fresh);
        return;
    };
    let secs = old.since.elapsed().as_secs_f64();
    if secs > 60.0 {
        let now = Some((mb, (fresh.cpu - old.cpu) / (secs * 10.0), wakes.saturating_sub(old.wakes) as f64 / secs, secs / 60.0));
        *c = Some(Calm { told: now, ..if secs > 900.0 { fresh } else { old } });
    }
}

pub fn calm_words() -> String {
    match CALM.lock().unwrap_or_else(|e| e.into_inner()).and_then(|c| c.told) {
        Some((mb, cpu, wakes, min)) => format!("In daily use with no window open: {mb:.0} MB of memory, {cpu:.2}% of one processor, {wakes:.1} wake-ups a second, over {min:.0} min"),
        None => "In daily use with no window open: not measured yet, it takes a minute without a window".into(),
    }
}

/// Two Magpies would fight over ⌘V, and would both write the same history. The one just opened is the one
/// the person wants, so an older one saves and quits. False when it would not go.
fn take_over() -> bool {
    let me = std::process::id() as i32;
    let same = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(APP_ID));
    let older: Vec<_> = same.iter().filter(|o| o.processIdentifier() > 0 && o.processIdentifier() != me).collect();
    let gone = |ms: u64| {
        let t = Instant::now();
        while older.iter().any(|o| sys::is_alive(o.processIdentifier())) {
            if t.elapsed().as_millis() as u64 > ms {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        true
    };
    if older.is_empty() {
        return true;
    }
    log(&format!("{} older Magpie running, asking it to quit", older.len()));
    for o in &older {
        o.terminate();
    }
    if gone(2500) {
        return true;
    }
    log("the older Magpie does not answer, ending it");
    for o in &older {
        o.forceTerminate();
    }
    let ok = gone(2500);
    log(if ok { "the older Magpie is gone" } else { "the older Magpie would not go" });
    ok
}

/// The history is there. Now ⌘V, the shortcut, and a window for whoever opened Magpie.
fn opened(quiet: bool, revived: bool) {
    guardian::stage("the look");
    guard("the look", || {
        panels::use_look();
        panels::dress_again();
    });
    guardian::stage("the keys");
    if !guard("the shortcut", use_keys).unwrap_or(false) {
        log("the shortcut that opens the list is taken by another app");
    }
    guard("the clipboard", clip::look);
    let trusted = sys::trusted();
    LAST_TRUST.store(trusted, SeqCst);
    let on = trusted && paste_list::is_built() && tap::start();
    let ms = STARTED.lock().ok().and_then(|s| *s).map_or(0, |s| s.elapsed().as_millis() as u64);
    READY_MS.store(ms, SeqCst);
    log(&format!("ready after {ms} ms"));
    if let Some(at) = guardian::stopped_at() {
        trouble(Some(format!("Magpie stopped as it started last time, at “{at}”. This time it left out the glass and a few other things. Please run the check and send the report.")));
    } else {
        on_main_after(1200, || {
            guard("getting the list ready", paste_list::warm);
        });
        // Long after the start, when nothing else is going on.
        on_main_after(90_000, || {
            guard("older pictures", clip::read_older);
            in_background("tidying up", sys::give_back_memory);
        });
    }
    guardian::stage("the first window");
    let (setup_done, other) = (with(|e| e.cfg.setup_done).unwrap_or(false), other_app().is_some());
    let needs = !on || other || !setup_done || !in_apps_folder() || current_trouble().is_some() || !paste_list::is_built();
    if needs {
        guard("the set-up window", setup::open);
        on_main_after(1500, make_sure_of_a_window);
    } else if !quiet {
        show_something();
    }
    if on && !setup_done {
        act(|e, _| {
            e.cfg.setup_done = true;
            save_settings(&e.cfg);
            vec![]
        });
    }
    // The window is up and Magpie answers, so a check or a long job from here on is not a stuck start.
    on_main_after(200, guardian::answers);
    // Still here a few seconds later, with everything drawn: this start went well.
    on_main_after(3000, move || {
        guardian::started();
        log("started well");
        // Until now the minder looked after it.
        if !guardian::plain() {
            guard("watching over itself", || guardian::watch(&bundle_path(), revived));
        }
    });
}

trait AllocImage {
    fn alloc_image() -> objc2::rc::Allocated<NSImage>;
}
impl AllocImage for NSImage {
    fn alloc_image() -> objc2::rc::Allocated<NSImage> {
        <NSImage as objc2::AllocAnyThread>::alloc()
    }
}

define_class!(
    /// The app itself. macOS ends an app when one of its own controls trips over something while drawing.
    /// Magpie writes down what it was and goes on, so the rest keeps working.
    #[unsafe(super(NSApplication, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpieApp"]
    pub struct App;

    unsafe impl NSObjectProtocol for App {}

    impl App {
        #[unsafe(method(reportException:))]
        fn report_exception(&self, e: Option<&AnyObject>) {
            note_exception("reported", e);
        }
        #[unsafe(method(_crashOnException:))]
        fn crash_on_exception(&self, e: Option<&AnyObject>) {
            note_exception("while drawing", e);
        }
    }
);

/// Its name and reason. macOS writes both, about its own controls, so nothing copied is in them.
fn note_exception(when: &str, e: Option<&AnyObject>) {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    if COUNT.fetch_add(1, SeqCst) > 20 {
        return;
    }
    let words = guard("an error's words", || unsafe {
        let e = e?;
        if !kit::can(e, sel!(reason)) || !kit::can(e, sel!(name)) {
            return None;
        }
        let (n, r): (Option<Retained<NSString>>, Option<Retained<NSString>>) = (msg_send![e, name], msg_send![e, reason]);
        let t = |s: Option<Retained<NSString>>| s.map_or(String::new(), |t| t.to_string().chars().take(400).collect::<String>());
        Some(format!("{}: {}", t(n), t(r)))
    })
    .flatten()
    .unwrap_or_default();
    log(&format!("macOS refused something {when}: {words}"));
}

extern "C" fn uncaught(e: *const AnyObject) {
    note_exception("and ends the app", unsafe { e.as_ref() });
}

pub fn run() {
    let mtm = MainThreadMarker::new().expect("starts on the main thread");
    if let Some(f) = sys::find::<extern "C" fn(extern "C" fn(*const AnyObject))>(c"NSSetUncaughtExceptionHandler") {
        f(uncaught);
    }
    // Before anything asks macOS for a colour.
    guard("the accent color", use_accent);
    guardian::stage("the app object");
    let app = make(mtm);
    guardian::stage("the run loop");
    app.run();
}

/// The app object and the one that answers for it.
pub fn make(mtm: MainThreadMarker) -> Retained<NSApplication> {
    // The first to ask decides which kind of app object there is.
    let app: Retained<NSApplication> = unsafe { msg_send![<App as objc2::ClassType>::class(), sharedApplication] };
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let d = Delegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*d)));
    DELEGATE.with(|c| {
        let _ = c.set(d.retain());
    });
    app
}
