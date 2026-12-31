use magpie_core::engine::*;
use magpie_core::keys::{self, Act, Chord, Keys, Slot, Verdict};
use magpie_core::library::*;
use magpie_core::model::*;
use magpie_core::settings::*;
use magpie_core::store::*;
use magpie_core::transforms::Action;

/// Plays keys the way a hand would and keeps what came out.
struct Rig {
    e: Engine,
    store: Store,
    dir: std::path::PathBuf,
    now: Ms,
    ids: Vec<ItemId>,
    out: Vec<Fx>,
    /// Keys that reached the front app.
    leaked: Vec<u16>,
    /// What the hand holds down.
    hold: Mods,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Rig {
    fn with(texts: &[&str]) -> Rig {
        let dir = std::env::temp_dir().join(format!("magpie-keys-{}", key_to_hex(&new_key())));
        let (store, i, _) = Store::open(&dir, &new_key()).unwrap();
        let mut lib = Library::new(i);
        let mut ids: Vec<ItemId> = texts.iter().rev().enumerate().map(|(n, t)| lib.add(NewContent::text(*t), &store, n as i64).unwrap().unwrap()).collect();
        ids.reverse();
        lib.on_clipboard = ids.first().copied();
        Rig { e: Engine::new(lib, Settings::default()), store, dir, now: 1_000_000, ids, out: vec![], leaked: vec![], hold: Mods::CMD }
    }
    fn add(&mut self, c: NewContent) -> ItemId {
        let id = self.e.lib.add(c, &self.store, self.now).unwrap().unwrap();
        self.ids.insert(0, id);
        self.e.lib.on_clipboard = Some(id);
        id
    }
    fn take(&mut self, fx: Vec<Fx>) {
        self.out.extend(fx);
    }
    fn wait(&mut self, ms: i64) {
        for _ in 0..(ms / 10) {
            self.now += 10;
            let fx = self.e.tick(self.now);
            self.take(fx);
        }
    }
    fn ev(&mut self, ev: Ev) -> bool {
        let r = self.e.event(ev, self.now);
        if let (Ev::Down { code, .. }, false) = (ev, r.swallow) {
            self.leaked.push(code);
        }
        self.take(r.fx);
        r.swallow
    }
    fn down(&mut self, code: u16) -> bool {
        self.ev(Ev::Down { code, ch: None, mods: self.hold, repeat: false })
    }
    fn up(&mut self, code: u16) -> bool {
        self.ev(Ev::Up { code })
    }
    fn tap(&mut self, code: u16) {
        self.down(code);
        self.wait(50);
        self.up(code);
        self.wait(30);
    }
    /// A key with no modifier, as typed once ⌘ is let go.
    fn plain(&mut self, code: u16, ch: Option<char>) {
        self.ev(Ev::Down { code, ch, mods: Mods::NONE, repeat: false });
        self.wait(20);
        self.up(code);
        self.wait(20);
    }
    fn typed(&mut self, s: &str, mods: Mods) {
        for c in s.chars() {
            self.ev(Ev::Down { code: 200, ch: Some(c), mods, repeat: false });
            self.up(200);
        }
    }
    fn hold(&mut self, code: u16, ms: i64) {
        self.down(code);
        self.wait(ms);
        self.up(code);
        self.wait(30);
    }
    fn cmd(&mut self, on: bool) {
        self.ev(Ev::Flags(if on { self.hold } else { Mods::NONE }));
    }
    fn tidy(&mut self) {
        self.out.clear();
        self.leaked.clear();
    }
    fn native(&self) -> usize {
        self.out.iter().filter(|f| matches!(f, Fx::PasteNative)).count()
    }
    fn pastes(&self) -> Vec<String> {
        self.out
            .iter()
            .filter_map(|f| if let Fx::Paste(p) = f { Some(p.clone()) } else { None })
            .flat_map(|p| p.steps(&|i| full_text(i, &self.store)))
            .map(|s| match s {
                Step::Text(t) => t,
                Step::Item { item, plain } => format!("{}{}", if plain { "plain:" } else { "" }, if item.text.is_empty() { &item.title } else { &item.text }),
                Step::Files(f) => f.join("|"),
                Step::New(c) => c.text.unwrap_or("new".into()),
            })
            .collect()
    }
    fn shown(&self) -> bool {
        self.out.iter().any(|f| matches!(f, Fx::Show))
    }
    fn s(&self) -> &Session {
        self.e.session.as_ref().expect("list is open")
    }
    fn ticket(&self) -> u64 {
        self.out.iter().rev().find_map(|f| if let Fx::Job { ticket, .. } = f { Some(*ticket) } else { None }).expect("a job")
    }
    fn done(&mut self, t: u64, m: Made) {
        let fx = self.e.job_done(t, m, self.now);
        self.take(fx);
    }
}

use key::*;

#[test]
fn a_quick_paste_is_the_ordinary_paste_and_shows_nothing() {
    let mut r = Rig::with(&["a", "b"]);
    r.cmd(true);
    assert!(r.down(V));
    r.wait(60);
    assert!(r.up(V));
    r.cmd(false);
    assert_eq!((r.native(), r.pastes().len(), r.shown()), (1, 0, false));
    assert!(r.e.session.is_none() && !r.e.is_listening());
    // Letting go of ⌘ before V works the same, and V's release is kept from the app that never saw it go down.
    r.tidy();
    r.down(V);
    r.wait(30);
    r.cmd(false);
    assert_eq!(r.native(), 1);
    assert!(r.up(V));
    assert!(!r.e.is_listening());
}

#[test]
fn quick_paste_works_with_an_empty_history_or_an_unsaved_copy() {
    let mut r = Rig::with(&[]);
    r.down(V);
    r.cmd(false);
    assert_eq!(r.native(), 1, "an empty history must not eat the paste");
    let mut r = Rig::with(&["a"]);
    r.e.lib.on_clipboard = None;
    r.e.lib.unsaved = Some("Hidden by the app it came from".into());
    r.down(V);
    r.cmd(false);
    assert_eq!((r.native(), r.pastes().len()), (1, 0), "a password must paste as itself, never the entry below it");
}

#[test]
fn quick_paste_never_guesses() {
    // After a restart we may not know what is on the clipboard. The top entry must not be pasted instead.
    let mut r = Rig::with(&["old top", "b"]);
    r.e.lib.on_clipboard = None;
    r.down(V);
    r.wait(50);
    r.cmd(false);
    assert_eq!((r.native(), r.pastes().len()), (1, 0));
    // Once the list is showing, the highlighted row is what you get.
    r.tidy();
    r.up(V);
    r.down(V);
    r.wait(300);
    r.cmd(false);
    assert_eq!(r.pastes(), ["old top"]);
}

#[test]
fn other_shortcuts_are_left_alone() {
    let mut r = Rig::with(&["a"]);
    for m in [Mods { shift: true, ..Mods::CMD }, Mods { opt: true, ..Mods::CMD }, Mods { ctrl: true, ..Mods::CMD }, Mods::NONE, Mods { ctrl: true, ..Mods::NONE }] {
        assert!(!r.ev(Ev::Down { code: V, ch: Some('v'), mods: m, repeat: false }));
        assert!(!r.up(V));
    }
    for c in 0..130 {
        if c != V {
            assert!(!r.down(c), "key {c}");
            assert!(!r.up(c));
        }
    }
    assert!(r.out.is_empty());
}

#[test]
fn holding_shows_the_list_and_tapping_moves_on() {
    let mut r = Rig::with(&["a", "b", "c"]);
    r.tap(V);
    assert!(!r.shown());
    r.wait(150);
    assert!(r.shown());
    r.tap(V);
    assert_eq!(r.s().sel, 1);
    r.tap(V);
    r.tap(V);
    assert_eq!(r.s().sel, 0, "goes round");
    r.tap(V);
    r.cmd(false);
    assert_eq!(r.pastes(), ["b"]);
    assert_eq!(r.e.lib.on_clipboard, Some(r.ids[1]));
    assert_eq!(r.e.lib.order(0, None)[0], r.ids[1], "what was pasted is first next time");
}

#[test]
fn shift_goes_back_and_arrows_work() {
    let mut r = Rig::with(&["a", "b", "c"]);
    r.tap(V);
    r.ev(Ev::Down { code: V, ch: None, mods: Mods { shift: true, ..Mods::CMD }, repeat: false });
    r.up(V);
    assert_eq!(r.s().sel, 2);
    r.tap(UP);
    assert_eq!(r.s().sel, 1);
    r.tap(DOWN);
    assert_eq!(r.s().sel, 2);
}

#[test]
fn fast_double_tap_with_early_release_pastes_the_second() {
    let mut r = Rig::with(&["a", "b", "c"]);
    r.tap(V);
    r.down(V);
    r.wait(20);
    r.cmd(false);
    r.up(V);
    assert_eq!(r.pastes(), ["b"]);
}

#[test]
fn coming_back_to_the_first_row_pastes_natively() {
    let mut r = Rig::with(&["a", "b"]);
    r.tap(V);
    r.tap(V);
    r.tap(V);
    r.cmd(false);
    assert_eq!((r.native(), r.pastes().len()), (1, 0));
}

#[test]
fn escape_pastes_nothing() {
    let mut r = Rig::with(&["a", "b"]);
    r.tap(V);
    r.tap(V);
    r.tap(ESC);
    r.cmd(false);
    assert_eq!((r.native(), r.pastes().len()), (0, 0));
    assert!(r.leaked.is_empty() && r.e.session.is_none());
    // V still held down after Esc must not start typing v or open the list again by itself.
    r.down(V);
    r.down(ESC);
    assert!(r.ev(Ev::Down { code: V, ch: Some('v'), mods: Mods::CMD, repeat: true }));
    assert!(r.e.session.is_none());
}

#[test]
fn paste_then_another_shortcut_without_letting_go() {
    // ⌘V ⌘S in one hold: paste must land, then the save must reach the app.
    let mut r = Rig::with(&["a", "b"]);
    r.down(V);
    r.wait(40);
    r.up(V);
    r.wait(40);
    r.down(1);
    let i = r.out.iter().position(|f| matches!(f, Fx::PasteNative)).expect("pasted");
    let j = r.out.iter().position(|f| matches!(f, Fx::Replay { code: 1, mods: Mods::CMD })).expect("handed on");
    assert!(i < j);
    // With the list showing, a stray ⌘Q must not quit the app behind it.
    r.tidy();
    r.up(1);
    r.cmd(false);
    r.tap(V);
    r.wait(300);
    assert!(r.down(12));
    assert!(r.leaked.is_empty() && !r.out.iter().any(|f| matches!(f, Fx::Replay { .. })));
    assert!(r.e.session.is_some());
}

#[test]
fn switching_apps_closes_the_list() {
    let mut r = Rig::with(&["a", "b"]);
    r.tap(V);
    r.wait(300);
    assert!(!r.down(TAB), "⌘Tab still switches apps");
    assert!(r.e.session.is_none());
    r.cmd(false);
    assert_eq!(r.native() + r.pastes().len(), 0);
    r.up(TAB);
    r.tidy();
    r.tap(V);
    assert!(!r.down(TAB));
    assert_eq!(r.native(), 1, "a quick paste before ⌘Tab still lands");
}

#[test]
fn looking_at_the_list_for_long_never_pastes_two_things() {
    // Up to 3.0.3, holding the first press for half a second picked the first entry without a word, and
    // slow taps picked more. Letting go then pasted them all.
    let mut r = Rig::with(&["a", "b", "c", "d"]);
    r.hold(V, 4000);
    assert_eq!((r.s().marks.len(), r.s().sel), (0, 0));
    for _ in 0..2 {
        r.hold(V, 900);
    }
    assert_eq!((r.s().marks.len(), r.s().sel), (0, 2));
    r.cmd(false);
    assert_eq!((r.pastes(), r.native()), (vec!["c".to_string()], 0));
    // The same with nothing but a long first press.
    let mut r = Rig::with(&["a", "b"]);
    r.hold(V, 3000);
    r.cmd(false);
    assert_eq!((r.pastes().len(), r.native()), (0, 1));
}

#[test]
fn picking_several_pastes_them_together_and_says_so() {
    let mut r = Rig::with(&["a", "b", "c", "d"]);
    r.tap(V);
    r.tap(V);
    r.tap(V);
    r.tap(M); // picks c, moves to d
    assert_eq!((r.s().marks.clone(), r.s().sel), (vec![r.ids[2]], 3));
    assert_eq!(says(&r), "Let go of ⌘ paste the one you picked");
    r.tap(UP);
    r.tap(UP);
    r.tap(UP);
    r.tap(M); // picks a
    assert_eq!(says(&r), "Let go of ⌘ paste all 2 you picked");
    r.cmd(false);
    assert_eq!(r.pastes(), ["c\na"]);
    assert_eq!(r.e.lib.unsaved.as_deref(), Some("Just pasted: 2 items together"));
}

/// The first hint in the bottom row.
fn says(r: &Rig) -> String {
    match magpie_core::ui::list::bottom(&r.e) {
        Some(magpie_core::ui::list::Bottom::Hints(h)) => format!("{} {}", h[0].key, h[0].what),
        b => format!("{b:?}"),
    }
}

#[test]
fn picking_again_lets_it_go() {
    let mut r = Rig::with(&["a", "b", "c", "d"]);
    r.tap(V);
    r.tap(M);
    r.tap(UP);
    r.tap(M);
    assert!(r.s().marks.is_empty());
}

#[test]
fn holding_can_pick_when_that_is_switched_on() {
    let mut r = Rig::with(&["a", "b", "c", "d"]);
    r.e.cfg.hold_marks = true;
    r.hold(V, 2500);
    assert!(r.s().marks.is_empty(), "never the press that opened the list");
    r.hold(V, 400);
    assert_eq!((r.s().marks.len(), r.s().sel), (0, 1), "an ordinary tap, however slow, only moves on");
    r.hold(V, 700);
    assert_eq!((r.s().marks.len(), r.s().sel), (1, 2));
    r.hold(V, 2500);
    assert_eq!((r.s().marks.len(), r.s().sel), (2, 3), "one hold is one pick");
}

#[test]
fn pasting_plain_this_once() {
    let mut r = Rig::with(&["b"]);
    let rich = NewContent { text: Some("bold".into()), reps: vec![(uti::HTML.into(), b"<b>bold</b>".to_vec())], ..Default::default() };
    let id = r.add(rich);
    r.tap(V);
    r.tap(A);
    assert!(r.e.session.is_none());
    let plain = |r: &Rig| r.out.iter().filter(|f| matches!(f, Fx::Paste(p) if p.plain)).count();
    assert_eq!((plain(&r), r.native()), (1, 0), "even the newest copy, which could have gone in as it is");
    r.cmd(false);
    assert_eq!((plain(&r), r.pastes().len(), r.native()), (1, 1, 0), "letting go must not paste it again");
    // What is on the clipboard now has lost its bold, so picking the entry puts the whole of it back.
    assert_ne!(r.e.lib.on_clipboard, Some(id));
    assert!(!r.e.cfg.plain_only);
    let mut r = Rig::with(&["b"]);
    r.add(NewContent { reps: vec![(uti::PNG.into(), vec![1])], ..Default::default() });
    r.tap(V);
    r.tap(A);
    assert!(r.s().notice.as_ref().unwrap().contains("Only text"));
}

#[test]
fn every_key_can_be_looked_up_in_the_list() {
    use magpie_core::ui::list::{pane, Pane};
    let mut r = Rig::with(&["a", "b"]);
    r.tap(V);
    r.tap(SLASH);
    let words = |r: &Rig| match pane(&r.e, r.now) {
        Some(Pane::Entry { page, .. }) => page.words(),
        _ => String::new(),
    };
    for a in Act::ALL {
        assert!(words(&r).lines().any(|l| l.trim_start().starts_with(&keys::name(r.e.cfg.keys.code(a)))), "{a:?}");
    }
    r.tap(ESC);
    assert!(r.e.session.is_some() && !words(&r).contains("pick several"), "Esc only leaves the page of keys");
    r.tap(SLASH);
    r.tap(V);
    assert_eq!((r.s().help, r.s().sel), (false, 1), "any other key does its own work");
    for on in [true, false] {
        let now = r.now;
        r.e.click(Click::Key(Act::Keys), now);
        assert_eq!(r.s().help, on, "a click shows them, and another puts them away");
    }
    r.cmd(false);
    assert_eq!(r.pastes(), ["b"]);
}

#[test]
fn picked_from_the_menu() {
    let mut r = Rig::with(&["a", "b"]);
    let (ids, now) = (r.ids.clone(), r.now);
    let fx = r.e.paste_one(ids[1], now);
    r.take(fx);
    assert_eq!((r.pastes(), r.native()), (vec!["b".to_string()], 0));
    r.out.clear();
    let fx = r.e.paste_one(ids[1], now);
    r.take(fx);
    assert_eq!((r.pastes().len(), r.native()), (0, 1), "it is on the clipboard already");
}

#[test]
fn typing_it_out() {
    let mut r = Rig::with(&["pa ss", "b"]);
    r.tap(V);
    r.tap(X);
    let n = match &r.s().mode { Mode::Actions(a) => a.list.iter().position(|x| *x == Action::TypeOut).unwrap(), _ => panic!() };
    while matches!(&r.s().mode, Mode::Actions(a) if a.sel != n) {
        r.tap(X);
    }
    r.cmd(false);
    assert!(r.pastes().is_empty() && r.native() == 0);
    assert_eq!(r.out.iter().filter(|f| matches!(f, Fx::Type(t) if t == "pa ss")).count(), 1);
}

#[test]
fn words_read_from_a_picture_are_found() {
    let mut r = Rig::with(&["b"]);
    let id = r.add(NewContent { reps: vec![(uti::PNG.into(), vec![1])], ..Default::default() });
    assert!(search_ids(&r, "invoice").is_empty());
    assert!(!r.e.picture_read(id, "Invoice 42").is_empty());
    assert_eq!(search_ids(&r, "invoice"), [id]);
    assert!(r.e.picture_read(id, "something else").is_empty(), "read once is enough");
}

#[test]
fn joiner_choice() {
    for (j, want) in [(Joiner::Space, "a b"), (Joiner::Nothing, "ab"), (Joiner::NewLine, "a\nb")] {
        let mut r = Rig::with(&["a", "b"]);
        r.e.cfg.joiner = j;
        r.tap(V);
        r.tap(M);
        r.tap(M);
        r.cmd(false);
        assert_eq!(r.pastes(), [want]);
    }
}

#[test]
fn mixed_marks_paste_one_after_another() {
    let mut r = Rig::with(&["a"]);
    r.add(NewContent { reps: vec![(uti::PNG.into(), vec![1])], ..Default::default() });
    r.tap(V);
    r.tap(M);
    r.tap(M);
    r.cmd(false);
    assert_eq!(r.pastes().len(), 2);
    let mut r = Rig::with(&[]);
    r.add(NewContent { files: vec!["/a".into()], ..Default::default() });
    r.add(NewContent { files: vec!["/b".into(), "/c".into()], ..Default::default() });
    r.tap(V);
    r.tap(M);
    r.tap(M);
    r.cmd(false);
    assert_eq!(r.pastes(), ["/b|/c|/a"], "the pick on the last row counts too");
}

#[test]
fn grouping_then_pasting_and_splitting() {
    let mut r = Rig::with(&["a", "b", "c"]);
    r.tap(V);
    r.tap(M);
    r.tap(M);
    r.tap(G);
    assert_eq!((r.e.lib.len(), r.s().sel, r.s().marks.len()), (2, 0, 0));
    r.cmd(false);
    assert_eq!(r.pastes(), ["a\nb"]);
    r.tidy();
    // X on a group offers splitting; it changes the list and pastes nothing.
    r.tap(V);
    while r.e.current().and_then(|i| r.e.lib.get(i)).map(|i| i.kind) != Some(Kind::Group) {
        r.tap(V);
    }
    r.tap(X);
    let n = match &r.s().mode { Mode::Actions(a) => a.list.iter().position(|x| *x == Action::Ungroup).unwrap(), _ => panic!() };
    r.tap([18, 19, 20, 21, 23, 22][n]);
    r.cmd(false);
    assert_eq!((r.pastes().len(), r.e.lib.len()), (0, 3));
    assert!(r.s().latched);
}

#[test]
fn group_needs_two() {
    let mut r = Rig::with(&["a", "b"]);
    r.tap(V);
    r.tap(G);
    assert!(r.s().notice.as_ref().unwrap().contains("two or more"));
}

#[test]
fn preview_and_floating() {
    let mut r = Rig::with(&["a", "b", "c"]);
    r.tap(V);
    r.tap(V);
    r.tap(SPACE);
    assert!(r.s().preview);
    r.wait(600);
    r.tap(V);
    assert!(r.s().preview, "stays open while you move on");
    r.tap(SPACE);
    assert!(!r.s().preview);
    r.wait(600);
    r.tidy();
    r.tap(SPACE);
    r.tap(SPACE);
    assert!(r.out.iter().any(|f| matches!(f, Fx::Float(id) if *id == r.ids[2])));
    assert!(r.e.session.is_none());
    r.cmd(false);
    assert_eq!(r.pastes().len() + r.native(), 0, "keeping a reference must not also paste it");
}

#[test]
fn pin_file_and_collections() {
    let mut r = Rig::with(&["a", "b", "c"]);
    r.tap(V);
    r.tap(V);
    r.tap(V);
    r.tap(P);
    assert_eq!(r.s().sel, 1, "c moved up under the current copy and stays highlighted");
    assert_eq!(r.e.current(), Some(r.ids[2]));
    r.tap(C);
    assert!(matches!(r.s().mode, Mode::Filing));
    r.tap(19); // 2 = Work
    assert_eq!(r.s().notice.as_deref(), Some("Filed in Work"));
    r.tap(19);
    assert_eq!((r.s().collection, r.s().rows.len()), (1, 1));
    r.tap(21); // 4: not there
    assert!(r.s().notice.as_ref().unwrap().contains("no collection 4"));
    r.cmd(false);
    assert_eq!(r.pastes(), ["c"]);
}

#[test]
fn delete_and_bring_back() {
    let mut r = Rig::with(&["a", "b", "c"]);
    r.tap(V);
    r.tap(V);
    r.tap(DELETE);
    assert_eq!((r.e.lib.len(), r.s().sel, r.e.current()), (2, 1, Some(r.ids[2])));
    assert!(!r.out.iter().any(|f| matches!(f, Fx::ClearClipboard)));
    for _ in 0..20 {
        r.ev(Ev::Down { code: DELETE, ch: None, mods: Mods::CMD, repeat: true });
    }
    assert_eq!(r.e.lib.len(), 2, "holding Delete does not run away");
    r.tap(Z);
    assert_eq!((r.e.lib.len(), r.e.current()), (3, Some(r.ids[1])));
    r.tap(UP);
    r.tap(DELETE);
    assert!(r.out.iter().any(|f| matches!(f, Fx::ClearClipboard)), "deleting what is on the clipboard clears that too");
    r.tap(ESC);
    assert_eq!(r.e.lib.undo_remove(), None);
}

#[test]
fn search_with_command_held_pastes_on_release() {
    let mut r = Rig::with(&["apple", "banana", "avocado"]);
    r.tap(V);
    r.tap(F);
    r.typed("van", Mods::CMD);
    assert_eq!(r.s().rows.len(), 0);
    for _ in 0..3 { r.tap(DELETE); }
    r.typed("avo", Mods::CMD);
    r.cmd(false);
    assert_eq!(r.pastes(), ["avocado"]);
}

#[test]
fn search_hands_free() {
    let mut r = Rig::with(&["apple", "banana v", "avocado pie"]);
    r.tap(V);
    r.tap(F);
    r.cmd(false);
    assert!(r.s().latched, "letting go to type keeps the list open");
    r.typed("a v", Mods::NONE);
    assert_eq!(r.s().query, "a v");
    r.plain(DOWN, None);
    r.plain(RETURN, None);
    assert_eq!(r.pastes().len(), 1);
    assert!(r.e.session.is_none() && r.leaked.is_empty());
}

#[test]
fn search_then_command() {
    let mut r = Rig::with(&["apple", "banana", "cherry"]);
    r.tap(V);
    r.tap(F);
    r.cmd(false);
    r.typed("ban", Mods::NONE);
    r.cmd(true);
    r.tap(P);
    r.cmd(false);
    assert!(r.e.lib.get(r.ids[1]).unwrap().pinned);
    assert!(r.s().latched && r.s().query == "ban");
    r.plain(ESC, None);
    assert!(r.s().query.is_empty());
    r.plain(ESC, None);
    assert!(r.e.session.is_none());
}

#[test]
fn change_then_paste() {
    let mut r = Rig::with(&["x", "hello world"]);
    r.tap(V);
    r.tap(V);
    r.tap(X);
    r.tap(X); // UPPERCASE
    match &r.s().mode {
        Mode::Actions(a) => {
            assert_eq!(a.list[a.sel], Action::Upper);
            assert!(matches!(&a.results[&Action::Upper], Res::Text(t) if t == "HELLO WORLD"));
        }
        _ => panic!(),
    }
    r.cmd(false);
    assert_eq!(r.pastes(), ["HELLO WORLD"]);
    assert!(r.out.iter().any(|f| matches!(f, Fx::Paste(p) if p.keep)));
}

#[test]
fn text_from_a_picture_waits_and_is_remembered() {
    let mut r = Rig::with(&["x"]);
    let img = r.add(NewContent { reps: vec![(uti::PNG.into(), vec![1])], ..Default::default() });
    r.tap(V);
    r.tap(X);
    let t = r.ticket();
    r.cmd(false);
    assert!(r.out.iter().any(|f| matches!(f, Fx::Busy(Some(_)))) && r.pastes().is_empty());
    r.done(t + 50, Made::Text("someone else's".into()));
    assert!(r.pastes().is_empty());
    r.done(t, Made::Text("Total: $5".into()));
    assert_eq!(r.pastes(), ["Total: $5"]);
    assert_eq!(r.e.lib.get(img).unwrap().found_text.as_deref(), Some("Total: $5"));
    // Second time there is nothing to wait for.
    r.tidy();
    r.tap(V);
    while r.e.current() != Some(img) { r.tap(V); }
    r.tap(X);
    r.cmd(false);
    assert_eq!(r.pastes(), ["Total: $5"]);
    // A slow answer after a new paste began must not barge in.
    let mut r = Rig::with(&["x"]);
    r.add(NewContent { reps: vec![(uti::PNG.into(), vec![1])], ..Default::default() });
    r.tap(V);
    r.tap(X);
    let t = r.ticket();
    r.cmd(false);
    r.tap(V);
    r.tap(ESC);
    r.done(t, Made::Text("late".into()));
    assert!(r.pastes().is_empty());
}

#[test]
fn picking_one_field() {
    let mut r = Rig::with(&["x", "Total: $1,200\nEmail: a@b.co"]);
    r.tap(V);
    r.tap(V);
    r.tap(D);
    r.tap(D);
    r.cmd(false);
    assert_eq!(r.pastes(), ["a@b.co"]);
    let mut r = Rig::with(&["nothing much here"]);
    r.tap(V);
    r.tap(D);
    r.cmd(false);
    assert_eq!(r.pastes().len() + r.native(), 0, "no field, no surprise paste");
}

#[test]
fn choosing_pdf_pages() {
    let mut r = Rig::with(&["x"]);
    r.add(NewContent { reps: vec![(uti::PDF.into(), vec![1])], pages: Some(6), ..Default::default() });
    r.tap(V);
    r.tap(X);
    r.tap(X);
    r.cmd(false);
    assert!(matches!(&r.s().mode, Mode::Pages(p) if p.count == Some(6)));
    r.plain(RETURN, None);
    assert!(r.s().notice.as_ref().unwrap().contains("1 to 6"));
    r.plain(19, Some('2'));
    r.plain(27, Some('-'));
    r.plain(21, Some('4'));
    r.plain(RETURN, None);
    let job = r.out.iter().rev().find_map(|f| if let Fx::Job { job: Job::Pages { pages, .. }, .. } = f { Some(pages.clone()) } else { None });
    assert_eq!(job, Some(vec![2, 3, 4]));
    let t = r.ticket();
    r.done(t, Made::Things(vec![NewContent { reps: vec![(uti::PDF.into(), vec![2])], ..Default::default() }]));
    assert_eq!(r.pastes(), ["new"]);
}

#[test]
fn one_by_one_into_separate_places() {
    let mut r = Rig::with(&["name", "street", "city", "other"]);
    r.tap(V);
    r.tap(M);
    r.tap(M);
    r.tap(M);
    r.tap(R);
    r.cmd(false);
    assert!(r.pastes().is_empty() && r.native() == 0);
    assert_eq!(r.e.queue.as_ref().unwrap().items.len(), 3);
    assert!(!r.ev(Ev::Down { code: 0, ch: Some('a'), mods: Mods::NONE, repeat: false }), "typing goes on as usual");
    let now = r.now;
    let fx = r.e.double_click(now);
    r.take(fx);
    r.cmd(true);
    r.tap(V);
    r.cmd(false);
    assert_eq!(r.pastes(), ["name", "street"]);
    assert!(r.e.session.is_none());
    r.tap(V);
    assert_eq!(r.pastes(), ["name", "street", "city"]);
    assert!(r.e.queue.is_none());
    r.cmd(false);
    r.tidy();
    r.tap(V);
    r.cmd(false);
    assert_eq!(r.native(), 1, "⌘V is ordinary again");
}

#[test]
fn stopping_one_by_one() {
    let mut r = Rig::with(&["a", "b"]);
    r.tap(V);
    r.tap(M);
    r.tap(M);
    r.tap(R);
    r.cmd(false);
    r.plain(ESC, None);
    assert!(r.e.queue.is_none() && r.leaked.is_empty());
    r.plain(ESC, None);
    assert_eq!(r.leaked, [ESC], "the next Esc is the app's again");
}

#[test]
fn opened_from_the_menu_bar() {
    let mut r = Rig::with(&["a", "b", "c"]);
    let now = r.now;
    let fx = r.e.open_latched(now);
    r.take(fx);
    assert!(r.shown());
    r.plain(DOWN, None);
    r.plain(V, Some('v'));
    r.plain(RETURN, None);
    assert_eq!(r.pastes(), ["c"]);
    let fx = r.e.open_latched(now);
    r.take(fx);
    r.cmd(true);
    r.cmd(false);
    assert!(r.e.session.is_some(), "⌘ on its own does nothing here");
    let fx = r.e.click(Click::Row(1), now);
    r.take(fx);
    assert_eq!(r.pastes().len(), 2);
    let fx = r.e.open_latched(now);
    r.take(fx);
    r.e.click_outside();
    assert!(r.e.session.is_none());
}

#[test]
fn a_new_copy_while_open_does_not_move_your_place() {
    let mut r = Rig::with(&["a", "b", "c"]);
    r.tap(V);
    r.tap(V);
    let id = r.add(NewContent::text("new"));
    r.e.lib.on_clipboard = Some(id);
    r.e.refresh();
    assert_eq!(r.e.current(), Some(r.ids[2]));
    r.cmd(false);
    assert_eq!(r.pastes(), ["b"]);
    // Not moved yet: follow the newest copy.
    r.tap(V);
    let id = r.add(NewContent::text("newer"));
    r.e.lib.on_clipboard = Some(id);
    r.e.refresh();
    assert_eq!(r.e.current(), Some(id));
}

#[test]
fn plain_text_only() {
    let mut r = Rig::with(&["a", "b"]);
    r.e.cfg.plain_only = true;
    r.tap(V);
    r.cmd(false);
    assert_eq!(r.pastes(), ["plain:a"]);
}

#[test]
fn a_list_left_open_closes_itself() {
    let mut r = Rig::with(&["a"]);
    let now = r.now;
    r.e.open_latched(now);
    r.wait(91_000);
    assert!(r.e.session.is_none());
}

/// Hammers it with random keys and checks what must always hold.
#[test]
fn random_keys_never_break_it() {
    let mut seed = 0x2545F4914F6CDD1Du64;
    let mut rnd = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let codes = [V, V, V, V, C, D, F, G, P, R, X, Z, T, N, O, SPACE, SPACE, RETURN, TAB, ESC, DELETE, LEFT, RIGHT, UP, DOWN, 18, 19, 20, 21, 29, 0, 1, 12, 13, 27, 200];
    for round in 0..400 {
        let mut r = Rig::with(&["Total: $5 on 2026-01-02", "https://a.b/c?utm_source=1", "{\"a\":1}", "#fff", "two\nlines", "me@x.co"]);
        r.add(NewContent { reps: vec![(uti::PNG.into(), vec![1])], ..Default::default() });
        r.add(NewContent { reps: vec![(uti::PDF.into(), vec![2])], pages: Some(3), ..Default::default() });
        r.add(NewContent { files: vec!["/a/b.png".into()], ..Default::default() });
        // Half the rounds use keys someone might have chosen.
        let mut k = Keys::default();
        if round % 2 == 1 {
            let m = |n: u64| Mods { cmd: n & 1 != 0, opt: n & 2 != 0, ctrl: n & 4 != 0, shift: n & 8 != 0 };
            for _ in 0..rnd(6) {
                let slot = [Slot::Main, Slot::Open, Slot::Act(Act::ALL[rnd(13) as usize])][rnd(3) as usize];
                k.set(slot, Chord { mods: m(rnd(16)), code: codes[rnd(codes.len() as u64) as usize] }, &[]);
            }
            assert_eq!(k.clone().repaired(), k, "a chosen set of keys is always a sound one");
        }
        let hold = k.main.mods;
        let codes: Vec<u16> = codes.iter().copied().chain([k.main.code; 4]).collect();
        r.e.cfg.keys = k;
        r.hold = hold;
        let mut cmd = false;
        let mut held: Vec<u16> = vec![];
        let mut swallowed: std::collections::HashMap<u16, bool> = Default::default();
        for _ in 0..200 {
            match rnd(10) {
                0 | 1 => {
                    cmd = !cmd;
                    r.cmd(cmd);
                    if !cmd {
                        assert!(r.e.session.as_ref().map_or(true, |s| s.latched), "round {round}: list stuck open with ⌘ up");
                    }
                }
                2 => r.wait(10 * (1 + rnd(60)) as i64),
                3 if r.out.iter().any(|f| matches!(f, Fx::Job { .. })) => {
                    let t = r.ticket();
                    let m = match rnd(3) { 0 => Made::Text("found: 12:30".into()), 1 => Made::Failed("no".into()), _ => Made::Things(vec![NewContent::text("t")]) };
                    r.done(t, m);
                }
                4 if !held.is_empty() => {
                    let c = held.remove(rnd(held.len() as u64) as usize);
                    let was = swallowed.remove(&c).unwrap();
                    assert_eq!(r.up(c), was, "round {round}: key {c} went down and up in different places");
                }
                5 => {
                    let fx = r.e.click([Click::Row(rnd(12) as usize), Click::Sub(rnd(12) as usize), Click::Collection(rnd(5) as u8), Click::Search, Click::Kind(Some(Shelf::ALL[rnd(11) as usize])), Click::Key(Act::ALL[rnd(13) as usize])][rnd(6) as usize], r.now);
                    r.take(fx);
                }
                _ => {
                    let c = codes[rnd(codes.len() as u64) as usize];
                    let repeat = held.contains(&c);
                    let ch = [Some('a'), Some('1'), None, Some('-')][rnd(4) as usize];
                    let sw = r.ev(Ev::Down { code: c, ch, mods: Mods { cmd: cmd && hold.cmd, shift: (cmd && hold.shift) || rnd(6) == 0, opt: (cmd && hold.opt) || rnd(20) == 0, ctrl: cmd && hold.ctrl }, repeat });
                    if !repeat {
                        held.push(c);
                    }
                    swallowed.insert(c, sw);
                }
            }
            if let Some(s) = &r.e.session {
                assert!(s.rows.is_empty() || s.sel < s.rows.len());
            }
            let n = r.out.iter().filter(|f| matches!(f, Fx::Show)).count() as i32 - r.out.iter().filter(|f| matches!(f, Fx::Hide)).count() as i32;
            assert!(n <= 1);
            if r.e.session.is_none() {
                assert!(n <= 0, "round {round}: list left on screen");
            }
            r.pastes();
            draw(&r.e, r.now);
        }
    }
}

/// The list must have something sensible to show in any state. Works out the first 9 rows, as a screen does.
fn draw(e: &Engine, now: Ms) {
    use magpie_core::ui::list::*;
    let Some(s) = &e.session else {
        assert!(top(e).is_none() && pane(e, now).is_none() && bottom(e).is_none());
        return;
    };
    let t = top(e).unwrap();
    assert!(t.kind < t.kinds.len() && t.kinds[t.kind].kind == s.kind);
    assert!(t.collections.is_empty() || t.collection < t.collections.len());
    assert_eq!(nothing(e).is_some(), s.rows.is_empty());
    for i in s.sel.saturating_sub(4)..(s.sel + 5).min(s.rows.len()) {
        let l = row(e, i, now).unwrap();
        assert!(!l.title.is_empty() && !l.say().is_empty());
        let units = l.title.encode_utf16().count();
        assert!(l.found.iter().all(|(a, n)| a + n <= units));
    }
    assert!(row(e, s.rows.len(), now).is_none());
    match pane(e, now).unwrap() {
        Pane::Empty => assert!(s.rows.is_empty()),
        Pane::Entry { .. } => {}
        Pane::Pick { list, sel, .. } => assert!(sel < list.len()),
    }
    if let Bottom::Hints(h) = bottom(e).unwrap() {
        assert!(!h.is_empty() && h.iter().all(|h| !h.key.is_empty() && !h.what.is_empty()));
    }
    if let Some(q) = &e.queue {
        assert!(queue(q, "⌘V").is_some());
    }
}

#[test]
fn stays_quick_with_a_full_history() {
    let mut r = Rig::with(&[]);
    for n in 0..2000 {
        r.add(NewContent::text(format!("entry number {n} {}", "lorem ipsum dolor sit amet ".repeat(30))));
    }
    let slowest = |r: &mut Rig, f: &mut dyn FnMut(&mut Rig)| {
        let t = std::time::Instant::now();
        f(r);
        t.elapsed()
    };
    let a = slowest(&mut r, &mut |r| { r.down(V); });
    r.up(V);
    let b = slowest(&mut r, &mut |r| { r.down(V); r.up(V); });
    r.tap(F);
    let c = slowest(&mut r, &mut |r| r.typed("7", Mods::CMD));
    let d = slowest(&mut r, &mut |r| draw(&r.e, r.now));
    println!("open {a:?}, move {b:?}, search {c:?}, draw {d:?}");
    // Unoptimised build on a small machine; the real one is many times faster.
    assert!(a.as_millis() < 300 && b.as_millis() < 100 && c.as_millis() < 1500 && d.as_millis() < 100, "{a:?} {b:?} {c:?} {d:?}");
}

// ---- keys of your own ----------------------------------------------------------------------------------------

const OPT: Mods = Mods { opt: true, ..Mods::NONE };

fn chord(mods: Mods, code: u16) -> Chord {
    Chord { mods, code }
}

#[test]
fn another_trigger_does_everything_the_usual_one_does() {
    let mut r = Rig::with(&["a", "b", "c"]);
    assert!(matches!(r.e.cfg.keys.set(Slot::Main, chord(OPT, 12), &[]), Verdict::Careful(_)));
    // ⌘V is now nobody's business but the app's in front.
    assert!(!r.down(V) && !r.up(V));
    assert_eq!(r.leaked, [V]);
    assert!(r.e.session.is_none() && r.out.is_empty());
    r.tidy();
    r.hold = OPT;
    r.cmd(true);
    r.tap(12);
    r.wait(200);
    assert!(r.shown());
    r.tap(12);
    assert_eq!(r.s().sel, 1);
    r.tap(V);
    assert_eq!(r.s().sel, 1, "V does nothing now");
    r.cmd(false);
    assert_eq!(r.pastes(), ["b"]);
    // A quick press still pastes the newest copy.
    r.tidy();
    r.cmd(true);
    r.tap(12);
    r.cmd(false);
    assert_eq!((r.native(), r.pastes().len()), (1, 0));
}

#[test]
fn a_trigger_of_two_held_keys_ends_when_either_goes_up() {
    let mut r = Rig::with(&["a", "b"]);
    let m = Mods { cmd: true, shift: true, ..Mods::NONE };
    assert_eq!(r.e.cfg.keys.set(Slot::Main, chord(m, V), &[]), Verdict::Fine);
    assert!(!r.down(V), "plain ⌘V is left alone");
    r.up(V);
    r.tidy();
    r.hold = m;
    r.cmd(true);
    r.tap(V);
    r.wait(200);
    r.tap(V);
    assert_eq!(r.s().sel, 1, "⇧ is part of the trigger, so it does not mean back");
    r.ev(Ev::Flags(Mods::CMD));
    assert_eq!(r.pastes(), ["b"]);
}

#[test]
fn action_keys_move_and_the_hints_follow() {
    let mut r = Rig::with(&["a", "b"]);
    // S for Pin; then F for Pin, which Find gives up in exchange.
    assert_eq!(r.e.cfg.keys.set(Slot::Act(Act::Pin), chord(Mods::NONE, 1), &[]), Verdict::Fine);
    let v = r.e.cfg.keys.set(Slot::Act(Act::Pin), chord(Mods::NONE, F), &[]);
    assert_eq!(v, Verdict::Careful("They changed places: Find is now S.".into()));
    assert_eq!((r.e.cfg.keys.code(Act::Pin), r.e.cfg.keys.code(Act::Find)), (F, 1));
    r.cmd(true);
    r.tap(V);
    r.wait(200);
    r.tap(F);
    assert!(r.e.lib.get(r.ids[0]).unwrap().pinned);
    r.tap(P);
    assert!(r.e.lib.get(r.ids[0]).unwrap().pinned, "P has no job any more");
    r.e.session.as_mut().unwrap().notice = None;
    use magpie_core::ui::list::*;
    assert_eq!(top(&r.e).unwrap().head, Head::Rest("Press S to search".into()));
    let Some(Bottom::Hints(h)) = bottom(&r.e) else { panic!("no hints") };
    assert!(h.iter().any(|h| h.what == "unpin" && h.key == "F" && h.act == Some(Act::Pin)), "{h:?}");
    r.tap(1);
    assert!(matches!(r.s().mode, Mode::Search));
}

#[test]
fn no_choice_of_keys_can_lock_you_out() {
    let mut k = Keys::default();
    let no = |v: Verdict| matches!(v, Verdict::No(_));
    // Copy and Cut must live, ordinary typing must live, and moving keys stay.
    assert!(no(k.set(Slot::Main, chord(Mods::CMD, C), &[])));
    assert!(no(k.set(Slot::Main, chord(Mods::CMD, X), &[])));
    assert!(no(k.set(Slot::Main, chord(Mods::NONE, V), &[])));
    assert!(no(k.set(Slot::Main, chord(Mods { shift: true, ..Mods::NONE }, V), &[])));
    for c in [RETURN, ESC, TAB, UP, LEFT, 18, 55, DELETE] {
        assert!(no(k.set(Slot::Main, chord(Mods::CMD, c), &[])), "{c}");
    }
    for c in [RETURN, ESC, TAB, UP, 18, 55, V] {
        assert!(no(k.set(Slot::Act(Act::Pin), chord(Mods::NONE, c), &[])), "{c}");
    }
    // The two ways in can't be the same, and the second can't take ⌘V.
    let usual = Keys::default();
    assert!(no(k.set(Slot::Main, usual.open.unwrap(), &[])));
    assert!(no(k.set(Slot::Open, usual.main, &[])));
    k.set(Slot::Main, chord(OPT, V), &[]);
    assert!(no(k.set(Slot::Open, chord(Mods::CMD, V), &[])));
    assert_eq!(k.open, usual.open);
    // Taking a key that is busy: ⌥Space as the trigger hands Look the old one.
    let mut k = Keys::default();
    let v = k.set(Slot::Main, chord(OPT, SPACE), &[]);
    assert_eq!(v, Verdict::Careful("They changed places: Look is now V.".into()));
    assert_eq!(k.code(Act::Look), V);
    // Warnings about what else uses it.
    assert!(matches!(k.check(Slot::Main, chord(Mods::CMD, SPACE), &[]), Verdict::Careful(m) if m.contains("Spotlight")));
    assert!(matches!(k.check(Slot::Main, chord(Mods::CMD, 1), &[]), Verdict::Careful(m) if m.contains("Save")));
    let c = chord(Mods { ctrl: true, opt: true, ..Mods::NONE }, 11);
    assert_eq!(k.check(Slot::Main, c, &[]), Verdict::Fine);
    assert!(matches!(k.check(Slot::Main, c, &[c]), Verdict::Careful(m) if m.contains("macOS already uses ⌃⌥B")));
}

#[test]
fn a_damaged_choice_of_keys_goes_back_to_the_usual() {
    let load = |t: &str| Settings::load(t).keys;
    assert_eq!(load(r#"{"keys": 5}"#), Keys::default());
    assert_eq!(load(r#"{"keys": {"main": {"mods": {}, "code": 9}}}"#), Keys::default());
    // Two actions on one key.
    assert_eq!(load(r#"{"keys": {"acts": {"Pin": 3, "Find": 3}}}"#), Keys::default());
    // An older or shorter list is filled up, and the rest of the settings are kept.
    let s = Settings::load(r#"{"max_days": 7, "keys": {"acts": {"Pin": 1}}, "look": "Sepia"}"#);
    assert_eq!((s.keys.code(Act::Pin), s.keys.code(Act::Find), s.max_days, s.look), (1, F, 7, Look::System));
    let mut k = Keys::default();
    k.set(Slot::Main, chord(OPT, 12), &[]);
    k.set(Slot::Act(Act::Note), chord(Mods::NONE, 46), &[]);
    k.open = None;
    let s = Settings { keys: k, ..Default::default() };
    assert_eq!(Settings::load(&s.save()), s);
    assert_eq!(keys::name(12), "Q");
    assert_eq!(chord(Mods { cmd: true, ctrl: true, ..Mods::NONE }, V).text(), "⌃⌘V");
}

// ---- kinds ------------------------------------------------------------------------------------------------------

#[test]
fn kinds_sort_themselves_and_empty_ones_stay_away() {
    let mut r = Rig::with(&["words here", "https://a.com/x", "more words", "#ff0000"]);
    r.add(NewContent { reps: vec![(uti::PNG.into(), vec![1])], ..Default::default() });
    r.cmd(true);
    r.tap(V);
    r.wait(200);
    assert_eq!(r.s().shelves, [(Shelf::Text, 2), (Shelf::Links, 1), (Shelf::Images, 1), (Shelf::Colors, 1)]);
    assert_eq!((r.s().kind, r.s().total), (None, 5));
    r.tap(T);
    assert_eq!((r.s().kind, r.s().rows.len(), r.s().sel), (Some(Shelf::Text), 2, 0));
    r.tap(RIGHT);
    assert_eq!(r.s().kind, Some(Shelf::Links));
    r.ev(Ev::Down { code: T, ch: None, mods: Mods { cmd: true, shift: true, ..Mods::NONE }, repeat: false });
    r.up(T);
    assert_eq!(r.s().kind, Some(Shelf::Text));
    r.tap(LEFT);
    r.tap(LEFT);
    assert_eq!(r.s().kind, Some(Shelf::Colors), "going back from everything comes round to the last");
    r.cmd(false);
    assert_eq!(r.pastes(), ["#ff0000"]);
    // It always opens on everything, so a quick paste is never a surprise.
    r.cmd(true);
    r.tap(V);
    r.wait(200);
    assert_eq!(r.s().kind, None);
}

#[test]
fn kinds_work_with_search_collections_and_deleting() {
    let mut r = Rig::with(&["red words", "https://red.com/x", "blue words", "https://blue.com/x"]);
    r.e.lib.toggle_filed(r.ids[1], 1);
    r.cmd(true);
    r.tap(V);
    r.wait(200);
    r.tap(F);
    r.typed("red", Mods::CMD);
    assert_eq!(r.s().shelves, [(Shelf::Text, 1), (Shelf::Links, 1)]);
    r.tap(RIGHT);
    r.tap(RIGHT);
    assert_eq!((r.s().kind, r.e.current()), (Some(Shelf::Links), Some(r.ids[1])));
    assert_eq!(r.s().query, "red", "arrows are not typed");
    r.tap(ESC);
    r.tap(19);
    assert_eq!((r.s().collection, r.s().rows.len()), (1, 1), "a collection and a kind can be used together");
    r.tap(DELETE);
    assert_eq!((r.s().kind, r.s().rows.len()), (None, 0), "the last of a kind is gone, so its shelf is too");
    r.tap(Z);
    assert_eq!(r.s().rows.len(), 1);
}

// ---- notes and opening ----------------------------------------------------------------------------------------------

#[test]
fn a_note_is_kept_shown_and_found() {
    let mut r = Rig::with(&["a1b2c3", "other"]);
    r.cmd(true);
    r.tap(V);
    r.wait(200);
    r.tap(N);
    r.cmd(false);
    assert!(r.pastes().is_empty() && r.s().latched, "letting go to type must not paste");
    r.typed("wifi  at home", Mods::NONE);
    r.plain(DELETE, None);
    r.plain(200, Some('e'));
    r.plain(RETURN, None);
    assert!(r.pastes().is_empty());
    assert_eq!(r.e.lib.get(r.ids[0]).unwrap().note, "wifi at home");
    r.plain(ESC, None);
    let hit = |r: &Rig, q: &str| search_ids(r, q);
    assert_eq!(hit(&r, "wifi"), [r.ids[0]]);
    // Esc leaves it as it was; an empty note takes it away.
    for (typed, end, want) in [("x", ESC, "wifi at home"), ("", RETURN, "")] {
        r.cmd(true);
        r.tap(V);
        r.wait(200);
        r.tap(N);
        r.cmd(false);
        if typed.is_empty() {
            for _ in 0..20 { r.plain(DELETE, None); }
        }
        r.typed(typed, Mods::NONE);
        r.plain(end, None);
        assert_eq!(r.e.lib.get(r.ids[0]).unwrap().note, want);
        r.plain(ESC, None);
    }
}

fn search_ids(r: &Rig, q: &str) -> Vec<ItemId> {
    magpie_core::search::search(&r.e.lib.ordered(0), q).iter().map(|i| i.id).collect()
}

#[test]
fn opening_links_and_files_only() {
    let mut r = Rig::with(&["https://a.com", "words"]);
    let go = |r: &mut Rig, steps: usize| {
        r.tidy();
        r.cmd(true);
        r.tap(V);
        r.wait(200);
        for _ in 0..steps { r.tap(V); }
        r.tap(O);
    };
    go(&mut r, 0);
    assert!(r.out.iter().any(|f| matches!(f, Fx::Open(i) if *i == r.ids[0])) && r.e.session.is_none());
    r.cmd(false);
    assert!(r.pastes().is_empty() && r.native() == 0, "opening is not pasting");
    go(&mut r, 1);
    assert!(!r.out.iter().any(|f| matches!(f, Fx::Open(_))) && r.e.session.is_some());
}

#[test]
fn looking_ahead_changes_nothing_and_rows_stand_without_an_open_list() {
    use magpie_core::ui::list;
    let mut r = Rig::with(&["one", "two", "three"]);
    let gone = r.ids[2];
    r.e.lib.remove(&[gone]);
    let rows = r.e.peek(r.now, 1, |e| {
        let s = e.session.as_ref().unwrap();
        assert_eq!(s.sel, 1);
        s.rows.clone()
    });
    let rows = rows.unwrap();
    assert_eq!(rows.len(), 2);
    assert!(r.e.session.is_none());
    // What was deleted can still be brought back.
    assert!(r.e.lib.can_undo());
    // The closed list still knows what its rows say.
    for (i, row) in rows.iter().enumerate() {
        let l = list::line_for(&r.e, row, "", &[r.ids[1]], r.now).unwrap();
        assert_eq!(l.title, ["one", "two"][i]);
        assert_eq!(l.mark, [None, Some(1)][i]);
    }
    // And says the same once it is open.
    let now = r.now;
    r.e.open_latched(now);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(list::row(&r.e, i, now), list::line_for(&r.e, row, "", &[], now));
    }
    // In use, it is left alone.
    assert!(r.e.peek(now, 0, |_| ()).is_none());
    assert!(r.e.session.is_some());
}
