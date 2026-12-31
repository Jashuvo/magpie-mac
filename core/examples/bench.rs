//! Times the parts that decide how fast Magpie feels, with a full history. `cargo run --release --example bench`
use magpie_core::engine::*;
use magpie_core::library::*;
use magpie_core::model::*;
use magpie_core::settings::*;
use magpie_core::store::*;
use magpie_core::ui::{list, window};
use std::time::Instant;

fn rss() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines().find(|l| l.starts_with("VmRSS")).and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok()).unwrap_or(0.0) / 1000.0
}

fn time(name: &str, n: u32, mut f: impl FnMut()) {
    let mut v: Vec<f64> = (0..n).map(|_| { let t = Instant::now(); f(); t.elapsed().as_secs_f64() * 1000.0 }).collect();
    v.sort_by(f64::total_cmp);
    println!("{name:<44} {:>9.3} ms   worst {:>8.3} ms", v[v.len() / 2], v[v.len() - 1]);
}

/// Everything a screenful of the list shows.
fn show(e: &Engine, now: Ms) {
    let sel = e.session.as_ref().map_or(0, |s| s.sel);
    let from = sel.saturating_sub(7);
    std::hint::black_box((list::top(e), list::pane(e, now), list::bottom(e), (from..from + 8).map(|i| list::row(e, i, now)).collect::<Vec<_>>()));
}

fn main() {
    let count: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(2000);
    let dir = std::env::temp_dir().join("magpie-bench");
    let _ = std::fs::remove_dir_all(&dir);
    let key = new_key();
    let (store, i, _) = Store::open(&dir, &key).unwrap();
    let base = rss();
    let mut lib = Library::new(i);
    let words = "the quick brown fox jumps over a lazy dog while ঢাকায় আজ বৃষ্টি হতে পারে and prices rise again in the market ".repeat(120);
    for n in 0..count {
        let len = match n % 10 { 0 => 12_000, 1..=3 => 1_000, _ => 110 };
        let t = match n % 7 { 0 => format!("https://example{n}.com/path/{n}?q=1"), 1 => format!("let x{n} = {n};\nfn go() {{\n    call({n});\n}}"), _ => format!("{n} {}", clip(&words, len)) };
        lib.add(NewContent { app: "Google Chrome".into(), app_id: "com.google.Chrome".into(), ..NewContent::text(t) }, &store, n as i64 * 1000).unwrap();
    }
    println!("{count} entries, memory they take: {:.1} MB", rss() - base);
    let json = serde_json::to_vec(&lib.index).unwrap();
    println!("saved list: {:.2} MB", json.len() as f64 / 1e6);
    time("make the saved list", 15, || { std::hint::black_box(serde_json::to_vec(&lib.index).unwrap()); });
    time("lock and write it", 15, || store.save_index(&json).unwrap());
    let mut saver = Saver::new(&store, &lib.index);
    let mut n = count;
    let mut held = vec![];
    time("copy one more thing and save it", 60, || {
        n += 1;
        lib.add(NewContent::text(format!("something new {n}")), &store, n as i64 * 1000).unwrap();
        let t = Instant::now();
        let w = saver.plan(&lib.index, false);
        held.push(t.elapsed().as_secs_f64() * 1000.0);
        saver.write(&w.unwrap()).unwrap();
    });
    held.sort_by(f64::total_cmp);
    println!("{:<44} {:>9.3} ms   worst {:>8.3} ms", "   of which the keys could have to wait", held[held.len() / 2], held[held.len() - 1]);
    time("open the history at start", 9, || { std::hint::black_box(Store::open(&dir, &key).unwrap()); });
    let mut e = Engine::new(lib, Settings::default());
    let mut now = 10_000_000;
    let down = |c: u16, ch: Option<char>| Ev::Down { code: c, ch, mods: Mods::CMD, repeat: false };
    time("open the list and draw it", 200, || {
        now += 1000;
        e.event(down(key::V, None), now);
        e.tick(now + 300);
        show(&e, now);
        let mut fx = vec![];
        e.close(&mut fx);
        e.event(Ev::Up { code: key::V }, now + 400);
    });
    e.event(down(key::V, None), now);
    e.event(Ev::Up { code: key::V }, now + 50);
    time("one step down, and draw", 400, || {
        now += 100;
        e.event(down(key::V, None), now);
        e.event(Ev::Up { code: key::V }, now + 40);
        show(&e, now);
    });
    e.event(down(key::F, None), now);
    for (name, w) in [("search, a common word", "market"), ("search, a word that is nowhere", "zebra")] {
        let mut worst = 0f64;
        for c in w.chars() {
            let t = Instant::now();
            e.event(down(200, Some(c)), now);
            show(&e, now);
            worst = worst.max(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!("{name:<44} {worst:>9.3} ms   (slowest letter)");
        for _ in w.chars() { e.event(down(key::DELETE, None), now); }
    }
    let p = window::Place::default();
    time("the whole history window, worked out", 60, || {
        std::hint::black_box((window::sidebar(&e.lib), window::entries(&e.lib, &p, now)));
    });
    let _ = std::fs::remove_dir_all(&dir);
}
