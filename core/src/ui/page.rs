//! What an entry looks like when it is shown by itself: a picture on top when it has one, then text in a
//! few of the system's own styles. Colours and sizes are names here; macOS says what they are.
use crate::color::Rgba;
use crate::highlight::{self, Tok};
use crate::model::*;
use crate::names;
use crate::transforms::{digits, link_name, percent_decode};

/// One of the system's text styles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Style {
    LargeTitle,
    Title,
    Title3,
    Headline,
    Body,
    Callout,
    Small,
    Mono,
}

/// One of the system's text colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ink {
    First,
    Second,
    Third,
    Link,
    Bad,
    Code(Tok),
}

impl std::hash::Hash for Tok {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        (*self as u8).hash(h)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub s: String,
    pub style: Style,
    pub ink: Ink,
}

pub fn run(s: impl Into<String>, style: Style, ink: Ink) -> Run {
    Run { s: s.into(), style, ink }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Para {
    pub runs: Vec<Run>,
    /// Space under it, in points.
    pub after: f64,
    /// Long lines are cut off instead of going on below.
    pub cut: bool,
}

fn para(after: f64, runs: Vec<Run>) -> Para {
    Para { runs, after, cut: false }
}
fn line(after: f64, runs: Vec<Run>) -> Para {
    Para { runs, after, cut: true }
}

/// The large thing above the words.
#[derive(Clone, Debug, PartialEq)]
pub enum Art {
    None,
    /// The entry's own picture or first page.
    Picture(ItemId),
    FileIcon(String),
    Swatch(Rgba),
    Symbol(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub art: Art,
    pub text: Vec<Para>,
    pub center: bool,
}

impl Page {
    /// Everything it says, for tests and for VoiceOver.
    pub fn words(&self) -> String {
        self.text.iter().map(|p| p.runs.iter().map(|r| r.s.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }
    pub fn say(symbol: &'static str, title: &str, more: &str) -> Page {
        let mut text = vec![para(4.0, vec![run(title, Style::Title3, Ink::Second)])];
        if !more.is_empty() {
            text.push(para(0.0, vec![run(more, Style::Callout, Ink::Third)]));
        }
        Page { art: Art::Symbol(symbol), text, center: true }
    }
}

/// "https://www.example.com/a?b" -> "example.com"
pub fn host(u: &str) -> &str {
    let r = u.split_once("://").map_or(u, |x| x.1);
    r.split(['/', '?', '#']).next().unwrap_or(r).trim_start_matches("www.")
}

/// The name an entry goes by in every list.
pub fn title(it: &Item) -> String {
    match it.kind {
        Kind::Link if !it.page.is_empty() => it.page.clone(),
        Kind::Link => {
            let mut l = it.text.trim().lines().filter(|l| !l.trim().is_empty());
            let first = link_name(l.next().unwrap_or("").trim());
            match l.count() {
                0 => first,
                n => format!("{first} and {n} more"),
            }
        }
        Kind::Files => names::friendly(it).unwrap_or_else(|| it.title.clone()),
        _ if it.title.is_empty() => it.kind.name().to_string(),
        _ => it.title.clone(),
    }
}

/// Which folder a file is in, the way Finder's path bar shows it.
pub fn place(path: &str) -> String {
    let dir = path.trim_end_matches('/').rsplit_once('/').map_or("", |x| x.0);
    let mut parts = dir.splitn(4, '/');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(""), Some("Users"), Some(_), rest) => rest.map_or("Home folder".into(), |r| r.replace('/', " › ")),
        _ => dir.trim_start_matches('/').replace('/', " › "),
    }
}

/// Coloured code with line numbers, at most `max` lines of it.
pub fn code(text: &str, max: usize) -> Vec<Para> {
    let text = text.trim_matches(['\n', '\r']).trim_end();
    let wide = text.lines().count().min(max).to_string().len();
    highlight::lines(clip(text, 40_000), max, 400)
        .into_iter()
        .enumerate()
        .map(|(i, l)| {
            let mut runs = vec![run(format!("{:>wide$}  ", i + 1), Style::Mono, Ink::Third)];
            runs.extend(l.into_iter().map(|(k, s)| run(s, Style::Mono, if k == Tok::Plain { Ink::First } else { Ink::Code(k) })));
            line(0.0, runs)
        })
        .collect()
}

/// The entry itself, for the pane beside a list.
pub fn page(it: &Item) -> Page {
    let left = |art, text| Page { art, text, center: false };
    let mid = |art, text| Page { art, text, center: true };
    use Ink::*;
    match it.kind {
        Kind::Color => {
            let c = Rgba::parse(&it.text).unwrap_or(Rgba { r: 0, g: 0, b: 0, a: 1.0 });
            let one = |k: &str, v: String| line(4.0, vec![run(format!("{k}  "), Style::Small, Second), run(v, Style::Mono, First)]);
            left(Art::Swatch(c), vec![one("HEX", c.to_hex()), one("RGB", c.to_rgb()), one("HSL", c.to_hsl())])
        }
        Kind::Image => mid(Art::Picture(it.id), vec![]),
        Kind::Pdf => mid(Art::Picture(it.id), vec![]),
        Kind::Link => left(Art::None, link(it)),
        Kind::Email => {
            let a = it.text.trim().trim_start_matches("mailto:");
            mid(Art::Symbol("envelope"), vec![para(2.0, vec![run(a, Style::Title3, First)]), para(0.0, vec![run(format!("at {}", a.split('@').nth(1).unwrap_or("")), Style::Callout, Second)])])
        }
        Kind::Number => number(it),
        Kind::Files => files(it),
        Kind::Group => {
            let mut text = vec![];
            for (i, m) in it.members.iter().enumerate().take(40) {
                text.push(line(5.0, vec![run(format!("{}  ", i + 1), Style::Small, Third), run(title(m), Style::Body, First)]));
            }
            if it.members.len() > 40 {
                text.push(line(0.0, vec![run(format!("and {} more", it.members.len() - 40), Style::Callout, Second)]));
            }
            left(Art::None, text)
        }
        Kind::Code => left(Art::None, code(&it.text, 60)),
        Kind::Text => {
            let t = it.text.trim_matches(['\n', '\r']);
            let n = t.chars().count();
            let short = t.trim().lines().count() <= 3;
            let style = if n < 60 && short { Style::Title } else if n < 160 && short { Style::Title3 } else { Style::Body };
            left(Art::None, vec![para(0.0, vec![run(clip(t, 4000), style, First)])])
        }
    }
}

fn link(it: &Item) -> Vec<Para> {
    use Ink::*;
    let all: Vec<&str> = it.text.trim().lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if all.len() > 1 {
        let mut out = vec![];
        for u in all.iter().take(20) {
            out.push(line(0.0, vec![run(link_name(u), Style::Body, First)]));
            out.push(line(8.0, vec![run(host(u), Style::Small, Second)]));
        }
        if all.len() > 20 {
            out.push(line(0.0, vec![run(format!("and {} more", all.len() - 20), Style::Callout, Second)]));
        }
        return out;
    }
    let u = all.first().copied().unwrap_or("");
    let h = host(u);
    let name = if it.page.is_empty() { link_name(u).split(" (").next().unwrap_or("").to_string() } else { it.page.clone() };
    let mut out = vec![];
    if !name.is_empty() && name != h {
        out.push(para(3.0, vec![run(name, Style::Title3, First)]));
    }
    let kind = if u.starts_with("http://") { "  not encrypted (http)" } else if u.starts_with("file:") { "  on this Mac" } else { "" };
    out.push(line(12.0, vec![run(h, Style::Headline, First), run(kind, Style::Small, Second)]));
    let shown = percent_decode(u);
    let (path, query) = shown.split_once('?').unwrap_or((shown.as_str(), ""));
    out.push(para(12.0, vec![run(clip(path, 900), Style::Callout, Link)]));
    for p in query.split('#').next().unwrap_or("").split('&').filter(|p| !p.is_empty()).take(12) {
        let (k, v) = p.split_once('=').unwrap_or((p, ""));
        out.push(line(3.0, vec![run(format!("{}  ", clip(k, 60)), Style::Small, Second), run(clip(v, 200), Style::Mono, First)]));
    }
    out
}

fn number(it: &Item) -> Page {
    let v = it.text.trim();
    let lines: Vec<&str> = v.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.len() > 1 {
        return Page { art: Art::None, text: vec![para(0.0, vec![run(clip(v, 3000), Style::Mono, Ink::First)])], center: false };
    }
    let style = if v.chars().count() <= 12 { Style::LargeTitle } else { Style::Title };
    // The same digits in the other script, for whoever reads the other one.
    let bangla = v.chars().any(|c| ('০'..='৯').contains(&c));
    let other = if bangla { digits(v, '০', '0') } else { digits(v, '0', '০') };
    Page { art: Art::None, text: vec![para(6.0, vec![run(v, style, Ink::First)]), para(0.0, vec![run(other, Style::Title3, Ink::Second)])], center: true }
}

fn files(it: &Item) -> Page {
    use Ink::*;
    if let [f] = &it.files[..] {
        let art = if it.thumb.is_some() && (it.is_image_file() || it.is_pdf_file()) { Art::Picture(it.id) } else { Art::FileIcon(f.clone()) };
        return Page { art, text: vec![para(2.0, vec![run(file_name(f), Style::Headline, First)]), para(0.0, vec![run(place(f), Style::Small, Second)])], center: true };
    }
    let mut text = vec![];
    for f in it.files.iter().take(30) {
        text.push(line(0.0, vec![run(file_name(f), Style::Body, First)]));
        text.push(line(7.0, vec![run(place(f), Style::Small, Second)]));
    }
    if it.files.len() > 30 {
        text.push(line(0.0, vec![run(format!("and {} more", it.files.len() - 30), Style::Callout, Second)]));
    }
    Page { art: Art::None, text, center: false }
}

/// The facts under an entry: what it is, how large, and when.
pub fn facts(it: &Item, now: Ms) -> Vec<String> {
    let mut f = vec![it.kind.name().to_string()];
    match it.kind {
        Kind::Image | Kind::Files | Kind::Pdf => {
            if it.files.len() > 1 {
                f[0] = format!("{} files", it.files.len());
            }
            f.extend(it.pixels.map(|(w, h)| format!("{w} × {h}")));
            f.extend(it.pages.map(|n| if n == 1 { "1 page".into() } else { format!("{n} pages") }));
            f.extend(it.weight.or((it.bytes > 0).then_some(it.bytes)).map(human_bytes));
        }
        Kind::Text | Kind::Code => {
            let n = it.text.chars().count();
            let words = it.text.split_whitespace().count();
            f.push(if it.text_blob.is_some() {
                human_bytes(it.text_len)
            } else if it.kind == Kind::Code {
                let l = it.text.trim_end().lines().count();
                if l == 1 { "1 line".into() } else { format!("{l} lines") }
            } else if words > 1 {
                format!("{words} words, {n} characters")
            } else {
                format!("{n} characters")
            });
        }
        Kind::Group => f.push(format!("{} items", it.members.len())),
        _ => {}
    }
    f.push(ago(now, it.used));
    f
}
