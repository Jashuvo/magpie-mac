//! Finds entries as you type. Every word must match somewhere; better places rank higher.
//! Nothing is copied or changed to lower case along the way, so it keeps up with a full history.
use crate::model::*;
use crate::names;
use memchr::{memchr, memchr2};

pub fn search<'a>(items: &[&'a Item], query: &str) -> Vec<&'a Item> {
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.is_empty() {
        return items.to_vec();
    }
    let mut hits: Vec<(i32, usize)> = vec![];
    for (n, it) in items.iter().enumerate() {
        if let Some(s) = score(it, &words) {
            hits.push((-s, n));
        }
    }
    hits.sort_unstable();
    hits.into_iter().map(|h| items[h.1]).collect()
}

fn score(it: &Item, words: &[String]) -> Option<i32> {
    let mut total = 0;
    for w in words {
        let top = [&it.title, &it.note, &it.page].into_iter().map(|t| place(t, w)).max().unwrap_or(0);
        let s = if top > 0 {
            top * 10
        } else if kind_word(it, w) || (w.chars().count() >= 3 && place(&it.app, w) >= 2) {
            12
        } else {
            // "Telegram" finds a picture that is only called photo_2025-12-30, "YouTube" a youtu.be link.
            body(it, w).max(names::friendly(it).map_or(0, |n| place(&n, w) * 5))
        };
        if s == 0 {
            return None;
        }
        total += s;
    }
    Some(total)
}

fn body(it: &Item, w: &str) -> i32 {
    let mut best = place(&it.text, w);
    for t in it.files.iter().chain(it.found_text.iter()) {
        best = best.max(place(t, w));
    }
    for m in &it.members {
        best = best.max(place(&m.title, w)).max(body(m, w));
    }
    best
}

/// 3 at the very start, 2 at the start of a word, 1 inside a word, 0 not there. `w` is in lower case.
fn place(hay: &str, w: &str) -> i32 {
    let mut best = 0;
    let mut from = 0;
    for _ in 0..50 {
        let Some(i) = find(hay.as_bytes(), w, from) else { break };
        if i == 0 {
            return 3;
        }
        let before = hay[..i].chars().next_back();
        if before.is_some_and(|c| !c.is_alphanumeric()) {
            return 2;
        }
        best = 1;
        from = i + 1;
    }
    best
}

/// Where `w` next stands in `hay`, whatever the case. Scripts with capitals beyond A to Z are compared
/// through a second spelling, with the first letter of the word as a capital.
fn find(hay: &[u8], w: &str, from: usize) -> Option<usize> {
    let n = w.as_bytes();
    if n.is_empty() || hay.len() < n.len() {
        return None;
    }
    let last = hay.len() - n.len();
    if w.is_ascii() {
        let (a, b) = (n[0], n[0].to_ascii_uppercase());
        let mut i = from;
        while i <= last {
            let k = i + if a == b { memchr(a, &hay[i..=last]) } else { memchr2(a, b, &hay[i..=last]) }?;
            if hay[k + 1..k + n.len()].eq_ignore_ascii_case(&n[1..]) {
                return Some(k);
            }
            i = k + 1;
        }
        return None;
    }
    let one = |n: &[u8]| (from <= last).then(|| memchr::memmem::find(&hay[from..], n)).flatten().map(|k| k + from);
    let first = one(n);
    let mut c = w.chars();
    let head = c.next()?;
    if !head.is_uppercase() && head.to_uppercase().next() == Some(head) {
        return first; // No capitals in this script, as in Bangla.
    }
    let big: String = head.to_uppercase().chain(c).collect();
    let all = w.to_uppercase();
    [first, one(big.as_bytes()), one(all.as_bytes())].into_iter().flatten().min()
}

fn kind_word(it: &Item, w: &str) -> bool {
    let k: &[&str] = match it.kind {
        Kind::Image => &["image", "images", "picture", "photo", "screenshot"],
        Kind::Pdf => &["pdf", "pdfs"],
        Kind::Files => &["file", "files"],
        Kind::Link => &["link", "links", "url"],
        Kind::Code => &["code"],
        Kind::Color => &["color", "colour", "colors"],
        Kind::Email => &["email", "mail"],
        Kind::Group => &["group", "groups"],
        Kind::Text => &["text"],
        Kind::Number => &["number", "numbers"],
    };
    k.contains(&w)
}
