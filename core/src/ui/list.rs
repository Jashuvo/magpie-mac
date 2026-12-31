//! The paste list: its rows, the pane beside them, the row of kinds and the hints below.
use super::page::{code, facts, page, run, title, Art, Ink, Page, Para, Run, Style};
use super::sym;
use crate::color::Rgba;
use crate::engine::*;
use crate::keys::{self, Act};
use crate::model::*;
use crate::transforms::Action;

/// The small picture at the start of a row.
#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    Symbol(&'static str),
    Swatch(Rgba),
    Thumb(BlobId),
    File(String),
}

pub fn icon(it: &Item) -> Icon {
    if let Some(c) = (it.kind == Kind::Color).then(|| Rgba::parse(&it.text)).flatten() {
        return Icon::Swatch(c);
    }
    if let Some(b) = it.thumb {
        return Icon::Thumb(b);
    }
    match &it.files[..] {
        [f] => Icon::File(f.clone()),
        _ => Icon::Symbol(sym::item(it)),
    }
}

/// One row, in either list.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub icon: Icon,
    pub title: String,
    /// Which parts of the title were searched for, counted the way macOS counts letters.
    pub found: Vec<(usize, usize)>,
    pub under: String,
    /// The person's own note comes first in `under`.
    pub noted: bool,
    pub pinned: bool,
    /// Its place among the marked ones, from 1.
    pub mark: Option<usize>,
    pub app_id: String,
}

impl Line {
    /// What VoiceOver reads.
    pub fn say(&self) -> String {
        let mut s = format!("{}, {}", self.title, self.under);
        if self.pinned {
            s.push_str(", pinned");
        }
        if let Some(n) = self.mark {
            s.push_str(&format!(", picked {n}"));
        }
        s
    }
}

/// Where the searched words stand in a title, in UTF-16 units: (start, length).
fn found(title: &str, query: &str) -> Vec<(usize, usize)> {
    let low = title.to_lowercase();
    // Lowercasing changes the length of a few letters. Then nothing is marked rather than the wrong part.
    if query.trim().is_empty() || low.len() != title.len() {
        return vec![];
    }
    let mut spans: Vec<(usize, usize)> = query.split_whitespace().filter_map(|w| {
        let w = w.to_lowercase();
        low.find(&w).map(|i| (i, i + w.len()))
    }).collect();
    spans.sort_unstable();
    let (mut out, mut at) = (vec![], 0);
    for (a, b) in spans {
        if a >= at && title.is_char_boundary(a) && title.is_char_boundary(b) {
            let units = |s: &str| s.encode_utf16().count();
            out.push((units(&title[..a]), units(&title[a..b])));
            at = b;
        }
    }
    out
}

pub fn line(it: &Item, query: &str, now: Ms) -> Line {
    let t = title(it).replace(['\n', '\r'], " ");
    let mut p: Vec<String> = vec![];
    match it.kind {
        Kind::Group => p.push(format!("{} items", it.members.len())),
        Kind::Image => p.push(human_bytes(it.bytes)),
        Kind::Files => p.extend(it.weight.map(human_bytes)),
        Kind::Link if !it.page.is_empty() => p.push(super::page::host(it.text.trim()).to_string()),
        _ => {}
    }
    if !it.app.is_empty() {
        p.push(it.app.clone());
    }
    p.push(ago(now, it.used));
    let facts = p.join(" · ");
    Line {
        icon: icon(it),
        found: found(&t, query),
        title: t,
        under: if it.note.is_empty() { facts } else { it.note.clone() },
        noted: !it.note.is_empty(),
        pinned: it.pinned,
        mark: None,
        app_id: it.app_id.clone(),
    }
}

/// Row `i` of the open list.
pub fn row(e: &Engine, i: usize, now: Ms) -> Option<Line> {
    let ses = e.session.as_ref()?;
    line_for(e, ses.rows.get(i)?, &ses.query, &ses.marks, now)
}

