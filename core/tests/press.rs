//! The promise that matters most: one press of ⌘V never pastes twice. A front app, a keyboard and macOS in
//! between are played here, with Magpie's own rules in the middle, exactly as the Mac side puts them together.
use magpie_core::engine::*;
use magpie_core::library::*;
use magpie_core::model::*;
use magpie_core::names;
use magpie_core::press::*;
use magpie_core::settings::*;
use magpie_core::store::*;

const V: u16 = 9;

struct Desk {
    e: Engine,
    p: Presses,
    now: Ms,
    dir: std::path::PathBuf,
    /// Everything the front app pasted, newest last: the time, and how many things in one go.
    pasted: Vec<(Ms, usize)>,
    /// Plain letters v that reached the front app.
    typed: usize,
    cmd: bool,
    /// The history is in use by something else, so nobody answers in time.
    busy: bool,
    late: Vec<Ev>,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Desk {
    fn new() -> Desk {
        let dir = std::env::temp_dir().join(format!("magpie-press-{}", key_to_hex(&new_key())));
        let (store, i, _) = Store::open(&dir, &new_key()).unwrap();
        let mut lib = Library::new(i);
        for (n, t) in ["d", "c", "b", "a"].iter().enumerate() {
            let id = lib.add(NewContent::text(*t), &store, n as i64).unwrap();
            lib.on_clipboard = id;
        }
        Desk { e: Engine::new(lib, Settings::default()), p: Presses::default(), now: 1_000_000, dir, pasted: vec![], typed: 0, cmd: false, busy: false, late: vec![] }
    }
    fn out(&mut self, fx: Vec<Fx>) {
        for f in fx {
            match f {
                Fx::PasteNative => self.pasted.push((self.now, 1)),
                Fx::Paste(p) => self.pasted.push((self.now, p.parts.len())),
                _ => {}
            }
        }
    }
    fn mods(&self) -> Mods {
        if self.cmd { Mods::CMD } else { Mods::NONE }
    }
    /// What tap.rs does with one key event of V.
    fn v(&mut self, down: bool, repeat: bool) {
        if !down {
            if self.p.up(self.now) || !self.e.is_listening() {
                return;
            }
            return self.ask(Ev::Up { code: V });
        }
        let ours = self.cmd;
        if self.p.down(ours, repeat, self.e.is_listening(), self.now) == Turn::Drop {
            return;
        }
        if !ours && !self.e.is_listening() {
            self.typed += 1;
            return;
        }
        let ev = Ev::Down { code: V, ch: Some('v'), mods: self.mods(), repeat };
        if self.busy {
            match self.p.busy(true, ours, self.e.session.is_some(), self.e.is_listening()) {
                Busy::Pass if ours => self.pasted.push((self.now, 1)),
                Busy::Pass => self.typed += 1,
                Busy::Later { .. } => self.late.push(ev),
            }
            return;
        }
        let r = self.e.event(ev, self.now);
        self.out(r.fx);
        if !r.swallow {
            if ours { self.pasted.push((self.now, 1)) } else { self.typed += 1 }
        }
    }
    fn ask(&mut self, ev: Ev) {
        if self.busy {
            return self.late.push(ev);
        }
        let r = self.e.event(ev, self.now);
        self.out(r.fx);
    }
    fn set_cmd(&mut self, on: bool) {
        self.cmd = on;
        if self.e.is_listening() || self.busy {
            self.ask(Ev::Flags(self.mods()));
        }
    }
    fn set_busy(&mut self, on: bool) {
        self.busy = on;
        if !on {
            for ev in std::mem::take(&mut self.late) {
                self.ask(ev);
            }
        }
    }
    fn wait(&mut self, ms: Ms) {
        for _ in 0..ms / 5 {
            self.now += 5;
            if !self.busy {
                let fx = self.e.tick(self.now);
                self.out(fx);
            }
        }
    }
    /// Holds V for a while, repeating the way macOS makes it.
    fn hold(&mut self, ms: Ms) {
        self.v(true, false);
        let mut t = 0;
        while t < ms {
            self.wait(30.min(ms - t).max(5));
            t += 30;
            if t >= 400 && t < ms {
                self.v(true, true);
            }
        }
        self.v(false, false);
    }
}

#[test]
fn however_long_it_is_held_it_pastes_once() {
    for ms in [40, 120, 300, 700, 2000, 6000] {
        let mut d = Desk::new();
        d.set_cmd(true);
        d.hold(ms);
        d.wait(50);
        d.set_cmd(false);
        d.wait(1000);
        assert_eq!((d.pasted.len(), d.pasted[0].1), (1, 1), "held {ms} ms");
    }
}

#[test]
fn it_pastes_once_too_when_magpie_is_busy() {
    // The front app pastes by itself then. Up to 3.0.3 it pasted again with every repeat of the held key.
    let mut d = Desk::new();
    d.set_busy(true);
    d.set_cmd(true);
    d.hold(2500);
    d.wait(30);
    d.set_cmd(false);
    d.set_busy(false);
    d.wait(500);
    assert_eq!(d.pasted.len(), 1);
    assert!(d.p.repeats > 20);
    // Busy only for the first moment, while the key goes on being held.
    let mut d = Desk::new();
    d.set_cmd(true);
    d.set_busy(true);
    d.v(true, false);
    d.wait(100);
    d.set_busy(false);
    for _ in 0..40 {
        d.wait(30);
        d.v(true, true);
    }
    d.v(false, false);
    d.set_cmd(false);
    d.wait(500);
    assert_eq!(d.pasted.len(), 1);
    // Busy just as the keys come up: the paste comes a little later, and once.
    let mut d = Desk::new();
    d.set_cmd(true);
    d.v(true, false);
    d.wait(60);
    d.set_busy(true);
    d.v(false, false);
    d.set_cmd(false);
    d.wait(100);
    assert!(d.pasted.is_empty());
    d.set_busy(false);
    d.wait(500);
    assert_eq!(d.pasted.len(), 1);
}

#[test]
fn v_held_on_after_letting_go_of_command_types_nothing() {
    let mut d = Desk::new();
    d.set_cmd(true);
    d.v(true, false);
    d.wait(80);
    d.set_cmd(false);
    for _ in 0..30 {
        d.wait(30);
        d.v(true, true);
    }
    // And ⌘ pressed again meanwhile, on the way to another shortcut.
    d.set_cmd(true);
    for _ in 0..30 {
        d.wait(30);
        d.v(true, true);
    }
    d.v(false, false);
    d.set_cmd(false);
    d.wait(500);
    assert_eq!((d.pasted.len(), d.typed), (1, 0));
}

#[test]
fn a_worn_key_that_bounces_pastes_once_and_the_right_one() {
    let mut d = Desk::new();
    d.set_cmd(true);
    for (down, ms) in [(true, 60), (false, 5), (true, 5), (false, 5), (true, 5), (false, 60)] {
        d.v(down, false);
        d.wait(ms);
    }
    assert_eq!(d.e.session.as_ref().unwrap().sel, 0, "it did not go on to the next entry");
    d.set_cmd(false);
    d.wait(500);
    assert_eq!((d.pasted.len(), d.p.bounces), (1, 2));
    // Someone fast is not a worn key: two real taps go on to the second entry.
    let mut d = Desk::new();
    d.set_cmd(true);
    d.hold(45);
    d.wait(40);
    d.hold(45);
    assert_eq!(d.e.session.as_ref().unwrap().sel, 1);
}

#[test]
fn two_real_pastes_stay_two() {
    let mut d = Desk::new();
    for _ in 0..5 {
        d.set_cmd(true);
        d.wait(30);
        d.hold(50);
        d.wait(20);
        d.set_cmd(false);
        d.wait(60);
    }
    assert_eq!(d.pasted.len(), 5);
}

#[test]
fn writing_the_letter_v_is_left_alone() {
    let mut d = Desk::new();
    d.hold(1000);
    assert!(d.typed > 10 && d.pasted.is_empty() && !d.e.is_listening());
}

/// Thousands of odd ways to press the keys. However it goes, there is never more than one paste to a press
/// of V, and nothing goes in that was not picked on purpose.
#[test]
fn never_more_pastes_than_presses() {
    let mut seed = 7u64;
    let mut r = |n: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    for _ in 0..4000 {
        let mut d = Desk::new_quick();
        let mut presses = 0;
        let mut held = false;
        let mut story = vec![];
        for _ in 0..r(24) + 4 {
            let what = r(10);
            story.push((what, d.now - 1_000_000, d.pasted.len()));
            match what {
                0 | 1 => d.set_cmd(!d.cmd),
                2..=4 => {
                    held = !held;
                    presses += held as usize;
                    d.v(held, false);
                }
                5 | 6 if held => d.v(true, true),
                7 => d.set_busy(!d.busy),
                _ => d.wait([5, 10, 30, 60, 200, 700][r(6) as usize]),
            }
        }
        if held {
            d.v(false, false);
        }
        d.set_busy(false);
        d.set_cmd(false);
        d.wait(800);
        assert!(d.pasted.len() <= presses, "{} pastes from {presses} presses: {story:?} {:?}", d.pasted.len(), d.pasted);
        assert!(d.pasted.iter().all(|p| p.1 == 1));
    }
}

impl Desk {
    /// The same without going to disk each time.
    fn new_quick() -> Desk {
        use std::sync::OnceLock;
        static LIB: OnceLock<Index> = OnceLock::new();
        let index = LIB.get_or_init(|| Desk::new().e.lib.index.clone()).clone();
        let mut lib = Library::new(index);
        lib.on_clipboard = lib.index.items.first().map(|i| i.id);
        Desk { e: Engine::new(lib, Settings::default()), p: Presses::default(), now: 1_000_000, dir: "/nonexistent-magpie".into(), pasted: vec![], typed: 0, cmd: false, busy: false, late: vec![] }
    }
}

#[test]
fn names_people_would_use_for_files() {
    for (name, want) in [
        ("photo_2025-12-30_18-22-10.jpg", "Telegram photo, 30 Dec 2025, 6:22 PM"),
        ("video_2025-01-02_00-05-59.mp4", "Telegram video, 2 Jan 2025, 12:05 AM"),
        ("telegram-cloud-photo-size-5-6183921_y.jpg", "Telegram photo"),
        ("WhatsApp Image 2025-12-30 at 18.22.10.jpeg", "WhatsApp photo, 30 Dec 2025, 6:22 PM"),
        ("WhatsApp Image 2025-12-30 at 6.22.10 PM (1).jpeg", "WhatsApp photo, 30 Dec 2025, 6:22 PM"),
        ("IMG-20251230-WA0007.jpg", "WhatsApp photo, 30 Dec 2025"),
        ("PTT-20251230-WA0001.opus", "WhatsApp voice message, 30 Dec 2025"),
        ("Screenshot 2025-12-30 at 6.22.10\u{202f}PM.png", "Screenshot, 30 Dec 2025, 6:22 PM"),
        ("Screenshot 2025-12-30 at 12.02.10\u{202f}AM.png", "Screenshot, 30 Dec 2025, 12:02 AM"),
        ("Screenshot_20251230-182210_Chrome.jpg", "Screenshot, 30 Dec 2025, 6:22 PM"),
        ("CleanShot 2025-12-30 at 09.05.10@2x.png", "Screenshot, 30 Dec 2025, 9:05 AM"),
        ("Screen Recording 2025-12-30 at 6.22.10 PM.mov", "Screen recording, 30 Dec 2025, 6:22 PM"),
        ("IMG_20251230_182210.jpg", "Photo, 30 Dec 2025, 6:22 PM"),
        ("FB_IMG_1735560000000.jpg", "Facebook photo"),
        ("received_1234567890123456.jpeg", "Messenger photo"),
        ("3F2504E0-4F89-11D3-9A0C-0305E82C3301.png", "Picture"),
        ("d41d8cd98f00b204e9800998ecf8427e.pdf", "File"),
    ] {
        assert_eq!(names::file(name).as_deref(), Some(want), "{name}");
    }
    // Names someone gave stay as they are.
    for name in ["Invoice 2025-12-30.pdf", "photo_of_mom.jpg", "Report final v2.docx", "IMG_1234.HEIC", "ছবি.png", "screenshot.png", "budget_2026_Q1.xlsx", "Magpie-3.1.0.zip", "README", "a.b", "WhatsApp notes.txt", "é", "Screenshot 2025-99-99 at 1.png", "20251230.csv"] {
        assert_eq!(names::file(name), None, "{name}");
    }
}

#[test]
fn names_people_would_use_for_links() {
    for (u, want) in [
        ("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=4s", "YouTube video"),
        ("https://youtu.be/dQw4w9WgXcQ", "YouTube video"),
        ("https://youtube.com/shorts/abcDEF12345?si=x", "YouTube Short"),
        ("https://www.youtube.com/results?search_query=three+js+rain", "YouTube search: three js rain"),
        ("https://www.google.com/search?q=dhaka%20weather&sca=1", "Google search: dhaka weather"),
        ("https://docs.google.com/spreadsheets/d/1AbC/edit#gid=0", "Google Sheet"),
        ("https://github.com/rust-lang/rust", "rust-lang/rust on GitHub"),
        ("https://github.com/rust-lang/rust/pull/12", "rust-lang/rust, pull request 12"),
        ("https://us02web.zoom.us/j/85123456789?pwd=secret", "Zoom meeting 85123456789"),
        ("https://x.com/someone/status/123456", "Post by @someone on X"),
        ("https://www.facebook.com/share/v/1AbCdEf/", "Facebook video"),
        ("https://www.instagram.com/reel/Cx12/", "Instagram reel"),
        ("https://t.me/somechannel", "@somechannel on Telegram"),
        ("https://www.reddit.com/r/rust/comments/1abc/why_is_it_fast/", "why is it fast (r/rust)"),
    ] {
        assert_eq!(magpie_core::transforms::link_name(u), want, "{u}");
    }
    for (u, want) in [
        ("https://example.com/files/a8F3kQ92LmZx", "files (example.com)"),
        ("https://www.prothomalo.com/bangladesh/some-news-story", "some news story (prothomalo.com)"),
        ("https://example.com/", "example.com"),
        ("http://localhost:3000/", "localhost:3000"),
        ("https://en.wikipedia.org/wiki/Dhaka", "Dhaka (en.wikipedia.org)"),
        ("https://github.com", "github.com"),
        ("", ""),
    ] {
        assert_eq!(magpie_core::transforms::link_name(u), want, "{u}");
    }
    // Odd text must not stop it.
    for u in ["https://", "://", "https://youtube.com", "ঢাকা/ক/খ", "https://zoom.us/j", "https://github.com/a/b/commit/ক", "https://www.google.com/maps/place/", "%%%/%", "https://x.com/?a=%E0%A6"] {
        let _ = magpie_core::transforms::link_name(u);
    }
}
