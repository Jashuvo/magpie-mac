use magpie_core::library::*;
use magpie_core::keys::Act;
use magpie_core::model::*;
use magpie_core::search::search;
use magpie_core::settings::*;
use magpie_core::store::*;
use std::fs;
use std::path::PathBuf;

struct Tmp(PathBuf);
impl Tmp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("magpie-test-{}", key_to_hex(&new_key())));
        fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn save(l: &Library, s: &Store) {
    s.save_index(&serde_json::to_vec(&l.index).unwrap()).unwrap();
}

fn all_bytes(p: &std::path::Path) -> Vec<u8> {
    let mut v = vec![];
    for e in fs::read_dir(p).unwrap().flatten() {
        if e.path().is_dir() { v.extend(all_bytes(&e.path())) } else { v.extend(fs::read(e.path()).unwrap()) }
    }
    v
}

fn has(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn round_trip_and_nothing_readable_on_disk() {
    let t = Tmp::new();
    let key = new_key();
    let (s, i, how) = Store::open(&t.0, &key).unwrap();
    assert_eq!(how, Opened::New);
    let mut l = Library::new(i);
    let long = "SECRETWORD ".repeat(5000);
    l.add(NewContent { app: "Notes".into(), ..NewContent::text("my SECRETWORD here") }, &s, 1000).unwrap();
    l.add(NewContent::text(long.clone()), &s, 2000).unwrap();
    l.add(NewContent { reps: vec![(uti::PNG.into(), b"PNGSECRETWORD".to_vec())], pixels: Some((10, 20)), thumb: Some(b"THUMB".to_vec()), ..Default::default() }, &s, 3000).unwrap();
    save(&l, &s);
    let disk = all_bytes(&t.0);
    assert!(disk.len() > 50_000);
    for w in [&b"SECRETWORD"[..], b"Notes", b"title", b"THUMB"] {
        assert!(!has(&disk, w), "{:?} is readable on disk", std::str::from_utf8(w));
    }
    let (s2, i2, how) = Store::open(&t.0, &key).unwrap();
    assert_eq!(how, Opened::Good);
    assert_eq!(i2.items, l.index.items);
    let l2 = Library::new(i2);
    let item = &l2.index.items[1];
    assert_eq!(item.text.len(), INLINE_TEXT);
    assert_eq!(full_text(item, &s2), long);
    assert_eq!(s2.get(l2.index.items[0].reps[0].blob).unwrap(), b"PNGSECRETWORD");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(t.0.join("history.mgp")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(t.0.join("blobs")).unwrap().permissions().mode() & 0o777, 0o700);
    }
}

#[test]
fn wrong_key_sets_the_old_history_aside_instead_of_losing_it() {
    let t = Tmp::new();
    let key = new_key();
    let (s, i, _) = Store::open(&t.0, &key).unwrap();
    let mut l = Library::new(i);
    l.add(NewContent::text("keep me"), &s, 1).unwrap();
    save(&l, &s);
    let (_, i, how) = Store::open(&t.0, &new_key()).unwrap();
    assert!(i.items.is_empty());
    let Opened::SetAside(p) = how else { panic!("{how:?}") };
    // With the right key, what was set aside still opens.
    let (_, i, how) = Store::open(&p, &key).unwrap();
    assert_eq!((i.items.len(), how), (1, Opened::Good));
}

#[test]
fn a_damaged_file_falls_back_to_the_previous_save() {
    let t = Tmp::new();
    let key = new_key();
    let (s, i, _) = Store::open(&t.0, &key).unwrap();
    let mut l = Library::new(i);
    l.add(NewContent::text("one"), &s, 1).unwrap();
    save(&l, &s);
    l.add(NewContent::text("two"), &s, 2).unwrap();
    save(&l, &s);
    let f = t.0.join("history.mgp");
    let mut b = fs::read(&f).unwrap();
    let n = b.len();
    b[n / 2] ^= 1;
    fs::write(&f, &b).unwrap();
    let (s, i, how) = Store::open(&t.0, &key).unwrap();
    assert_eq!((i.items.len(), how), (1, Opened::FromBackup));
    // Saving now must not push the damaged file over the good backup.
    s.save_index(b"{}").unwrap();
    fs::write(&f, b"junk").unwrap();
    let (_, i, how) = Store::open(&t.0, &key).unwrap();
    assert_eq!((i.items.len(), how), (1, Opened::FromBackup));
}

