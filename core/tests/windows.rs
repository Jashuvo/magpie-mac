use magpie_core::color::Rgba;
use magpie_core::library::*;
use magpie_core::model::*;
use magpie_core::settings::*;
use magpie_core::store::*;
use magpie_core::ui::list::{icon, line, Icon};
use magpie_core::ui::page::*;
use magpie_core::ui::sym;
use magpie_core::ui::window::*;

const DAY: Ms = 86_400_000;

fn lib() -> (Library, Store, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("magpie-win-{}", key_to_hex(&new_key())));
    let (store, i, _) = Store::open(&dir, &new_key()).unwrap();
    (Library::new(i), store, dir)
}

fn kinds() -> Vec<NewContent> {
    let t = |s: &str| NewContent::text(s);
    vec![
        t("Lunch at 1"),
        t("https://www.example.com/news/big-story?id=5&utm=x#top"),
        t("https://a.example/one\nhttps://b.example/two"),
        t("mina@example.com"),
        t("#1F77B4"),
        t("fn main() {\n    let x = 1;\n}"),
        t("1,250.50"),
        t("৳ ১২৫০"),
        NewContent { files: vec!["/Users/me/Desktop/a.pdf".into()], ..Default::default() },
        NewContent { files: vec!["/Users/me/a.txt".into(), "/tmp/b.mp4".into()], ..Default::default() },
        NewContent { reps: vec![(uti::PNG.into(), vec![1, 2, 3])], pixels: Some((640, 480)), thumb: Some(vec![9]), ..Default::default() },
        NewContent { reps: vec![(uti::PDF.into(), vec![4, 5, 6])], pages: Some(3), ..Default::default() },
    ]
}

