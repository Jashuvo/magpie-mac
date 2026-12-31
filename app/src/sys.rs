//! The few plain C calls into macOS that have no ready-made binding, and facts about this Mac.
use magpie_core::engine::Mods;
use magpie_core::keys::{self, Chord};
use objc2::runtime::AnyClass;
use objc2_core_foundation::{CFArray, CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_foundation::NSProcessInfo;
use std::cell::Cell;
use std::ffi::{c_void, CStr};
use std::ptr::{null_mut, NonNull};
use std::sync::atomic::{AtomicU16, Ordering::SeqCst};
use std::sync::RwLock;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrustedWithOptions(options: Option<&CFDictionary>) -> bool;
    static kAXTrustedCheckOptionPrompt: &'static CFString;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HotKeyId {
    pub signature: u32,
    pub id: u32,
}
#[repr(C)]
struct EventTypeSpec {
    class: u32,
    kind: u32,
}

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(target: *mut c_void, handler: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32, n: usize, list: *const EventTypeSpec, data: *mut c_void, out: *mut *mut c_void) -> i32;
    fn RegisterEventHotKey(code: u32, mods: u32, id: HotKeyId, target: *mut c_void, options: u32, out: *mut *mut c_void) -> i32;
    fn UnregisterEventHotKey(key: *mut c_void) -> i32;
    fn IsSecureEventInputEnabled() -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(o: *mut c_void);
}