#[test]
fn pieces_cannot_be_swapped_or_altered() {
    let t = Tmp::new();
    let (s, _, _) = Store::open(&t.0, &new_key()).unwrap();
    let (a, b) = (s.put(b"aaa").unwrap(), s.put(b"bbb").unwrap());
    let p = |id: u64| t.0.join("blobs").join(format!("{id:016x}"));
    fs::copy(p(a), p(b)).unwrap();
    assert!(s.get(b).is_err());
    assert_eq!(s.get(a).unwrap(), b"aaa");
    fs::write(p(a), b"x").unwrap();
    assert!(s.get(a).is_err());
    assert!(s.get(12345).is_err());
}

#[test]
fn same_nonce_is_never_reused() {
    let t = Tmp::new();
    let (s, _, _) = Store::open(&t.0, &new_key()).unwrap();
    let mut seen = std::collections::HashSet::new();
    for _ in 0..200 {
        let id = s.put(b"same").unwrap();
        let raw = fs::read(t.0.join("blobs").join(format!("{id:016x}"))).unwrap();
        assert!(seen.insert(raw[4..16].to_vec()));
    }
}

#[test]
fn keys_as_text() {
    let k = new_key();
    assert_eq!(key_from_hex(&key_to_hex(&k)), Some(k));
    assert_eq!(key_from_hex(&format!("{}\n", key_to_hex(&k))), Some(k));
    for bad in ["", "zz", &"g".repeat(64), &"a".repeat(63)] {
        assert_eq!(key_from_hex(bad), None);
    }
}

fn lib() -> (Tmp, Store, Library) {
    let t = Tmp::new();
    let (s, i, _) = Store::open(&t.0, &new_key()).unwrap();
    (t, s, Library::new(i))
}

#[test]
fn copying_the_same_thing_twice_moves_it_up() {
    let (_t, s, mut l) = lib();
    let a = l.add(NewContent::text("a"), &s, 1).unwrap().unwrap();
    l.toggle_pin(a);
    l.add(NewContent::text("b"), &s, 2).unwrap();
    let again = l.add(NewContent::text("a"), &s, 3).unwrap().unwrap();
    assert_eq!((a, l.len()), (again, 2));
    assert!(l.get(a).unwrap().pinned);
    assert_eq!(l.index.items[0].id, a);
    // Text that differs only in spacing is a different copy.
    l.add(NewContent::text("a "), &s, 4).unwrap();
    assert_eq!(l.len(), 3);
}

#[test]
fn chooses_what_to_keep_from_a_mixed_copy() {
    let (_t, s, mut l) = lib();
    // A spreadsheet copy: text with rich text, a picture and a PDF of the same cells.
    let id = l.add(NewContent { text: Some("a\tb".into()), reps: vec![(uti::HTML.into(), b"<b>".to_vec()), (uti::PNG.into(), vec![1]), (uti::PDF.into(), vec![2])], ..Default::default() }, &s, 1).unwrap().unwrap();
    let i = l.get(id).unwrap();
    assert_eq!(i.kind, Kind::Text);
    assert_eq!(i.reps.iter().map(|r| r.uti.as_str()).collect::<Vec<_>>(), [uti::HTML]);
    // Files win over their icon picture and name.
    let id = l.add(NewContent { text: Some("x.png".into()), files: vec!["/a/x.png".into(), "/a/y.png".into()], reps: vec![(uti::TIFF.into(), vec![1])], ..Default::default() }, &s, 2).unwrap().unwrap();
    let i = l.get(id).unwrap();
    assert_eq!((i.kind, i.title.as_str(), i.reps.len()), (Kind::Files, "x.png and 1 more", 0));
    // A picture copied from a web page.
    let id = l.add(NewContent { reps: vec![(uti::HTML.into(), b"<img>".to_vec()), (uti::PNG.into(), vec![1, 2])], pixels: Some((4, 5)), ..Default::default() }, &s, 3).unwrap().unwrap();
    let i = l.get(id).unwrap();
    assert_eq!((i.kind, i.title.as_str(), i.reps.len()), (Kind::Image, "Image, 4 × 5", 1));
    assert!(l.add(NewContent::default(), &s, 4).unwrap().is_none());
    assert!(l.add(NewContent::text("  \n "), &s, 4).unwrap().is_none());
}

