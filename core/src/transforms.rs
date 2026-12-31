//! The "change it before pasting" list. Text ones are done here; the rest name a job for the Mac side.
use crate::classify;
use crate::color::Rgba;
use crate::model::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Plain, Upper, Lower, TitleCase, Sentence, Tidy, OneLine, Bullets, Numbered, SortLines, UniqueLines,
    JsonPretty, JsonMinify, CleanLink, DecodeLink, MarkdownLink,
    ColorHex, ColorRgb, ColorHsl, ColorFlutter,
    MergeLines, MergeSpaces, MergeCommas,
    Ungroup,
    // Below here the Mac does the work.
    ReadText, ImageJpeg, ImageHalf, ImageFile, ToPdf,
    PdfText, PdfPages, PdfImages, MergePdf,
    FileNames, FilePaths, ZipFiles,
    // Instant again.
    PageName, DigitsLatin, DigitsBangla,
    /// Typed key by key by the Mac side.
    TypeOut,
}

impl Action {
    pub fn label(self) -> &'static str {
        use Action::*;
        match self {
            Plain => "Plain text",
            Upper => "UPPERCASE",
            Lower => "lowercase",
            TitleCase => "Title Case",
            Sentence => "Sentence case",
            Tidy => "Tidy spaces",
            OneLine => "Join into one line",
            Bullets => "Bullet list",
            Numbered => "Numbered list",
            SortLines => "Sort lines A to Z",
            UniqueLines => "Remove repeated lines",
            JsonPretty => "Format JSON",
            JsonMinify => "Shrink JSON",
            CleanLink => "Link without tracking",
            DecodeLink => "Readable link",
            MarkdownLink => "Markdown link",
            ColorHex => "HEX",
            ColorRgb => "RGB",
            ColorHsl => "HSL",
            ColorFlutter => "Flutter color",
            MergeLines => "Merge, one per line",
            MergeSpaces => "Merge with spaces",
            MergeCommas => "Merge with commas",
            Ungroup => "Split the group up",
            ReadText => "Text from this image",
            ImageJpeg => "Smaller JPEG",
            ImageHalf => "Half size",
            ImageFile => "Paste as a file",
            ToPdf => "Make a PDF",
            PdfText => "Text from this PDF",
            PdfPages => "Choose pages...",
            PdfImages => "Pages as images",
            MergePdf => "Merge into one PDF",
            FileNames => "File names",
            FilePaths => "File paths",
            ZipFiles => "Zip them",
            PageName => "Page name",
            DigitsLatin => "Digits as 123",
            DigitsBangla => "Digits as ১২৩",
            TypeOut => "Type it out",
        }
    }
    /// True when the answer is ready at once, from text alone.
    pub fn is_instant(self) -> bool {
        use Action::*;
        !matches!(
            self,
            ReadText | ImageJpeg | ImageHalf | ImageFile | ToPdf | PdfText | PdfPages | PdfImages | MergePdf | ZipFiles | Ungroup | TypeOut
        )
    }
}

/// Longer than this would take too long to type, and too long to stop.
const TYPED: u64 = 2000;

/// The actions that fit these entries, most likely first.
pub fn actions_for(items: &[&Item]) -> Vec<Action> {
    let mut v = fitting(items);
    if let [i] = items {
        if i.kind.is_textual() && i.text_len <= TYPED && !i.text.trim().is_empty() && !i.text.trim().contains(['\n', '\r']) {
            v.push(Action::TypeOut);
        }
    }
    v
}