extern "C" {
    fn dlopen(path: *const std::ffi::c_char, mode: i32) -> *mut c_void;
    fn dlsym(from: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
    fn proc_pid_rusage(pid: i32, flavor: i32, out: *mut Usage) -> i32;
    fn getrusage(who: i32, out: *mut Spent) -> i32;
    fn kill(pid: i32, what: i32) -> i32;
}

/// The app that gets what is typed.
pub fn front_pid() -> i32 {
    objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication().map_or(0, |a| a.processIdentifier())
}

/// Whether a program with this number is still there. Sends it nothing.
pub fn is_alive(pid: i32) -> bool {
    unsafe { kill(pid, 0) == 0 }
}

#[repr(C)]
#[derive(Default)]
struct Usage {
    uuid: [u8; 16],
    user: u64,
    system: u64,
    idle_wakeups: u64,
    interrupt_wakeups: u64,
    pageins: u64,
    wired: u64,
    resident: u64,
    footprint: u64,
    started: u64,
    ended: u64,
    /// Never filled in; room in case macOS ever writes more than it says.
    spare: [[u64; 10]; 4],
}

#[repr(C)]
#[derive(Default)]
struct Spent {
    user_s: i64,
    user_us: i32,
    pad: i32,
    system_s: i64,
    system_us: i32,
    pad2: i32,
    rest: [i64; 14],
}

pub fn trusted() -> bool {
    unsafe { AXIsProcessTrustedWithOptions(None) }
}

/// Asks macOS to list us and, up to 27.2, to show its own question.
pub fn ask_for_trust() -> bool {
    let d = unsafe { CFDictionary::from_slices(&[kAXTrustedCheckOptionPrompt], &[CFBoolean::new(true)]) };
    unsafe { AXIsProcessTrustedWithOptions(Some(d.as_opaque())) }
}

/// True while a password box has the keyboard to itself.
pub fn secure_input() -> bool {
    unsafe { IsSecureEventInputEnabled() != 0 }
}

pub fn os_version() -> (i64, i64, i64) {
    let v = NSProcessInfo::processInfo().operatingSystemVersion();
    (v.majorVersion as i64, v.minorVersion as i64, v.patchVersion as i64)
}

/// The macOS this app says it was made for, which decides the look macOS gives it. Read back from macOS.
pub fn made_for() -> Option<String> {
    let v = find::<extern "C" fn() -> u32>(c"dyld_get_program_sdk_version")?();
    (v > 0).then(|| format!("{}.{}", v >> 16, v >> 8 & 0xFF))
}

/// Whether one of those large parts is here already. Loads nothing.
pub fn loaded(framework: &str) -> bool {
    let class = match framework {
        "QuickLookUI" => c"QLPreviewView",
        "PDFKit" => c"PDFDocument",
        "Vision" => c"VNRecognizeTextRequest",
        "ServiceManagement" => c"SMAppService",
        _ => return false,
    };
    AnyClass::get(class).is_some()
}

/// Large parts of macOS that only some features use are loaded the first time they are needed. What
/// counts is that the class we want exists afterwards, wherever this macOS keeps it.
pub fn need(framework: &str) -> bool {
    if loaded(framework) {
        return true;
    }
    let base = "/System/Library/Frameworks";
    for path in [
        format!("{base}/{framework}.framework/Versions/A/{framework}"),
        format!("{base}/{framework}.framework/{framework}"),
        format!("{base}/Quartz.framework/Versions/A/Frameworks/{framework}.framework/Versions/A/{framework}"),
        format!("{base}/Quartz.framework/Versions/A/Quartz"),
    ] {
        let c = std::ffi::CString::new(path).unwrap();
        unsafe { dlopen(c.as_ptr(), 1) };
        if loaded(framework) {
            return true;
        }
    }
    crate::util::log(&format!("could not load {framework}"));
    false
}

extern "C" fn hot_key_pressed(_: *mut c_void, _: *mut c_void, _: *mut c_void) -> i32 {
    crate::util::guard("shortcut", crate::app::toggle_list);
    0
}

/// Looks a function of macOS up by name while running. For old ones Magpie can do without: were one ever
/// dropped, only that nicety is lost, instead of Magpie not starting at all.
pub fn find<T: Copy>(name: &CStr) -> Option<T> {
    assert!(std::mem::size_of::<T>() == std::mem::size_of::<*mut c_void>());
    // -2 means: in everything that is loaded already.
    let f = unsafe { dlsym(-2isize as *mut c_void, name.as_ptr()) };
    (!f.is_null()).then(|| unsafe { std::mem::transmute_copy(&f) })
}

type Source = extern "C" fn() -> *mut c_void;
type Property = extern "C" fn(*mut c_void, *const CFString) -> *const CFData;
type Translate = extern "C" fn(*const c_void, u16, u16, u32, u32, u32, *mut u32, usize, *mut usize, *mut u16) -> i32;

// ---- the shortcut that opens the list and keeps it open -----------------------------------------------------

const CMD: u32 = 1 << 8;
const SHIFT: u32 = 1 << 9;
const OPTION: u32 = 1 << 11;
const CONTROL: u32 = 1 << 12;

thread_local! {
    static HANDLER: Cell<bool> = const { Cell::new(false) };
    static OPEN_KEY: Cell<*mut c_void> = const { Cell::new(null_mut()) };
}

/// Uses this shortcut from now on, or none. This way of listening needs no permission. False when another
/// app has it already. Main thread only.
pub fn set_open_key(c: Option<Chord>) -> bool {
    const KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
    const PRESSED: u32 = 5;
    unsafe {
        let target = GetApplicationEventTarget();
        if !HANDLER.get() {
            let spec = EventTypeSpec { class: KEYBOARD, kind: PRESSED };
            let mut h = null_mut();
            if InstallEventHandler(target, hot_key_pressed, 1, &spec, null_mut(), &mut h) != 0 {
                return false;
            }
            HANDLER.set(true);
        }
        let old = OPEN_KEY.replace(null_mut());
        if !old.is_null() {
            UnregisterEventHotKey(old);
        }
        let Some(c) = c else { return true };
        let m = [(c.mods.cmd, CMD), (c.mods.shift, SHIFT), (c.mods.opt, OPTION), (c.mods.ctrl, CONTROL)].iter().filter(|m| m.0).map(|m| m.1).sum();
        let mut k = null_mut();
        let ok = RegisterEventHotKey(c.code as u32, m, HotKeyId { signature: u32::from_be_bytes(*b"MgPi"), id: 1 }, target, 0, &mut k) == 0;
        OPEN_KEY.set(if ok { k } else { null_mut() });
        ok
    }
}

/// Shortcuts macOS itself has switched on, such as the ones for Spotlight and screenshots.
pub fn taken() -> Vec<Chord> {
    let mut a: *mut CFArray = null_mut();
    let Some(copy) = find::<extern "C" fn(*mut *mut CFArray) -> i32>(c"CopySymbolicHotKeys") else { return vec![] };
    if copy(&mut a) != 0 {
        return vec![];
    }
    let Some(a) = NonNull::new(a) else { return vec![] };
    let a: CFRetained<CFArray<CFDictionary<CFString, CFType>>> = unsafe { CFRetained::from_raw(a.cast()) };
    let (code, mods, on) = (CFString::from_static_str("kHISymbolicHotKeyCode"), CFString::from_static_str("kHISymbolicHotKeyModifiers"), CFString::from_static_str("kHISymbolicHotKeyEnabled"));
    a.iter()
        .filter_map(|d| {
            let num = |k: &CFString| d.get(k)?.downcast::<CFNumber>().ok()?.as_i64();
            if !d.get(&on)?.downcast::<CFBoolean>().ok()?.as_bool() {
                return None;
            }
            let (c, m) = (u16::try_from(num(&code)?).ok().filter(|c| *c != u16::MAX)?, num(&mods)? as u32);
            // Two ways of writing the held keys are in use, eight or more bits apart.
            let has = |old: u32, new: u32| if m >= 1 << 16 { m & new != 0 } else { m & old != 0 };
            Some(Chord { code: c, mods: Mods { cmd: has(CMD, 1 << 20), shift: has(SHIFT, 1 << 17), opt: has(OPTION, 1 << 19), ctrl: has(CONTROL, 1 << 18) } })
        })
        .collect()
}

// ---- what is on the keys ------------------------------------------------------------------------------------------

/// What each key types with the keyboard language in use: alone, and with ⇧.
static TYPED: RwLock<Vec<(u16, Option<char>, Option<char>)>> = RwLock::new(Vec::new());
/// The key that means Paste together with ⌘. Not the same place on every keyboard.
static PASTE: AtomicU16 = AtomicU16::new(9);

pub fn paste_key() -> u16 {
    PASTE.load(SeqCst)
}

pub fn typed(code: u16, shift: bool) -> Option<char> {
    let t = TYPED.read().unwrap_or_else(|e| e.into_inner());
    if t.is_empty() {
        return keys::us(code, shift);
    }
    t.iter().find(|k| k.0 == code).and_then(|k| if shift { k.2 } else { k.1 })
}

/// `state`: 0 for the key alone, 1 with ⌘, 2 with ⇧.
fn on_key(layout: &CFData, code: u16, state: u32) -> Option<char> {
    let kind = find::<extern "C" fn() -> u8>(c"LMGetKbdType").map_or(0, |f| f());
    let translate: Translate = find(c"UCKeyTranslate")?;
    let (mut dead, mut n, mut buf) = (0u32, 0usize, [0u16; 8]);
    // Displaying (3), and accents on their own rather than waiting for a letter (1).
    let r = translate(layout.byte_ptr().cast(), code, 3, state, kind as u32, 1, &mut dead, buf.len(), &mut n, buf.as_mut_ptr());
    if r != 0 || n == 0 || n > buf.len() {
        return None;
    }
    char::decode_utf16(buf[..n].iter().copied()).next()?.ok().filter(|c| !c.is_control() && !('\u{F700}'..='\u{F8FF}').contains(c))
}

fn with_layout<R>(source: &CStr, f: impl FnOnce(&CFData) -> R) -> Option<R> {
    let property: Property = find(c"TISGetInputSourceProperty")?;
    let key: *const *const CFString = find(c"kTISPropertyUnicodeKeyLayoutData")?;
    let source = find::<Source>(source)?();
    if source.is_null() {
        return None;
    }
    let r = unsafe { property(source, *key).as_ref() }.filter(|d| d.length() > 0).map(f);
    unsafe { CFRelease(source) };
    r
}

/// Reads the keyboard again. Runs at the start and whenever the keyboard language changes. Main thread only.
pub fn read_keyboard() {
    let codes = || (0u16..=50).chain([93, 94]);
    // Names come from the Latin side, since that is what is printed on nearly every key.
    let names = with_layout(c"TISCopyCurrentASCIICapableKeyboardLayoutInputSource", |l| {
        PASTE.store(codes().find(|c| on_key(l, *c, 1).is_some_and(|k| k.eq_ignore_ascii_case(&'v'))).unwrap_or(9), SeqCst);
        codes().filter_map(|c| on_key(l, c, 0).filter(|k| !k.is_whitespace()).map(|k| (c, k.to_uppercase().to_string()))).collect::<Vec<_>>()
    });
    if let Some(n) = names.filter(|n| n.len() > 20) {
        keys::set_layout(n);
    }
    let typed = with_layout(c"TISCopyCurrentKeyboardLayoutInputSource", |l| codes().map(|c| (c, on_key(l, c, 0), on_key(l, c, 2))).collect::<Vec<_>>());
    *TYPED.write().unwrap_or_else(|e| e.into_inner()) = typed.unwrap_or_default();
}

// ---- what Magpie itself uses ----------------------------------------------------------------------------------------

/// Memory in use as Activity Monitor counts it, in megabytes, and how often Magpie woke the processor.
pub fn memory_mb() -> Option<(f64, u64)> {
    let mut u = Usage::default();
    (unsafe { proc_pid_rusage(std::process::id() as i32, 0, &mut u) } == 0).then(|| (u.footprint as f64 / 1_048_576.0, u.idle_wakeups + u.interrupt_wakeups))
}

/// Hands memory that is free but still held back to macOS. It does this by itself too, only much later.
pub fn give_back_memory() {
    if let Some(f) = find::<extern "C" fn(*mut c_void, usize) -> usize>(c"malloc_zone_pressure_relief") {
        f(std::ptr::null_mut(), 0);
    }
}

/// Work nobody is waiting for: macOS gives it the small, cool processors.
pub fn go_calmly() {
    if let Some(f) = find::<extern "C" fn(u32, i32) -> i32>(c"pthread_set_qos_class_self_np") {
        f(0x11, 0);
    }
}

/// Processor time used since the start, in milliseconds.
pub fn cpu_ms() -> f64 {
    let mut s = Spent::default();
    unsafe { getrusage(0, &mut s) };
    (s.user_s + s.system_s) as f64 * 1000.0 + (s.user_us + s.system_us) as f64 / 1000.0
}