#[test]
fn order_pins_and_collections() {
    let (_t, s, mut l) = lib();
    let id: Vec<ItemId> = (0..5).map(|n| l.add(NewContent::text(format!("t{n}")), &s, n).unwrap().unwrap()).collect();
    assert_eq!(l.order(0, None), [id[4], id[3], id[2], id[1], id[0]]);
    l.toggle_pin(id[1]);
    assert_eq!(l.order(0, None), [id[1], id[4], id[3], id[2], id[0]]);
    l.on_clipboard = Some(id[4]);
    assert_eq!(l.order(0, None), [id[4], id[1], id[3], id[2], id[0]]);
    assert!(l.toggle_filed(id[0], 1));
    assert!(l.toggle_filed(id[3], 2));
    assert!(!l.toggle_filed(id[3], 3), "no such collection");
    assert_eq!(l.order(1, None), [id[0]]);
    assert_eq!(l.order(2, None), [id[3]]);
    l.add_collection("Ideas");
    l.toggle_filed(id[2], 3);
    l.toggle_filed(id[2], 1);
    l.remove_collection(2);
    assert_eq!(l.index.collections, ["Work", "Ideas"]);
    assert_eq!(l.order(1, None), [id[2], id[0]]);
    assert_eq!(l.order(2, None), [id[2]]);
    assert_eq!(l.get(id[3]).unwrap().filed, 0);
    l.used(&[id[0], id[2]], 99);
    l.on_clipboard = None;
    assert_eq!(l.order(0, None), [id[1], id[0], id[2], id[4], id[3]]);
}

#[test]
fn deleting_undoing_and_sweeping_pieces() {
    let (_t, s, mut l) = lib();
    let a = l.add(NewContent { reps: vec![(uti::PNG.into(), vec![1; 100])], thumb: Some(vec![3; 10]), ..Default::default() }, &s, 1).unwrap().unwrap();
    l.add(NewContent::text("b"), &s, 2).unwrap();
    let blob = l.get(a).unwrap().reps[0].blob;
    l.remove(&[a]);
    assert_eq!(l.len(), 1);
    assert_eq!(s.sweep(&l.live_blobs()), 0, "still in reach of undo");
    assert_eq!(l.undo_remove(), Some(a));
    assert_eq!(l.order(0, None).len(), 2);
    assert_eq!(s.get(blob).unwrap().len(), 100);
    l.remove(&[a]);
    assert!(l.empty_trash());
    assert_eq!(s.sweep(&l.live_blobs()), 2);
    assert!(s.get(blob).is_err());
    assert_eq!(l.undo_remove(), None);
}

#[test]
fn groups_hold_their_members_whole() {
    let (_t, s, mut l) = lib();
    let a = l.add(NewContent::text("a"), &s, 1).unwrap().unwrap();
    let b = l.add(NewContent { reps: vec![(uti::PNG.into(), vec![1; 50])], ..Default::default() }, &s, 2).unwrap().unwrap();
    let c = l.add(NewContent::text("c"), &s, 3).unwrap().unwrap();
    assert!(l.group(&[a], 4).is_none());
    let g = l.group(&[b, a], 4).unwrap();
    assert_eq!(l.order(0, None), [g, c]);
    assert_eq!(l.live_blobs().len(), 1, "the picture inside the group is still in use");
    let g2 = l.group(&[g, c], 5).unwrap();
    assert_eq!(l.get(g2).unwrap().members.len(), 3, "a group in a group is flattened");
    let out = l.ungroup(g2, 6);
    assert_eq!(out.len(), 3);
    assert_eq!(l.order(0, None).iter().map(|i| l.get(*i).unwrap().title.clone()).collect::<Vec<_>>(), ["Image", "a", "c"]);
    assert!(l.ungroup(out[0], 7).is_empty());
}