fn fitting(items: &[&Item]) -> Vec<Action> {
    use Action::*;
    if items.is_empty() {
        return vec![];
    }
    if items.len() > 1 {
        let all = |f: &dyn Fn(&Item) -> bool| items.iter().all(|i| f(i));
        if all(&|i| i.kind.is_textual()) {
            return vec![MergeLines, MergeSpaces, MergeCommas, Bullets, Numbered];
        }
        let imgish = |i: &Item| i.kind == Kind::Image || i.is_image_file();
        let pdfish = |i: &Item| i.kind == Kind::Pdf || i.is_pdf_file();
        let files = all(&|i| i.kind == Kind::Files);
        let mut v = vec![];
        if all(&imgish) {
            v.push(ToPdf);
            v.push(ReadText);
        } else if all(&|i| pdfish(i) || imgish(i)) {
            v.push(MergePdf);
        }
        if files {
            v.extend([ZipFiles, FileNames, FilePaths]);
        }
        return v;
    }
    let it = items[0];
    match it.kind {
        Kind::Group => {
            let mut v = vec![];
            if it.members.iter().all(|m| m.kind.is_textual()) {
                v.extend([MergeLines, MergeSpaces, MergeCommas, Bullets, Numbered]);
            }
            v.push(Ungroup);
            v
        }
        Kind::Color => vec![ColorHex, ColorRgb, ColorHsl, ColorFlutter, Plain],
        Kind::Link => {
            let mut v = vec![CleanLink, MarkdownLink, DecodeLink, Plain];
            if !it.page.is_empty() {
                v.insert(2, PageName);
            }
            v
        }
        Kind::Image => vec![ReadText, ImageJpeg, ImageHalf, ToPdf, ImageFile],
        Kind::Pdf => vec![PdfText, PdfPages, PdfImages],
        Kind::Files => {
            let mut v = vec![];
            if it.is_image_file() {
                v.extend([ReadText, ToPdf]);
            } else if it.is_pdf_file() {
                v.extend([PdfText, PdfPages, PdfImages]);
            }
            v.extend([FileNames, FilePaths, ZipFiles]);
            v
        }
        Kind::Text | Kind::Code | Kind::Email | Kind::Number => {
            let mut v = vec![];
            let bangla = it.text.chars().any(|c| ('০'..='৯').contains(&c));
            if bangla {
                v.push(DigitsLatin);
            }
            if it.kind == Kind::Number {
                if it.text.bytes().any(|b| b.is_ascii_digit()) {
                    v.push(DigitsBangla);
                }
                v.push(Plain);
                if it.text.trim().lines().count() > 1 {
                    v.extend([OneLine, SortLines, UniqueLines]);
                }
                return v;
            }
            if classify::is_json(&it.text) {
                v.extend([JsonPretty, JsonMinify]);
            }
            if it.kind == Kind::Code {
                v.extend([Plain, OneLine, Tidy, SortLines, UniqueLines, Upper, Lower]);
                return v;
            }
            v.extend([Plain, Upper, TitleCase, Lower, Sentence, Tidy]);
            if it.text.trim().lines().filter(|l| !l.trim().is_empty()).count() > 1 {
                v.extend([OneLine, Bullets, Numbered, SortLines, UniqueLines]);
            }
            v
        }
    }
}

/// Runs an instant action over the texts, in order.
pub fn run_text(action: Action, texts: &[&str]) -> String {
    use Action::*;
    let one = texts.first().copied().unwrap_or("");
    match action {
        MergeLines => join(texts, "\n"),
        MergeSpaces => join(texts, " "),
        MergeCommas => texts.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", "),
        Bullets => list(texts, |_| "• ".into()),
        Numbered => list(texts, |n| format!("{n}. ")),
        Plain => one.to_string(),
        Upper => one.to_uppercase(),
        Lower => one.to_lowercase(),
        TitleCase => title_case(one),
        Sentence => sentence_case(one),
        Tidy => tidy(one),
        OneLine => one.split_whitespace().collect::<Vec<_>>().join(" "),
        SortLines => {
            let mut l: Vec<&str> = one.lines().filter(|l| !l.trim().is_empty()).collect();
            l.sort_by_key(|s| s.trim().to_lowercase());
            l.join("\n")
        }
        UniqueLines => {
            let mut seen = std::collections::HashSet::new();
            one.lines().filter(|l| l.trim().is_empty() || seen.insert(l.trim().to_string())).collect::<Vec<_>>().join("\n")
        }
        JsonPretty => json(one, true),
        JsonMinify => json(one, false),
        CleanLink => clean_link(one.trim()),
        DecodeLink => percent_decode(one.trim()),
        MarkdownLink => {
            // The page's own name, when known, comes along on a second line.
            let (u, name) = one.trim().split_once('\n').unwrap_or((one.trim(), ""));
            format!("[{}]({})", if name.is_empty() { link_name(u) } else { name.replace(['[', ']'], "") }, u)
        }
        ColorHex => recolor(one, |c| c.to_hex()),
        ColorRgb => recolor(one, |c| c.to_rgb()),
        ColorHsl => recolor(one, |c| c.to_hsl()),
        ColorFlutter => recolor(one, |c| c.to_flutter()),
        FileNames | FilePaths | PageName => join(texts, "\n"),
        DigitsLatin => digits(one, '০', '0'),
        DigitsBangla => digits(one, '0', '০'),
        _ => one.to_string(),
    }
}

