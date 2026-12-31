//! Hearing the shortcut, usually ⌘V, before the front app does. Runs on its own thread, so nothing Magpie draws or stores can
//! ever hold up typing. If anything here fails, keys simply go where they always went.
use crate::app;
use crate::paste::{self, press, press_paste, How, OURS};
use crate::util::{guard, log, now, on_main};
use magpie_core::engine::{Ev, Fx, Mods};
use magpie_core::keys::Chord;
use magpie_core::press::{Busy, Presses, Turn};
use objc2_core_foundation::*;
use objc2_core_graphics::*;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::{null_mut, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;

static ON: AtomicBool = AtomicBool::new(false);
/// Key presses that reached us, to tell a working tap from one macOS keeps silent.
static HEARD: AtomicUsize = AtomicUsize::new(0);
/// Set while the list is open or something else needs every key.
pub static LISTENING: AtomicBool = AtomicBool::new(false);
/// Set while the list is there or on its way.
pub static LIST: AtomicBool = AtomicBool::new(false);
/// Keys on their way to the engine by the slower road. Those that come after must not overtake them.
static LATE: AtomicU32 = AtomicU32::new(0);
/// Set while the person is choosing a key: every key then goes to Magpie's window as usual.
pub static RECORDING: AtomicBool = AtomicBool::new(false);
/// The shortcut to catch, packed into one number so it can be read on every key press without waiting.
static MAIN: AtomicU32 = AtomicU32::new(9 | 1 << 16);
static BASE: AtomicU32 = AtomicU32::new(0);
/// Whether ⌘ and the others are really held, as far as the keyboard has said.
static HELD: AtomicU32 = AtomicU32::new(0);
/// Presses kept back because they would have pasted a second time, for the report: a key still held down,
/// and a key that bounced.
pub static REPEATS: AtomicU32 = AtomicU32::new(0);
pub static BOUNCES: AtomicU32 = AtomicU32::new(0);
/// ⌘V made by another program, handed straight on.
pub static OTHERS: AtomicU32 = AtomicU32::new(0);
/// Times Magpie was too busy to answer, so that the front app pasted by itself.
pub static BUSY: AtomicU32 = AtomicU32::new(0);
/// Times macOS paused the keys, and times they had to be started again, for the report.
pub static PAUSED: AtomicU32 = AtomicU32::new(0);
pub static RESTARTED: AtomicU32 = AtomicU32::new(0);
/// Which start this is, so a thread that ends late does not switch off the one after it.
static TURN: AtomicU32 = AtomicU32::new(0);

extern "C" {
    fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
}

struct Port(CFRetained<CFMachPort>, CFRetained<CFRunLoop>);
// Turning a tap off and waking its run loop are both allowed from any thread.
unsafe impl Send for Port {}
static PORT: Mutex<Option<Port>> = Mutex::new(None);

/// Which keys the engine wants to hear of from now on.
pub fn hears(e: &magpie_core::engine::Engine) {
    LISTENING.store(e.is_listening(), SeqCst);
    LIST.store(e.session.is_some(), SeqCst);
}

pub fn is_on() -> bool {
    ON.load(SeqCst)
}

pub fn heard() -> usize {
    HEARD.load(SeqCst)
}

fn system_presses() -> u32 {
    CGEventSource::counter_for_event_type(CGEventSourceStateID::HIDSystemState, CGEventType::KeyDown)
}

/// macOS counts presses but none reach us: the permission covers only some apps.
pub fn seems_deaf() -> bool {
    is_on() && heard() == 0 && system_presses().wrapping_sub(BASE.load(SeqCst)) >= 8 && !crate::sys::secure_input()
}

fn pack(c: Chord) -> u32 {
    let m = c.mods;
    c.code as u32 | (m.cmd as u32) << 16 | (m.shift as u32) << 17 | (m.opt as u32) << 18 | (m.ctrl as u32) << 19
}

pub fn listen_for(c: Chord) {
    MAIN.store(pack(c), SeqCst);
}

pub fn mods_of(f: CGEventFlags) -> Mods {
    Mods {
        cmd: f.contains(CGEventFlags::MaskCommand),
        shift: f.contains(CGEventFlags::MaskShift),
        opt: f.contains(CGEventFlags::MaskAlternate),
        ctrl: f.contains(CGEventFlags::MaskControl),
    }
}

fn typed(e: &CGEvent) -> Option<char> {
    let mut buf = [0u16; 4];
    let mut n = 0;
    unsafe { CGEvent::keyboard_get_unicode_string(Some(e), 4, &mut n, buf.as_mut_ptr()) };
    char::decode_utf16(buf[..(n as usize).min(4)].iter().copied()).next()?.ok()
}

thread_local! {
    /// The paste key's own story. Only this thread hears keys.
    static PRESSES: RefCell<Presses> = RefCell::new(Presses::default());
    /// Our clock and the event's own, as of the last key, and how many of its ticks make a millisecond.
    static CLOCK: Cell<(i64, u64, u64)> = const { Cell::new((0, 0, 0)) };
    static UNSURE: Cell<i64> = const { Cell::new(0) };
}

/// When a key was really pressed, in milliseconds. Going by when we got to it would make two presses look
/// closer together than they were whenever this Mac is busy. macOS counts in billionths of a second on some
/// Macs and in its own ticks on others, so which it is gets worked out from two keys in a row.
fn pressed_at(e: &CGEvent) -> i64 {
    let (t, stamp) = (now(), CGEvent::timestamp(Some(e)));
    // Far from every other time, so that nothing is taken for a bounce.
    let unsure = || UNSURE.with(|u| u.replace(u.get() - 10_000) - 10_000);
    if stamp == 0 || CGEvent::integer_value_field(Some(e), CGEventField::EventSourceUnixProcessID) != 0 {
        return unsure();
    }
    CLOCK.with(|c| {
        let (t0, stamp0, mut per) = c.get();
        let (gap, ticks) = (t - t0, stamp.wrapping_sub(stamp0));
        if (150..20_000).contains(&gap) && stamp > stamp0 {
            per = if ticks / (gap as u64) < 200_000 { 24_000 } else { 1_000_000 };
        }
        c.set((t, stamp, per));
        if per == 0 { unsure() } else { (stamp / per) as i64 }
    })
}

/// True keeps the key from the front app.
fn handle(kind: CGEventType, e: &CGEvent) -> bool {
    let field = |f| CGEvent::integer_value_field(Some(e), f);
    if field(CGEventField::EventSourceUserData) == OURS {
        return false;
    }
    let mods = mods_of(CGEvent::flags(Some(e)));
    let code = field(CGEventField::KeyboardEventKeycode) as u16;
    let main = MAIN.load(SeqCst);
    let is_main = code as u32 == main & 0xffff;
    let at = pressed_at(e);
    match kind {
        CGEventType::KeyDown => {
            HEARD.fetch_add(1, SeqCst);
        }
        CGEventType::FlagsChanged => HELD.store(pack(Chord { mods, code: 0 }), SeqCst),
        CGEventType::KeyUp if is_main && PRESSES.with(|p| p.borrow_mut().up(at)) => return true,
        _ => {}
    }
    if RECORDING.load(SeqCst) || app::DEMO.load(SeqCst) {
        return false;
    }
    if kind == CGEventType::KeyDown && code == 53 && paste::stop_typing() {
        return true;
    }
    let ours = pack(Chord { mods, code }) == main;
    if ours && kind == CGEventType::KeyDown {
        // A mouse button, a dictation app or another helper pressing ⌘V for the person, with nobody holding
        // ⌘. There is nothing to wait for: it wants an ordinary paste, now, before it puts the clipboard back.
        let held = HELD.load(SeqCst) & main & !0xffff;
        if field(CGEventField::EventSourceUnixProcessID) != 0 && held != main & !0xffff {
            OTHERS.fetch_add(1, SeqCst);
            paste::note(How::Other);
            return false;
        }
    }
    let ev = match kind {
        CGEventType::KeyDown => {
            let repeat = field(CGEventField::KeyboardEventAutorepeat) != 0;
            if is_main {
                let turn = PRESSES.with(|p| {
                    let mut p = p.borrow_mut();
                    let t = p.down(ours, repeat, LISTENING.load(SeqCst), at);
                    REPEATS.store(p.repeats, SeqCst);
                    BOUNCES.store(p.bounces, SeqCst);
                    t
                });
                if turn == Turn::Drop {
                    return true;
                }
            }
            if !ours && !LISTENING.load(SeqCst) {
                // By letter too, since C and X stand elsewhere on some keyboards.
                if mods.cmd && (matches!(code, 7 | 8) || matches!(typed(e), Some('c' | 'x' | 'C' | 'X'))) {
                    // ⌘C or ⌘X: look at the clipboard right after it, often enough that two quick copies in a
                    // row are both seen. Someone fast needs about a tenth of a second for the next one.
                    crate::clip::soon(&[12, 28, 45, 65, 90, 120, 160, 220, 320, 500, 900]);
                }
                return false;
            }
            // With ⌥ or ⌃ held, macOS would hand us symbols where letters are meant.
            let ch = if mods.opt || mods.ctrl { crate::sys::typed(code, mods.shift) } else { typed(e) };
            Ev::Down { code, ch, mods, repeat }
        }
        _ if !LISTENING.load(SeqCst) => return false,
        CGEventType::KeyUp => Ev::Up { code },
        CGEventType::FlagsChanged => Ev::Flags(mods),
        _ => return false,
    };
    // Never wait long for the rest of the app: typing comes first.
    let r = if LATE.load(SeqCst) == 0 { app::with_quickly(Duration::from_millis(60), |en| en.event(ev, now())) } else { None };
    let Some(r) = r else {
        let down = matches!(ev, Ev::Down { .. });
        return match PRESSES.with(|p| p.borrow_mut().busy(down, ours, LIST.load(SeqCst), LISTENING.load(SeqCst))) {
            Busy::Pass => {
                if ours && down {
                    BUSY.fetch_add(1, SeqCst);
                    paste::note(How::Busy);
                    on_main(|| log("Magpie was busy, so the paste went straight to the app in front"));
                }
                false
            }
            Busy::Later { keep } => {
                LATE.fetch_add(1, SeqCst);
                on_main(move || {
                    // Counted down first, so that a slip further on can't leave the slow road open for good.
                    LATE.fetch_sub(1, SeqCst);
                    app::act(move |en, t| en.event(ev, t).fx);
                });
                keep
            }
        };
    };
    effects(r.fx);
    r.swallow
}

/// Plain pastes happen right here for speed. Everything else goes to the main thread, in order.
fn effects(fx: Vec<Fx>) {
    if fx.is_empty() {
        return;
    }
    if fx.iter().any(|f| matches!(f, Fx::Paste(_))) {
        return on_main(move || app::effects(fx));
    }
    let mut rest = vec![];
    for f in fx {
        match f {
            Fx::PasteNative => press_paste(How::AsItIs),
            Fx::Replay { code, mods } => press(code, mods),
            f => rest.push(f),
        }
    }
    if !rest.is_empty() {
        on_main(move || app::effects(rest));
    }
}

unsafe extern "C-unwind" fn callback(_: CGEventTapProxy, kind: CGEventType, e: NonNull<CGEvent>, _: *mut c_void) -> *mut CGEvent {
    if kind == CGEventType::TapDisabledByTimeout || kind == CGEventType::TapDisabledByUserInput {
        if is_on() {
            if let Some(p) = PORT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                CGEvent::tap_enable(&p.0, true);
            }
            PAUSED.fetch_add(1, SeqCst);
            log("macOS paused the keys, turned them back on");
            on_main(|| {
                app::act(|e, _| {
                    let mut fx = vec![];
                    e.close(&mut fx);
                    fx
                })
            });
        }
        return e.as_ptr();
    }
    match guard("key", || handle(kind, unsafe { e.as_ref() })) {
        Some(true) => null_mut(),
        _ => e.as_ptr(),
    }
}