#[test]
fn limits_spare_pinned_and_filed() {
    let (_t, s, mut l) = lib();
    let day = 86_400_000;
    let id: Vec<ItemId> = (0..30).map(|n| l.add(NewContent::text(format!("t{n}")), &s, n * day).unwrap().unwrap()).collect();
    l.toggle_pin(id[0]);
    l.toggle_filed(id[1], 1);
    let mut cfg = Settings { max_items: 20, max_days: 0, ..Default::default() };
    l.trim(&cfg, 30 * day);
    assert_eq!(l.len(), 22);
    cfg.max_days = 5;
    l.trim(&cfg, 30 * day);
    assert_eq!(l.len(), 2 + 5);
    assert!(l.get(id[0]).is_some() && l.get(id[1]).is_some());
    cfg.max_mb = 20;
    for n in 0..3 {
        l.add(NewContent { reps: vec![(uti::PNG.into(), vec![n; 9_000_000])], ..Default::default() }, &s, 30 * day + n as i64).unwrap();
    }
    l.trim(&cfg, 30 * day);
    assert_eq!(l.index.items.iter().filter(|i| i.kind == Kind::Image).count(), 2);
    l.clear(true);
    assert_eq!(l.len(), 2);
    l.clear(false);
    assert!(l.is_empty());
}

#[test]
fn finds_things() {
    let (_t, s, mut l) = lib();
    let mut add = |c: NewContent| l.add(c, &s, 1).unwrap().unwrap();
    let inv = add(NewContent { app: "Mail".into(), ..NewContent::text("Invoice from Acme\nline two mentions budget") });
    let reinv = add(NewContent::text("Please reinvoice them"));
    let img = add(NewContent { reps: vec![(uti::PNG.into(), vec![9])], app: "Preview".into(), ..Default::default() });
    let file = add(NewContent { files: vec!["/Users/me/Invoices/dec.pdf".into()], ..Default::default() });
    let bn = add(NewContent::text("ঢাকায় বৃষ্টি হবে"));
    l.get_mut(img).unwrap().found_text = Some("Boarding pass DAC".into());
    let all: Vec<&Item> = l.index.items.iter().collect();
    let q = |t: &str| search(&all, t).iter().map(|i| i.id).collect::<Vec<_>>();
    assert_eq!(q("invoice"), [inv, reinv, file]);
    assert_eq!(q("budget acme"), [inv]);
    assert_eq!(q("BOARDING"), [img]);
    assert_eq!(q("image"), [img]);
    assert_eq!(q("pdf"), [file]);
    assert_eq!(q("বৃষ্টি"), [bn]);
    assert_eq!(q("mail inv"), [inv]);
    assert_eq!(q("zzz"), [0u64; 0]);
    assert_eq!(q("  ").len(), 5);
}

#[test]
fn settings_survive_bad_files() {
    assert_eq!(Settings::load(""), Settings::default());
    assert_eq!(Settings::load("{\"max_items\": 0, \"unknown\": 1}").max_items, 20);
    let s = Settings { plain_only: true, max_days: 7, ..Default::default() };
    assert_eq!(Settings::load(&s.save()), s);
    assert!(is_private_type("org.nspasteboard.ConcealedType"));
    assert!(!is_private_type(uti::TEXT));
}

// ---- small saves ------------------------------------------------------------------------------------------------

fn same(a: &Index, b: &Index) {
    assert_eq!(serde_json::to_string(a).unwrap(), serde_json::to_string(b).unwrap());
}