fn join(texts: &[&str], sep: &str) -> String {
    texts.iter().map(|t| t.trim_end_matches(['\n', '\r'])).collect::<Vec<_>>().join(sep)
}

fn list(texts: &[&str], mark: impl Fn(usize) -> String) -> String {
    let mut out = vec![];
    for t in texts {
        for l in t.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let l = l.trim_start_matches(['•', '*', '-']).trim_start();
            out.push(format!("{}{}", mark(out.len() + 1), l));
        }
    }
    out.join("\n")
}

fn recolor(t: &str, f: impl Fn(&Rgba) -> String) -> String {
    Rgba::parse(t).map(|c| f(&c)).unwrap_or_else(|| t.to_string())
}

fn json(t: &str, pretty: bool) -> String {
    // Keeps numbers and key order as written by re-spacing the text itself instead of re-printing values.
    if !classify::is_json(t) {
        return t.to_string();
    }
    let mut out = String::with_capacity(t.len() * 2);
    let mut depth = 0usize;
    let mut in_str = false;
    let mut esc = false;
    let nl = |out: &mut String, d: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(d));
    };
    let chars: Vec<char> = t.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if in_str {
            out.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                out.push(c);
            }
            c if c.is_whitespace() => {}
            '{' | '[' => {
                out.push(c);
                let close = if c == '{' { '}' } else { ']' };
                let mut j = i;
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                if chars.get(j) == Some(&close) {
                    out.push(close);
                    i = j + 1;
                } else {
                    depth += 1;
                    if pretty {
                        nl(&mut out, depth);
                    }
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                if pretty {
                    nl(&mut out, depth);
                }
                out.push(c);
            }
            ',' => {
                out.push(c);
                if pretty {
                    nl(&mut out, depth);
                }
            }
            ':' => {
                out.push(c);
                if pretty {
                    out.push(' ');
                }
            }
            c => out.push(c),
        }
    }
    out
}