/// One row, whether or not the list is open. The list is kept ready while it is closed.
pub fn line_for(e: &Engine, r: &Row, query: &str, marks: &[ItemId], now: Ms) -> Option<Line> {
    match r {
        Row::Unsaved => Some(Line {
            icon: Icon::Symbol(sym::LOCK),
            title: e.lib.unsaved.clone().unwrap_or_default(),
            found: vec![],
            under: "On the clipboard now, not kept".into(),
            noted: false,
            pinned: false,
            mark: None,
            app_id: String::new(),
        }),
        Row::Item(id) => {
            let mut l = line(e.lib.get(*id)?, query, now);
            l.mark = marks.iter().position(|m| m == id).map(|p| p + 1);
            Some(l)
        }
    }
}

/// What stands at the very top.
#[derive(Clone, Debug, PartialEq)]
pub enum Head {
    /// Nothing typed: how to start searching.
    Rest(String),
    Search { text: String, live: bool },
    Note { text: String },
    /// Putting something in a collection: (key, name).
    File(Vec<(u8, String)>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    pub kind: Option<Shelf>,
    pub name: &'static str,
    pub symbol: &'static str,
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Top {
    pub head: Head,
    /// "3 of 42"
    pub count: String,
    pub kinds: Vec<Stop>,
    pub kind: usize,
    /// Their own collections with the key for each, once something was put in one. The first is everything.
    pub collections: Vec<(u8, String)>,
    pub collection: usize,
}

pub fn top(e: &Engine) -> Option<Top> {
    let ses = e.session.as_ref()?;
    let n = ses.rows.len();
    let names = &e.lib.index.collections;
    let head = match &ses.mode {
        Mode::Note(n) => Head::Note { text: n.text.clone() },
        Mode::Filing => Head::File(names.iter().enumerate().map(|(i, c)| (i as u8 + 2, c.clone())).collect()),
        m if matches!(m, Mode::Search) || !ses.query.is_empty() => Head::Search { text: ses.query.clone(), live: matches!(m, Mode::Search) },
        _ => Head::Rest(format!("Press {} to search", keys::name(e.cfg.keys.code(Act::Find)))),
    };
    let stop = |k: Option<Shelf>, n| Stop { kind: k, name: k.map_or("All", |k| if k == Shelf::Media { "Media" } else { k.name() }), symbol: sym::shelf(k), count: n };
    let mut kinds = vec![stop(None, ses.total)];
    kinds.extend(ses.shelves.iter().map(|c| stop(Some(c.0), c.1)));
    if ses.kind.is_some() && !kinds.iter().any(|s| s.kind == ses.kind) {
        kinds.push(stop(ses.kind, 0));
    }
    let own = !names.is_empty() && (ses.filed || ses.collection > 0);
    let mut collections = vec![];
    if own {
        collections.push((1, "Everything".to_string()));
        collections.extend(names.iter().enumerate().map(|(i, c)| (i as u8 + 2, c.clone())));
    }
    Some(Top {
        head,
        count: if n == 0 { String::new() } else { format!("{} of {n}", ses.sel + 1) },
        kind: kinds.iter().position(|s| s.kind == ses.kind).unwrap_or(0),
        kinds,
        collections,
        collection: ses.collection as usize,
    })
}

/// One line of a list to pick from, in the pane.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// The number key that picks it.
    pub key: Option<usize>,
    pub label: String,
    /// What it holds, for parts picked out of an entry.
    pub value: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pane {
    Empty,
    /// The entry itself, its note, the facts under it, and the app it came from.
    Entry { page: Page, note: String, facts: String, app: String, app_id: String },
    Pick { symbol: &'static str, title: String, list: Vec<Choice>, sel: usize, below: Vec<Para> },
}

/// Which one the pane is about, so it is only made again when it has to be.
pub fn pane(e: &Engine, now: Ms) -> Option<Pane> {
    let ses = e.session.as_ref()?;
    if ses.help {
        return Some(all_keys(e));
    }
    if ses.rows.is_empty() {
        return Some(Pane::Empty);
    }
    Some(match &ses.mode {
        Mode::Actions(a) => actions(e, a),
        Mode::Fields(f) => fields(f),
        Mode::Pages(p) => pages(p),
        _ => match ses.rows.get(ses.sel) {
            Some(Row::Item(id)) => {
                let it = e.lib.get(*id)?;
                Pane::Entry { page: page(it), note: it.note.clone(), facts: facts(it, now).join(" · "), app: it.app.clone(), app_id: it.app_id.clone() }
            }
            Some(Row::Unsaved) => {
                let how = if ses.latched { "Press Return".into() } else { format!("Let go of {}", e.cfg.keys.main.mods.text()) };
                plain(Page::say(sym::LOCK, "Magpie did not keep this one", &format!("{how} to paste it as it is.")))
            }
            None => Pane::Empty,
        },
    })
}

fn plain(page: Page) -> Pane {
    Pane::Entry { page, note: String::new(), facts: String::new(), app: String::new(), app_id: String::new() }
}

/// What the list says when it has no rows.
pub fn nothing(e: &Engine) -> Option<Page> {
    let ses = e.session.as_ref()?;
    if !ses.rows.is_empty() {
        return None;
    }
    Some(if !ses.query.trim().is_empty() {
        Page::say(sym::FIND, "No results", "Delete a letter or two, or press Esc.")
    } else if ses.collection > 0 {
        let file = keys::name(e.cfg.keys.code(Act::File));
        Page::say(sym::FOLDER, "Nothing in this collection yet", &format!("On any item, press {file} and then {}.", ses.collection + 1))
    } else {
        Page::say(sym::ALL_KINDS, "Nothing copied yet", "Copy something and it will show up here.")
    })
}

fn body(s: impl Into<String>, ink: Ink) -> Para {
    Para { runs: vec![run(s, Style::Callout, ink)], after: 0.0, cut: false }
}

fn actions(e: &Engine, a: &Actions) -> Pane {
    use Action::*;
    let title = if a.ids.len() > 1 { format!("Change These {} Items", a.ids.len()) } else { "Paste It As".into() };
    let list = a.list.iter().enumerate().map(|(i, x)| Choice { key: (i < 9).then_some(i + 1), label: x.label().into(), value: None }).collect();
    let act = a.list.get(a.sel).copied();
    let first = a.ids.first().and_then(|i| e.lib.get(*i));
    let below = match act.map(|x| (x, a.results.get(&x))) {
        None => vec![],
        Some((JsonPretty, Some(Res::Text(v)))) => code(v, 40),
        Some((x, Some(Res::Text(v)))) => {
            let style = if matches!(x, JsonMinify | ColorHex | ColorRgb | ColorHsl | ColorFlutter) { Style::Mono } else { Style::Callout };
            vec![Para { runs: vec![run(clip(v.trim_start_matches('\n'), 1500), style, Ink::First)], after: 0.0, cut: false }]
        }
        Some((_, Some(Res::Working(_)))) => vec![body("Reading the text…", Ink::Second)],
        Some((_, Some(Res::Failed(v)))) => vec![body(v.clone(), Ink::Bad)],
        Some((x, None)) => {
            let hold = e.cfg.keys.main.mods.text();
            let note = match x {
                ImageJpeg => "Pastes a JPEG at the same size, usually much lighter to send.".to_string(),
                ImageHalf => match first.and_then(|i| i.pixels) {
                    Some((w, h)) => format!("Pastes it at {} × {}.", (w / 2).max(1), (h / 2).max(1)),
                    None => "Pastes it at half the width and height.".into(),
                },
                ImageFile => "Pastes a PNG file, for places that only take files.".into(),
                ToPdf if a.ids.len() > 1 => format!("Makes one PDF with {} pages, in the order you picked them.", a.ids.len()),
                ToPdf => "Makes a one-page PDF.".into(),
                PdfPages => match first.and_then(|i| i.pages) {
                    Some(n) => format!("This PDF has {n} pages. Let go of {hold}, then type the ones you want."),
                    None => format!("Let go of {hold}, then type the pages you want."),
                },
                PdfImages => "Pastes every page as a picture file.".into(),
                MergePdf => "Joins them into one PDF, in the order you picked them.".into(),
                ZipFiles => "Pastes one zip file with everything in it.".into(),
                Ungroup => "Puts the items back in your history one by one.".into(),
                TypeOut => "Types it letter by letter, for places that refuse a paste. Press Esc to stop.".into(),
                _ => String::new(),
            };
            if note.is_empty() { vec![] } else { vec![body(note, Ink::Second)] }
        }
    };
    Pane::Pick { symbol: sym::CHANGE, title, list, sel: a.sel, below }
}

fn fields(f: &Fields) -> Pane {
    if f.list.is_empty() {
        let m = f.failed.clone().unwrap_or_else(|| "Reading the text…".into());
        return plain(Page::say(sym::PICK, "Paste just one part", &m));
    }
    let list = f.list.iter().enumerate().map(|(i, x)| Choice { key: (i < 9).then_some(i + 1), label: x.label.clone(), value: Some(x.value.clone()) }).collect();
    Pane::Pick { symbol: sym::PICK, title: "Paste Just One Part".into(), list, sel: f.sel, below: vec![] }
}

fn pages(p: &Pages) -> Pane {
    let sub = match p.count {
        Some(1) => "This PDF has 1 page.".to_string(),
        Some(n) => format!("This PDF has {n} pages. Type them like 1-3, 5"),
        None => "Type them like 1-3, 5".into(),
    };
    let one = |r: Run, after: f64| Para { runs: vec![r], after, cut: false };
    plain(Page {
        art: Art::Symbol(sym::PAGES),
        text: vec![
            one(run("Which pages?", Style::Title3, Ink::First), 4.0),
            one(run(sub, Style::Callout, Ink::Second), 16.0),
            one(run(format!("{}|", p.input), Style::Title, Ink::First), 16.0),
            one(run("Return pastes them as a new PDF", Style::Small, Ink::Third), 0.0),
        ],
        center: true,
    })
}

/// A key and what it does, for the line at the bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub key: String,
    pub what: String,
    /// Set when a click on it does the same.
    pub act: Option<Act>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Bottom {
    Notice(String),
    Hints(Vec<Hint>),
}

/// Only what is most likely wanted next, so that it can be read at a glance. The last one shows the rest.
pub fn bottom(e: &Engine) -> Option<Bottom> {
    let ses = e.session.as_ref()?;
    if let Some(n) = &ses.notice {
        return Some(Bottom::Notice(n.clone()));
    }
    let free = ses.latched;
    let marks = ses.marks.len();
    let hold = e.cfg.keys.main.mods.text();
    let tap = keys::name(e.cfg.keys.main.code);
    let paste = if free { "⏎".to_string() } else { format!("Let go of {hold}") };
    let k = |a: Act, what: &str| Hint { key: keys::name(e.cfg.keys.code(a)), what: what.into(), act: Some(a) };
    let fix = |s: &str, what: &str| Hint { key: s.to_string(), what: what.into(), act: None };
    let it = e.current().and_then(|i| e.lib.get(i));
    let here = e.current().is_some_and(|i| ses.marks.contains(&i));
    if ses.help {
        return Some(Bottom::Hints(vec![k(Act::Keys, "back to the list"), fix(&paste, "paste")]));
    }
    Some(Bottom::Hints(match &ses.mode {
        Mode::Search if free => vec![fix("↑ ↓", "move"), fix("← →", "kind"), fix("⏎", "paste"), fix("⇥", "stop typing"), fix("Esc", "clear")],
        Mode::Search => vec![fix(&format!("Let go of {hold}"), "to type freely, or type now and let go to paste"), fix("Esc", "back")],
        Mode::Note(_) => vec![fix("⏎", "keep the note"), fix("Esc", "leave it as it was")],
        Mode::Filing => vec![fix("2-9", "put it in, or take it out"), fix("Esc", "back")],
        Mode::Actions(_) => vec![k(Act::Change, "next"), fix("1-9", "pick"), fix(&paste, "paste"), k(Act::Pick, "pick out"), fix("Esc", "back")],
        Mode::Fields(_) => vec![k(Act::Pick, "next"), fix("1-9", "pick"), fix(&paste, "paste just this"), k(Act::Change, "change"), fix("Esc", "back")],
        Mode::Pages(_) => vec![fix("⏎", "paste"), fix("Esc", "back")],
        Mode::Browse if marks > 0 => {
            // More than one thing going in at once must never come as a surprise.
            let mut v = vec![fix(&paste, &if marks == 1 { "paste the one you picked".to_string() } else { format!("paste all {marks} you picked") })];
            v.push(k(Act::Mark, if here { "drop this one" } else { "pick this one too" }));
            if marks > 1 {
                v.extend([k(Act::Group, "group"), k(Act::OneByOne, "one by one"), k(Act::Change, "change")]);
            }
            v.push(fix("Esc", "cancel"));
            v
        }
        Mode::Browse if ses.rows.is_empty() => vec![k(Act::Kind, "kind"), k(Act::Find, "find"), fix("Esc", "close")],
        Mode::Browse => {
            // What suits this entry comes first, so the row is worth a look.
            let mut v = vec![fix(&tap, "next"), k(Act::Mark, "pick several")];
            match it.map(|i| i.kind) {
                Some(Kind::Image) => v.push(k(Act::Change, "read its text")),
                Some(Kind::Pdf) => v.push(k(Act::Change, "text or pages")),
                Some(Kind::Link) => v.extend([k(Act::Open, "open"), k(Act::Change, "clean up")]),
                Some(Kind::Email) => v.extend([k(Act::Open, "write"), k(Act::Change, "change")]),
                Some(Kind::Files) => v.extend([k(Act::Open, "show in Finder"), k(Act::Change, "change")]),
                Some(Kind::Group) => v.push(k(Act::Change, "merge or split")),
                Some(_) => v.extend([k(Act::Plain, "paste plain"), k(Act::Change, "change")]),
                None => {}
            }
            v.extend([k(Act::Look, "look"), k(Act::Pin, if it.is_some_and(|i| i.pinned) { "unpin" } else { "pin" }), k(Act::Keys, "all keys")]);
            v
        }
    }))
}

/// Every key and what it does, for the pane.
fn all_keys(e: &Engine) -> Pane {
    let c = &e.cfg.keys;
    let one = |key: String, what: &str| Para { runs: vec![run(format!("{key:<7}"), Style::Mono, Ink::First), run(what, Style::Callout, Ink::Second)], after: 3.0, cut: false };
    let (hold, tap) = (c.main.mods.text(), keys::name(c.main.code));
    let mut text = vec![
        one(tap, "next, with ⇧ back"),
        one("↑ ↓".into(), "move"),
        one("← →".into(), "another kind"),
        one("⏎".into(), &format!("paste, like letting go of {hold}")),
    ];
    let short = |a: Act| match a {
        Act::Look => "look at it large, twice keeps it on screen",
        Act::Kind => "only one kind",
        Act::Find => "search",
        Act::Mark => "pick several to paste together",
        Act::Plain => "paste it plain",
        Act::Change => "change it first",
        Act::Pick => "paste one part of it",
        Act::Note => "write a note on it",
        Act::Pin => "keep it near the top",
        Act::File => "put it in a collection",
        Act::Group => "make the picked ones into one",
        Act::OneByOne => "paste the picked ones one by one",
        Act::Open => "open it",
        Act::Delete => "delete it",
        Act::Undo => "bring it back",
        Act::Keys => "this page",
    };
    text.extend(Act::ALL.iter().map(|a| one(keys::name(c.code(*a)), short(*a))));
    text.push(one("Esc".into(), "close, and paste nothing"));
    plain(Page { art: Art::None, text, center: false })
}

/// The small bar while items go in one by one: number, title, what to do, how far.
pub fn queue(q: &Queue, paste: &str) -> Option<(usize, String, String, String)> {
    let it = q.items.get(q.pos)?;
    Some((q.pos + 1, title(it), format!("Double-click where it goes, or press {paste}"), format!("{} of {}", q.pos + 1, q.items.len())))
}