#[test]
fn small_saves_add_up_to_the_whole() {
    let t = std::env::temp_dir().join(format!("magpie-log-{}", key_to_hex(&new_key())));
    let key = new_key();
    let mut seed = 0x9E3779B97F4A7C15u64;
    let mut rnd = move |n: u64| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed % n };
    let (s, i, _) = Store::open(&t, &key).unwrap();
    let (mut s, mut l) = (s, Library::new(i));
    let mut saver = Saver::new(&s, &l.index);
    let (mut whole, mut small) = (0, 0);
    for n in 0..600i64 {
        let ids: Vec<ItemId> = l.index.items.iter().map(|i| i.id).collect();
        let any = |r: u64| ids.get(r as usize % ids.len().max(1)).copied().unwrap_or(0);
        match rnd(12) {
            0..=4 => { l.add(NewContent::text(format!("entry {n} {}", "x".repeat(rnd(900) as usize))), &s, n).unwrap(); }
            5 | 6 => l.used(&[any(rnd(99)), any(rnd(99))], n),
            7 => { l.toggle_pin(any(rnd(99))); l.set_note(any(rnd(99)), "a note"); }
            8 => { l.toggle_filed(any(rnd(99)), 1); l.add_collection("More"); }
            9 => { l.remove(&[any(rnd(99))]); if rnd(2) == 0 { l.undo_remove(); } else { l.empty_trash(); } }
            10 => { l.trim(&Settings { max_items: 40, ..Default::default() }, n); }
            _ => { if ids.len() > 3 { l.group(&ids[..2], n); } }
        }
        let wipe = l.take_wipe();
        if let Some(w) = saver.plan(&l.index, wipe) {
            match &w { Writing::Whole(..) => whole += 1, Writing::Change(_) => small += 1 }
            saver.write(&w).unwrap();
        }
        assert!(saver.plan(&l.index, false).is_none(), "nothing new, nothing to write");
        if n % 7 == 0 {
            let (s2, i, how) = Store::open(&t, &key).unwrap();
            assert_eq!(how, Opened::Good);
            same(&i, &l.index);
            if n % 21 == 0 {
                // Start again from what was read, as after a restart.
                l = Library::new(i);
                saver = Saver::new(&s2, &l.index);
                s = s2;
            }
        }
    }
    assert!(small > whole * 3, "{small} small, {whole} whole");
    let _ = std::fs::remove_dir_all(&t);
}

#[test]
fn a_save_cut_short_costs_only_itself() {
    let t = std::env::temp_dir().join(format!("magpie-cut-{}", key_to_hex(&new_key())));
    let key = new_key();
    let (s, i, _) = Store::open(&t, &key).unwrap();
    let mut l = Library::new(i);
    let mut saver = Saver::new(&s, &l.index);
    let mut seen = vec![];
    for n in 0..4 {
        l.add(NewContent::text(format!("entry {n}")), &s, n).unwrap();
        let w = saver.plan(&l.index, false).unwrap();
        saver.write(&w).unwrap();
        seen.push(l.index.clone());
    }
    let log = t.join("history.log");
    let full = std::fs::read(&log).unwrap();
    for cut in [1, 5, 40, full.len() / 2, full.len() - 1] {
        std::fs::write(&log, &full[..full.len() - cut]).unwrap();
        let (s2, i, how) = Store::open(&t, &key).unwrap();
        assert_eq!(how, Opened::Good);
        let n = i.items.len();
        assert!((1..4).contains(&n), "{n}");
        same(&i, &seen[n - 1]);
        // The next save starts a clean file, so nothing is ever added after a damaged piece.
        let mut l2 = Library::new(i);
        let mut v2 = Saver::new(&s2, &l2.index);
        l2.add(NewContent::text("after"), &s2, 9).unwrap();
        let w = v2.plan(&l2.index, false).unwrap();
        assert!(matches!(w, Writing::Whole(..)));
        v2.write(&w).unwrap();
        same(&Store::open(&t, &key).unwrap().1, &l2.index);
        // The damaged list falls back to the one before it, with its own changes.
        std::fs::write(t.join("history.mgp"), b"broken").unwrap();
        let (_, i, how) = Store::open(&t, &key).unwrap();
        assert_eq!(how, Opened::FromBackup);
        same(&i, &seen[n - 1]);
        // Put the first state back for the next round.
        std::fs::rename(t.join("history.bak"), t.join("history.mgp")).unwrap();
        let _ = std::fs::remove_file(t.join("history.bak.log"));
    }
    let _ = std::fs::remove_dir_all(&t);
}

#[test]
fn deleted_things_leave_every_file() {
    let t = std::env::temp_dir().join(format!("magpie-wipe-{}", key_to_hex(&new_key())));
    let key = new_key();
    let (s, i, _) = Store::open(&t, &key).unwrap();
    let mut l = Library::new(i);
    let mut saver = Saver::new(&s, &l.index);
    let mut save = |l: &mut Library| { let w = l.take_wipe(); if let Some(w) = saver.plan(&l.index, w) { saver.write(&w).unwrap(); } };
    for n in 0..5 { l.add(NewContent::text(format!("entry {n}")), &s, n).unwrap(); save(&mut l); }
    let id = l.index.items[2].id;
    l.remove(&[id]);
    l.empty_trash();
    save(&mut l);
    assert!(!t.join("history.log").exists() && !t.join("history.bak.log").exists());
    std::fs::remove_file(t.join("history.mgp")).unwrap();
    let (_, i, how) = Store::open(&t, &key).unwrap();
    assert_eq!(how, Opened::FromBackup);
    same(&i, &l.index);
    let _ = std::fs::remove_dir_all(&t);
}

