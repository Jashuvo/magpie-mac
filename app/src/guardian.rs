//! Opens Magpie again if it ever crashes. A tiny shell waits, asleep, on a pipe from Magpie. If Magpie goes
//! down by a fault, it leaves one letter in the pipe on its way out, and the shell opens it again. Quit and
//! Force Quit leave no letter, so then it stays closed.
//!
//! While Magpie starts, a second one, the minder, waits for the word that a window can come up. If that word
//! never comes, it ends the stuck Magpie, opens it once more in the plain way, and if that fails too, it says
//! so in a message with a Copy Report button. So a start that fails is never silent.
use crate::util::{data_dir, log, log_handle, now, VERSION};
use std::os::fd::IntoRawFd;
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::SeqCst};
use std::sync::Mutex;

static PIPE: AtomicI32 = AtomicI32::new(-1);
/// The log, open from the start, so that even a crash can leave a line in it.
static LAST_WORDS: AtomicI32 = AtomicI32::new(-1);
/// The start before this one never got to its end. This one leaves out what could have stopped it.
static PLAIN: AtomicBool = AtomicBool::new(false);
static MINDER: Mutex<Option<Child>> = Mutex::new(None);
static STAGE: Mutex<&str> = Mutex::new("");
/// How often it was opened again in the last week, for the report.
pub static REVIVED: AtomicU32 = AtomicU32::new(0);
const FAULTS: [i32; 6] = [4, 5, 6, 8, 10, 11];
const TEN_MINUTES: i64 = 600_000;
const WEEK: i64 = 7 * 86_400_000;

extern "C" {
    fn signal(what: i32, how: usize) -> usize;
    fn raise(what: i32) -> i32;
    fn write(to: i32, what: *const std::ffi::c_void, n: usize) -> isize;
}

/// Runs in the middle of a crash, so it may only do the very simplest things.
extern "C" fn going_down(what: i32) {
    unsafe {
        let p = PIPE.load(SeqCst);
        if p >= 0 {
            write(p, b"C".as_ptr().cast(), 1);
        }
        let l = LAST_WORDS.load(SeqCst);
        if l >= 0 {
            let mut t = *b"went down, signal 00\n";
            t[18] += (what / 10 % 10) as u8;
            t[19] += (what % 10) as u8;
            write(l, t.as_ptr().cast(), t.len());
        }
        // Then macOS deals with it as usual, crash report included.
        signal(what, 0);
        raise(what);
    }
}

/// Magpie is being closed on purpose, so nothing that goes wrong from here on counts as a crash.
pub fn rest() {
    started();
    PIPE.store(-1, SeqCst);
}

fn starting() -> std::path::PathBuf {
    data_dir().join("starting")
}

/// The very first thing Magpie does. Leaves a note on disk that the start is under way, and reads the one a
/// start before this may have left behind.
pub fn begin() {
    let path = std::env::current_exe().unwrap_or_default();
    let place = if path.starts_with("/Applications") { "Applications" } else if path.starts_with("/Volumes") { "another drive" } else if path.to_string_lossy().contains("AppTranslocation") { "a hidden copy macOS made" } else { "another folder" };
    log(&format!("---- Magpie {VERSION} starting, from {place}"));
    if let Some(f) = log_handle() {
        LAST_WORDS.store(f.into_raw_fd(), SeqCst);
        for f in FAULTS {
            unsafe { signal(f, going_down as extern "C" fn(i32) as usize) };
        }
    }
    if let Ok(at) = std::fs::read_to_string(starting()) {
        PLAIN.store(true, SeqCst);
        *STAGE.lock().unwrap_or_else(|e| e.into_inner()) = Box::leak(at.trim().to_string().into_boxed_str());
        log(&format!("the last start stopped at: {}. Starting plainly", at.trim()));
    }
    stage("the beginning");
    mind(&path);
}