/// Starts listening. False when macOS does not allow it.
pub fn start() -> bool {
    if is_on() {
        return true;
    }
    let (tx, rx) = mpsc::channel();
    let turn = TURN.fetch_add(1, SeqCst) + 1;
    let ok = std::thread::Builder::new().name("keys".into()).spawn(move || {
        // Typing passes through this thread, so it runs at the priority of the interface.
        unsafe { pthread_set_qos_class_self_np(0x21, 0) };
        let mask: CGEventMask = (1 << CGEventType::KeyDown.0) | (1 << CGEventType::KeyUp.0) | (1 << CGEventType::FlagsChanged.0);
        let port = unsafe { CGEvent::tap_create(CGEventTapLocation::SessionEventTap, CGEventTapPlacement::HeadInsertEventTap, CGEventTapOptions::Default, mask, Some(callback), null_mut()) };
        let Some(port) = port else {
            let _ = tx.send(false);
            return;
        };
        let (Some(src), Some(rl)) = (CFMachPort::new_run_loop_source(None, Some(&port), 0), CFRunLoop::current()) else {
            let _ = tx.send(false);
            return;
        };
        rl.add_source(Some(&src), unsafe { kCFRunLoopCommonModes });
        CGEvent::tap_enable(&port, true);
        let good = CGEvent::tap_is_enabled(&port);
        *PORT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Port(port.clone(), rl));
        HEARD.store(0, SeqCst);
        BASE.store(system_presses(), SeqCst);
        ON.store(good, SeqCst);
        let _ = tx.send(good);
        if good {
            CFRunLoop::run();
        }
        port.invalidate();
        if TURN.load(SeqCst) == turn {
            ON.store(false, SeqCst);
        }
    });
    let good = ok.is_ok() && rx.recv_timeout(Duration::from_secs(3)).unwrap_or(false);
    if !good {
        stop();
    }
    log(if good { "listening for keys" } else { "macOS did not let us listen for keys" });
    good
}