#[test]
fn every_kind_has_a_page_a_row_and_a_symbol() {
    let (mut l, s, dir) = lib();
    for (n, c) in kinds().into_iter().enumerate() {
        let id = l.add(NewContent { app: "Safari".into(), ..c }, &s, n as Ms).unwrap().unwrap();
        let it = l.get(id).unwrap();
        let p = page(it);
        assert!(p.art != Art::None || !p.words().trim().is_empty(), "{:?}", it.kind);
        assert!(sym::ALL.contains(&sym::item(it)));
        let r = line(it, "", 99);
        assert!(!r.title.contains('\n') && !r.title.is_empty() && r.under.contains("Safari"));
        assert!(facts(it, 99).len() >= 2);
    }
    for k in Shelf::ALL.into_iter().map(Some).chain([None]) {
        assert!(sym::ALL.contains(&sym::shelf(k)));
    }
    let by = |t: &str| l.index.items.iter().find(|i| i.text.starts_with(t)).unwrap();
    assert_eq!(icon(by("#1F")), Icon::Swatch(Rgba { r: 0x1F, g: 0x77, b: 0xB4, a: 1.0 }));
    let w = page(by("https://www")).words();
    assert!(w.contains("example.com") && w.contains("id  5") && w.contains("utm  x") && !w.contains("top"), "{w}");
    let w = page(by("https://a")).words();
    assert!(w.contains("a.example") && w.contains("b.example"));
    assert!(page(by("fn main")).words().contains("2      let x = 1;"), "{}", page(by("fn main")).words());
    assert!(page(by("1,250")).words().contains("১,২৫০.৫০"));
    assert!(page(by("৳")).words().contains("1250"));
    let one = l.index.items.iter().find(|i| i.files.len() == 1).unwrap();
    assert_eq!(page(one).art, Art::FileIcon("/Users/me/Desktop/a.pdf".into()));
    assert!(page(one).words().ends_with("Desktop"));
    assert_eq!(place("/Users/me/a.txt"), "Home folder");
    assert_eq!(place("/Volumes/Disk/x/y.txt"), "Volumes › Disk › x");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn found_words_are_marked_the_way_macos_counts() {
    let mut it = Item::blank(Kind::Text, 0);
    it.title = "😀 আজ Lunch at noon".into();
    let r = line(&it, "noon lunch", 0);
    let units: Vec<u16> = r.title.encode_utf16().collect();
    let got: Vec<String> = r.found.iter().map(|(a, n)| String::from_utf16(&units[*a..a + n]).unwrap()).collect();
    assert_eq!(got, ["Lunch", "noon"]);
    it.title = "İstanbul lunch".into();
    assert!(line(&it, "lunch", 0).found.is_empty(), "a letter that changes length must not shift the mark");
    assert!(line(&it, " ", 0).found.is_empty());
}

#[test]
fn the_history_is_split_by_day_and_found_rows_are_not() {
    let (mut l, s, dir) = lib();
    let now = 100 * DAY + 5000;
    let mut add = |t: &str, at: Ms| l.add(NewContent::text(t), &s, at).unwrap().unwrap();
    let old = add("old word", now - 60 * DAY);
    let month = add("month word", now - 20 * DAY);
    let week = add("week word", now - 3 * DAY);
    let yesterday = add("yesterday word", now - DAY);
    let today = add("today word", now - 1000);
    let pin = add("pinned word", now - 50 * DAY);
    l.toggle_pin(pin);
    use Entry::*;
    let p = Place::default();
    assert_eq!(entries(&l, &p, now), [Day("Pinned"), Item(pin), Day("Today"), Item(today), Day("Yesterday"), Item(yesterday), Day("This Week"), Item(week), Day("This Month"), Item(month), Day("Earlier"), Item(old)]);
    l.on_clipboard = Some(week);
    assert_eq!(entries(&l, &p, now)[..3], [Day("On the Clipboard"), Item(week), Day("Pinned")]);
    let found = Place { query: "today".into(), ..Default::default() };
    assert_eq!(entries(&l, &found, now), [Item(today)]);
    assert_eq!(heading(&l, &found, 1), ("Everything".into(), "1 result".into()));
    // In Dhaka, six hours ahead, five seconds past midnight in London is still the same morning.
    let zone = Place { zone: 6 * 3_600_000, ..Default::default() };
    assert_eq!(entries(&l, &zone, now)[4], Day("Today"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_sidebar_counts_and_finds_its_place() {
    let (mut l, s, dir) = lib();
    let mut ids = vec![];
    for (n, c) in kinds().into_iter().enumerate() {
        ids.push(l.add(c, &s, n as Ms).unwrap().unwrap());
    }
    let start = l.index.collections.len();
    let first = sidebar(&l);
    assert_eq!(first[1], Node::Kind(None, 12));
    assert!(start > 0 || !first.contains(&Node::Head("Collections")));
    l.add_collection("Recipes");
    l.toggle_filed(ids[0], start as u8 + 1);
    let v = sidebar(&l);
    assert_eq!(*v.last().unwrap(), Node::Collection(start as u8 + 1, "Recipes".into(), 1));
    let total: usize = v.iter().filter_map(|n| if let Node::Kind(Some(_), n) = n { Some(*n) } else { None }).sum();
    assert!(total >= 12, "every entry stands under some kind");
    let here = Place { collection: start as u8 + 1, ..Default::default() };
    assert_eq!(v.iter().filter(|n| n.is(&here)).count(), 1);
    assert_eq!(v.iter().filter(|n| n.is(&Place::default())).count(), 1);
    assert_eq!(heading(&l, &here, 1), ("Recipes".into(), "1 item".into()));
    assert!(!history_row(&l, ids[0], &here, 9).unwrap().under.contains("Recipes"));
    assert!(history_row(&l, ids[0], &Place::default(), 9).unwrap().under.contains("Recipes"));
    assert!(is_grid(&Place { kind: Some(Shelf::Colors), ..Default::default() }) && !is_grid(&here));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn set_up_asks_only_for_what_is_left() {
    let mut c = Settings::default();
    let all = |era, access| Status { era, access, in_apps_folder: false, other_app: Some("OtherClip".into()), at_login: false, trouble: Some("x".into()) };
    for era in [Era::Accessibility, Era::DeviceControl, Era::Override] {
        for access in [Access::On, Access::Off, Access::Partial, Access::NeedsRestart] {
            let v = cards(&c, &all(era, access));
            assert_eq!(v[0].state, State::Trouble);
            assert!(v.iter().any(|c| c.buttons.iter().any(|b| b.1 == Do::QuitOther) && c.title.contains("OtherClip")));
            assert_eq!(v.iter().any(|c| c.state == State::Good), access == Access::On);
            assert_eq!(v.iter().any(|c| c.buttons.iter().any(|b| b.1 == Do::Allow)), matches!(access, Access::Off | Access::Partial));
        }
    }
    // Everything in order: one line that says so, and the question about login, once.
    let good = Status { era: Era::Override, access: Access::On, in_apps_folder: true, other_app: None, at_login: false, trouble: None };
    assert_eq!(cards(&c, &good).iter().map(|c| c.state).collect::<Vec<_>>(), [State::Todo, State::Good]);
    c.login_asked = true;
    assert_eq!(cards(&c, &good).len(), 1);
    c.login_asked = false;
    assert_eq!(cards(&c, &Status { at_login: true, ..good }).len(), 1);
}

#[test]
fn permission_names_by_version() {
    assert_eq!(Era::of(14, 5), Era::Accessibility);
    assert_eq!(Era::of(26, 9), Era::Accessibility);
    assert_eq!(Era::of(27, 2), Era::DeviceControl);
    assert_eq!(Era::of(27, 3), Era::Override);
    assert_eq!(Era::of(28, 0), Era::Override);
}

#[test]
fn settings_from_version_two_are_kept() {
    let old = r#"{"max_items": 1000, "tint": "Purple", "look": "Dark", "setup_done": true, "motion": false}"#;
    let s = Settings::load(old);
    assert_eq!((s.max_items, s.tint, s.look, s.setup_done, s.motion), (1000, Tint::Purple, Look::Dark, true, false));
    assert!(!s.login_asked && !s.frosted);
    assert_eq!(s.tint.number(), Some(5));
    assert_eq!(Settings::load("{}").tint.number(), None);
    assert_eq!(Settings::load(&s.save()), s);
}