/// $0: how long to wait. $1: Magpie's own number. $2: the app. $3: the note on how far it came. $4: the log.
/// $5: "plain" when this is already the second try.
const MINDER_SCRIPT: &str = r#"
IFS= read -r -t "$0" word && [ "$word" = ok ] && exit 0
sleep 1
if kill -0 "$1" 2>/dev/null; then how="It got stuck"; kill -9 "$1"; sleep 1; else how="It stopped"; fi
at=$(cat "$3" 2>/dev/null)
echo "$how while starting, at: ${at:-an unknown place}" >> "$4"
# Another copy has taken its place already.
/usr/bin/pgrep -x Magpie >/dev/null && exit 0
if [ "$5" != plain ]; then exec /usr/bin/open "$2"; fi
said=$(/usr/bin/osascript -e 'on run a' -e 'set r to display alert "Magpie Could Not Start" message (item 1 of a) buttons {"Close", "Copy Report"} default button "Copy Report"' -e 'return button returned of r' -e 'end run' "$how at “${at:-an unknown place}”, twice. Press Copy Report and paste it in a bug report, so that it can be fixed. It holds nothing you copied. ⌘V pastes as always." 2>/dev/null)
if [ "$said" = "Copy Report" ]; then { /usr/bin/sw_vers; /usr/bin/tail -n 80 "$4"; } | LC_ALL=en_US.UTF-8 /usr/bin/pbcopy; fi
"#;

fn mind(program: &std::path::Path) {
    // Magpie.app/Contents/MacOS/Magpie
    let Some(bundle) = program.ancestors().nth(3).filter(|b| b.extension().is_some_and(|e| e == "app")) else { return };
    let c = Command::new("/bin/bash")
        .args(["-c", MINDER_SCRIPT, "25", &std::process::id().to_string()])
        .args([bundle, &starting(), &crate::util::log_file()])
        .arg(if plain() { "plain" } else { "first" })
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match c {
        Ok(c) => *MINDER.lock().unwrap_or_else(|e| e.into_inner()) = Some(c),
        Err(e) => log(&format!("nobody to mind the start: {:?}", e.kind())),
    }
}

/// Magpie answers and can show things itself, so the minder may go.
pub fn answers() {
    let Some(mut c) = MINDER.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    if let Some(mut p) = c.stdin.take() {
        let _ = p.write_all(b"ok\n");
    }
    crate::util::in_background("the minder", move || {
        let _ = c.wait();
    });
}

/// Notes how far the start has come, on disk, since a crash leaves no time for it.
pub fn stage(at: &str) {
    let _ = std::fs::create_dir_all(data_dir());
    let _ = std::fs::write(starting(), at);
    log(&format!("start: {at}"));
}

/// The start is over, and all is well.
pub fn started() {
    answers();
    let _ = std::fs::remove_file(starting());
}

/// Where the last start stopped, when it did.
pub fn stopped_at() -> Option<&'static str> {
    PLAIN.load(SeqCst).then(|| *STAGE.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn plain() -> bool {
    PLAIN.load(SeqCst)
}

fn notes() -> std::path::PathBuf {
    data_dir().join("restarts")
}

/// `revived`: this start is the shell's doing.
pub fn watch(bundle: &str, revived: bool) {
    if !bundle.ends_with(".app") {
        return;
    }
    let t = now();
    let mut times: Vec<i64> = std::fs::read_to_string(notes()).unwrap_or_default().lines().filter_map(|l| l.parse().ok()).filter(|x| t - x < WEEK && *x <= t).collect();
    if revived {
        log("opened again after a crash");
        times.push(t);
        let _ = std::fs::create_dir_all(data_dir());
        let _ = std::fs::write(notes(), times.iter().map(|t| format!("{t}\n")).collect::<String>());
    }
    REVIVED.store(times.len() as u32, SeqCst);
    // Something that fails again and again is better left closed than opened for ever.
    if times.iter().filter(|x| t - **x < TEN_MINUTES).count() >= 3 {
        return log("crashed three times in ten minutes, so it will not be opened by itself again");
    }
    let wait = "x=$(/bin/cat); case \"$x\" in *C) /bin/sleep 1; exec /usr/bin/open \"$0\" --args --revived;; esac";
    let child = Command::new("/bin/sh").args(["-c", wait, bundle]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    match child {
        Ok(mut c) => {
            let Some(p) = c.stdin.take() else { return };
            PIPE.store(p.into_raw_fd(), SeqCst);
        }
        Err(e) => log(&format!("nobody to open Magpie again after a crash: {:?}", e.kind())),
    }
}