/// What version 1.0.0 wrote, letter for letter, must open with everything in it.
#[test]
fn a_history_from_version_1_opens_and_is_sorted_again() {
    let old = r##"{"version":1,"next_id":5,"items":[
        {"id":4,"created":4,"used":9,"kind":"Text","title":"1250","text":"1250","text_len":4,"app":"Notes","app_id":"com.apple.Notes","pinned":true,"filed":2,"hash":1,"bytes":4},
        {"id":3,"created":3,"used":3,"kind":"Image","title":"Image, 10 × 10","text_len":0,"pinned":false,"filed":0,"reps":[{"uti":"public.png","blob":77,"len":3}],"pixels":[10,10],"thumb":78,"found_text":"hi","hash":2,"bytes":3},
        {"id":2,"created":2,"used":2,"kind":"Group","title":"a + b","text_len":0,"pinned":false,"filed":0,"members":[{"id":1,"created":1,"used":1,"kind":"Text","title":"github.com","text":"github.com","text_len":10,"pinned":false,"filed":0,"hash":3,"bytes":10}],"hash":4,"bytes":10}
    ],"collections":["Work","Personal"]}"##;
    let t = std::env::temp_dir().join(format!("magpie-old-{}", key_to_hex(&new_key())));
    let key = new_key();
    let (s, _, _) = Store::open(&t, &key).unwrap();
    s.save_index(old.as_bytes()).unwrap();
    let (s, i, how) = Store::open(&t, &key).unwrap();
    assert_eq!((how, i.items.len(), i.sorted), (Opened::Good, 3, 0));
    let mut saver = Saver::new(&s, &i);
    let mut l = Library::new(i);
    assert_eq!((l.index.items[0].kind, l.index.items[2].members[0].kind), (Kind::Number, Kind::Link));
    assert!(l.index.items[0].pinned && l.index.items[1].thumb == Some(78) && l.take_dirty());
    let w = saver.plan(&l.index, false).unwrap();
    saver.write(&w).unwrap();
    same(&Store::open(&t, &key).unwrap().1, &l.index);
    let s1 = r#"{"max_items": 1000, "max_days": 90, "max_mb": 500, "max_item_mb": 50, "mark_ms": 550, "show_ms": 160, "joiner": "Space", "plain_only": true, "look": "Dark", "paused": false, "setup_done": true, "skip_apps": ["a.b"]}"#;
    let c = Settings::load(s1);
    assert_eq!((c.max_items, c.mark_ms, c.show_ms, c.hold_marks, c.joiner, c.look, c.setup_done, c.keys.is_usual(), c.motion, c.ask_titles), (1000, 600, 180, false, Joiner::Space, Look::Dark, true, true, true, false));
    // Chosen afresh in this version, both stay.
    let c = Settings { mark_ms: 900, hold_marks: true, show_ms: 160, ..c };
    let again = Settings::load(&c.save());
    assert_eq!((again.mark_ms, again.hold_marks, again.show_ms), (900, true, 160));
    // Keys that came with this version stay off the ones the person had given other work.
    let mut old = serde_json::to_value(&again).unwrap();
    let acts = old["keys"]["acts"].as_object_mut().unwrap();
    for gone in ["Mark", "Plain", "Keys"] {
        acts.remove(gone).unwrap();
    }
    acts.insert("Pin".into(), 46.into());
    let k = Settings::load(&old.to_string()).keys;
    assert_eq!((k.code(Act::Pin), k.code(Act::Plain), k.code(Act::Keys)), (46, 0, 44));
    let mut all: Vec<u16> = Act::ALL.iter().map(|a| k.code(*a)).collect();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), Act::ALL.len(), "no two share a key");
    let _ = std::fs::remove_dir_all(&t);
}