/// Presses heard and presses made, as of the last check.
static LAST: Mutex<(usize, u32)> = Mutex::new((0, 0));

/// Starts the count over, since what is typed at a locked screen never comes here.
pub fn count_afresh() {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = (0, 0);
}

/// Makes sure keys still arrive: every few seconds, and after sleep, a locked screen or another person's
/// turn at this Mac. macOS can switch a listener off without a word.
pub fn check_up() {
    if !is_on() {
        return;
    }
    let on = || PORT.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|p| CGEvent::tap_is_enabled(&p.0));
    if !on() {
        PAUSED.fetch_add(1, SeqCst);
        if let Some(p) = PORT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            CGEvent::tap_enable(&p.0, true);
        }
        if on() {
            log("the keys had gone quiet, turned them back on");
        } else {
            return start_again();
        }
    }
    // Presses are made and none arrive here, although some did before.
    let (h, s) = (heard(), system_presses());
    let (h0, s0) = std::mem::replace(&mut *LAST.lock().unwrap_or_else(|e| e.into_inner()), (h, s));
    if h > 0 && h == h0 && s0 > 0 && s.wrapping_sub(s0) >= 12 && !crate::sys::secure_input() {
        start_again();
    }
}

fn start_again() {
    RESTARTED.fetch_add(1, SeqCst);
    log("the keys stopped arriving, starting again");
    stop();
    start();
    app::window_changed();
}

/// Stops at once. macOS can freeze the keyboard if a permission is taken away while a tap is running, so
/// this is called the moment that is noticed.
pub fn stop() {
    ON.store(false, SeqCst);
    LISTENING.store(false, SeqCst);
    LIST.store(false, SeqCst);
    if let Some(p) = PORT.lock().unwrap_or_else(|e| e.into_inner()).take() {
        CGEvent::tap_enable(&p.0, false);
        p.0.invalidate();
        p.1.stop();
        log("stopped listening");
    }
}