pub fn title_case(t: &str) -> String {
    const SMALL: &[&str] = &["a", "an", "and", "as", "at", "but", "by", "for", "from", "in", "nor", "of", "on", "or", "per", "the", "to", "vs", "via", "with"];
    let mut out = String::with_capacity(t.len());
    for (li, line) in t.split('\n').enumerate() {
        if li > 0 {
            out.push('\n');
        }
        let total = line.split_whitespace().count();
        let mut n = 0;
        let mut rest = line;
        while !rest.is_empty() {
            let ws = rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len());
            out.push_str(&rest[..ws]);
            rest = &rest[ws..];
            let we = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let w = &rest[..we];
            rest = &rest[we..];
            if w.is_empty() {
                continue;
            }
            n += 1;
            let low = w.to_lowercase();
            let shouted = w.chars().any(char::is_alphabetic) && w == w.to_uppercase();
            let whole_shouted = line == line.to_uppercase();
            if shouted && !whole_shouted && w.chars().filter(|c| c.is_alphabetic()).count() > 1 {
                out.push_str(w); // NASA stays NASA
            } else if n > 1 && n < total && SMALL.contains(&low.as_str()) {
                out.push_str(&low);
            } else if !whole_shouted && w.chars().skip(1).any(|c| c.is_uppercase()) {
                out.push_str(w); // iPhone, YouTube
            } else {
                // Each part of a hyphenated word starts with a capital.
                let mut up = true;
                for c in low.chars() {
                    if up && c.is_alphanumeric() {
                        out.extend(c.to_uppercase());
                        up = false;
                    } else {
                        out.push(c);
                        if c == '-' || c == '/' {
                            up = true;
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn sentence_case(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut start = true;
    let mut stop = false;
    for c in t.to_lowercase().chars() {
        if start && c.is_alphabetic() {
            out.extend(c.to_uppercase());
            start = false;
        } else {
            if start && c.is_numeric() {
                start = false;
            }
            out.push(c);
        }
        match c {
            '.' | '!' | '?' | '।' => stop = true,
            '\n' => {
                start = true;
                stop = false;
            }
            c if c.is_whitespace() => {
                if stop {
                    start = true;
                }
                stop = false;
            }
            _ => stop = false,
        }
    }
    // The word "i" on its own is always a capital.
    let mut fixed = String::with_capacity(out.len());
    let cs: Vec<char> = out.chars().collect();
    for (i, c) in cs.iter().enumerate() {
        let edge = |o: Option<&char>| o.map_or(true, |c| !c.is_alphanumeric());
        if *c == 'i' && edge(i.checked_sub(1).and_then(|j| cs.get(j))) && edge(cs.get(i + 1)) && cs.get(i + 1) != Some(&'.') {
            fixed.push('I');
        } else {
            fixed.push(*c);
        }
    }
    fixed
}

pub fn tidy(t: &str) -> String {
    let mut out: Vec<String> = vec![];
    for l in t.lines() {
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() && out.last().map_or(true, |p| p.is_empty()) {
            continue;
        }
        out.push(l);
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// Drops the parts of a link that only say who sent you.
pub fn clean_link(u: &str) -> String {
    let (main, frag) = match u.split_once('#') {
        Some((m, f)) => (m, Some(f)),
        None => (u, None),
    };
    let Some((base, query)) = main.split_once('?') else { return u.to_string() };
    const DROP: &[&str] = &[
        "fbclid", "gclid", "gbraid", "wbraid", "dclid", "msclkid", "yclid", "twclid", "ttclid", "igshid", "igsh", "mc_cid", "mc_eid",
        "_hsenc", "_hsmi", "mkt_tok", "ref_src", "ref_url", "spm", "scm", "vero_id", "oly_enc_id", "oly_anon_id", "_ga", "_gl", "srsltid",
    ];
    let host = base.split("//").nth(1).unwrap_or(base).split('/').next().unwrap_or("").to_ascii_lowercase();
    let kept: Vec<&str> = query
        .split('&')
        .filter(|p| {
            let k = p.split('=').next().unwrap_or("").to_ascii_lowercase();
            let share = k == "si" && (host.ends_with("youtube.com") || host.ends_with("youtu.be") || host.ends_with("spotify.com"));
            !(p.is_empty() || k.starts_with("utm_") || DROP.contains(&k.as_str()) || share)
        })
        .collect();
    let mut out = base.to_string();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    out
}

pub fn percent_decode(u: &str) -> String {
    let b = u.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| u.to_string())
}

/// Writes the ten digits of one script in another.
pub fn digits(t: &str, from: char, to: char) -> String {
    t.chars().map(|c| match (c as u32).checked_sub(from as u32) {
        Some(n) if n < 10 => char::from_u32(to as u32 + n).unwrap_or(c),
        _ => c,
    }).collect()
}

/// A short readable name for a link, made only from the link itself (nothing is fetched).
pub fn link_name(u: &str) -> String {
    if let Some(n) = crate::names::link(u) {
        return n;
    }
    let rest = u.split_once("://").map_or(u, |x| x.1);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let mut parts = rest.trim_end_matches('/').split('/');
    let host = parts.next().unwrap_or("").trim_start_matches("www.").to_string();
    // A code at the end says nothing. The word before it often does.
    let named: Vec<&str> = parts.filter(|p| !p.is_empty()).collect();
    match named.iter().rev().find(|p| !crate::names::is_id(p)) {
        Some(p) => {
            let p = percent_decode(p).replace(['-', '_'], " ");
            let p = p.trim_end_matches(".html").trim_end_matches(".htm").trim().to_string();
            if p.is_empty() || p.chars().filter(|c| c.is_alphabetic()).count() < 3 {
                host
            } else {
                format!("{p} ({host})")
            }
        }
        _ => host,
    }
}

/// "1-3, 5" -> [1,2,3,5]. None when it makes no sense or goes past the last page.
pub fn parse_pages(s: &str, count: u32) -> Option<Vec<u32>> {
    let mut out = vec![];
    for part in s.split([',', ' ']).filter(|p| !p.is_empty()) {
        let (a, b) = match part.split_once('-') {
            Some((a, "")) => (a.parse().ok()?, count),
            Some((a, b)) => (a.parse().ok()?, b.parse().ok()?),
            None => {
                let n: u32 = part.parse().ok()?;
                (n, n)
            }
        };
        if a == 0 || b > count || a > b {
            return None;
        }
        for n in a..=b {
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    (!out.is_empty()).then_some(out)
}
