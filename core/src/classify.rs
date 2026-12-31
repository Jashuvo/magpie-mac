//! Decides what kind of text something is.
use crate::color::Rgba;
use crate::model::{clip, Kind};

/// Goes up when the rules below change, so entries kept by an older version are sorted again.
pub const RULES: u32 = 2;

pub fn classify(text: &str) -> Kind {
    let t = text.trim();
    if t.is_empty() {
        return Kind::Text;
    }
    // "#1234" is far more often a ticket or order number than a colour.
    let ticket = t.strip_prefix('#').is_some_and(|d| matches!(d.len(), 4 | 8) && d.bytes().all(|b| b.is_ascii_digit()));
    if t.len() <= 64 && !ticket && Rgba::parse(t).is_some() {
        return Kind::Color;
    }
    if all_links(t) {
        return Kind::Link;
    }
    if is_email(t) {
        return Kind::Email;
    }
    if is_number(t) {
        return Kind::Number;
    }
    if looks_like_code(t) {
        return Kind::Code;
    }
    Kind::Text
}

/// One link, or a list with nothing but links, one to a line.
fn all_links(t: &str) -> bool {
    t.len() < 64 * 1024 && t.lines().filter(|l| !l.trim().is_empty()).all(|l| is_link(l.trim()))
}

pub fn is_link(t: &str) -> bool {
    if t.len() > 8192 || t.chars().any(char::is_whitespace) {
        return false;
    }
    let l = t.to_ascii_lowercase();
    for p in ["http://", "https://", "ftp://", "file://"] {
        if let Some(rest) = l.strip_prefix(p) {
            return !rest.is_empty();
        }
    }
    // An address without its https://, such as prothomalo.com/bangladesh. Only well-known endings count,
    // since main.rs and notes.txt look just the same.
    let host = l.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    let parts: Vec<&str> = host.split('.').collect();
    let ok = |p: &&str| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !p.starts_with('-') && !p.ends_with('-');
    if parts.len() < 2 || !parts.iter().all(ok) || parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit())) {
        return false;
    }
    if parts[0] == "www" {
        return parts.len() >= 3;
    }
    const ENDS: &[&str] = &["com", "org", "net", "edu", "gov", "info", "io", "dev", "app", "ai", "co", "bd", "uk", "us", "ca", "au", "de", "fr", "eu", "jp", "tv", "news", "xyz", "site", "online", "shop", "store", "blog", "gg", "to"];
    let end = parts[parts.len() - 1];
    ENDS.contains(&end) && !(matches!(end, "app" | "co" | "to" | "de" | "us") && parts.len() == 2 && !l.contains('/') && t.chars().any(|c| c.is_ascii_uppercase()))
}

pub fn is_email(t: &str) -> bool {
    let t = t.strip_prefix("mailto:").unwrap_or(t);
    let Some((user, host)) = t.split_once('@') else { return false };
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "._%+-".contains(c));
    ok(user) && ok(host) && host.contains('.') && !host.starts_with('.') && !host.ends_with('.') && t.len() < 255
}

/// Phone numbers, prices, dates and codes made of digits, in any script: 1,250.00, ৳ ১,২৫০, +880 1712-345678.
/// Columns of them, as copied from a spreadsheet, count too.
pub fn is_number(t: &str) -> bool {
    if t.len() > 4000 {
        return false;
    }
    let mut lines = 0;
    for l in t.lines().map(str::trim).filter(|l| !l.is_empty()) {
        lines += 1;
        let mut digits = 0;
        let mut word = String::new();
        let mut words: Vec<String> = vec![];
        for c in l.chars() {
            if c.is_numeric() {
                digits += 1;
            }
            if c.is_alphabetic() {
                word.push(c.to_ascii_lowercase());
                continue;
            }
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            if !(c.is_numeric() || c.is_whitespace() || "+-−–.,:/()%#*=$€£¥₹৳'’".contains(c)) {
                return false;
            }
        }
        if !word.is_empty() {
            words.push(word);
        }
        const UNITS: &[&str] = &["bdt", "usd", "eur", "gbp", "inr", "tk", "rs", "am", "pm", "টাকা", "kg", "g", "km", "cm", "mm", "m", "gb", "mb", "kb", "ext", "x"];
        if digits == 0 || words.len() > 2 || !words.iter().all(|w| UNITS.contains(&w.as_str())) {
            return false;
        }
    }
    lines > 0
}

/// A score from cheap signs of code. Prose rarely ends lines in ; or { and rarely indents.
pub fn looks_like_code(t: &str) -> bool {
    let head = clip(t, 6000);
    let lines: Vec<&str> = head.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return false;
    }
    if t.len() < 6000 && is_json(head) {
        return true;
    }
    let first = lines[0].trim();
    if first.starts_with("#!") || first.starts_with("<?xml") || first.to_ascii_lowercase().starts_with("<!doctype") {
        return true;
    }
    let mut score = 0f32;
    let mut comments = 0;
    for l in &lines {
        let s = l.trim();
        // What is inside a comment or quotes is often prose, in Bangla as well as English.
        if s.starts_with("//") || s.starts_with("# ") || s.starts_with("/*") || s.starts_with("* ") || s.starts_with("-- ") {
            comments += 1;
            continue;
        }
        let tag = s.starts_with('<') && s.ends_with('>') && s[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!');
        if s.ends_with([';', '{', '}']) || s.ends_with(");") || s.ends_with("=>") || s.ends_with("],") || s.ends_with("},") || tag {
            score += 1.0;
        }
        if l.starts_with("    ") || l.starts_with('\t') || (l.starts_with("  ") && !l.trim_start().starts_with(['-', '•', '*'])) {
            score += 0.4;
        }
        if s.ends_with(':') && ["def ", "class ", "if ", "for ", "while ", "elif ", "else", "try", "except", "with "].iter().any(|p| s.starts_with(p)) {
            score += 1.0;
        }
        const START: &[&str] = &[
            "def ", "class ", "import ", "from ", "fn ", "pub ", "let ", "const ", "var ", "val ", "func ", "function ", "return ", "enum ", "struct ", "impl ", "type ", "interface ",
            "#include", "#define", "SELECT ", "INSERT ", "UPDATE ", "DELETE FROM ", "CREATE ", "ALTER ", "WHERE ", "FROM ", "package ", "using ", "public ", "private ", "async ", "export ", "await ", "</", "<div",
            "git ", "npm ", "npx ", "pnpm ", "yarn ", "pip ", "pip3 ", "python3 ", "node ", "cargo ", "curl ", "sudo ", "brew ", "cd ", "ls ", "mkdir ", "chmod ", "ssh ", "docker ", "kubectl ", "adb ", "flutter ", "$ ", "@media", "@import", "if (", "for (", "while (", "switch (", "} else",
        ];
        if START.iter().any(|p| s.starts_with(p)) && !(s.ends_with(['.', '?', '!']) && s.contains(' ')) {
            // "from here on" is prose; "from x import y" is not.
            let words = s.split_whitespace().count();
            let prose = (s.starts_with("from ") && !s.contains(" import "))
                || (s.starts_with("return ") && !s.ends_with(';') && words > 4)
                || (s.starts_with("let ") && !s.contains('='))
                || (s.starts_with("type ") && !s.contains(['=', '{']))
                || ((s.starts_with("import ") || s.starts_with("public ") || s.starts_with("private ") || s.starts_with("package ") || s.starts_with("export ") || s.starts_with("using ")) && words > 3 && !s.contains(['(', '{', ';', '"', '\'', '*']) && !s.contains(" as "))
                || (s.starts_with("class ") && !s.ends_with([':', '{']) && words > 3)
                || (s.starts_with("node ") && !s.contains(['.', '-', '/']))
                || (s.starts_with("cd ") && words > 3 && !s.contains(['/', '&', ';']));
            if !prose {
                score += 1.0;
            }
        }
        const HAS: &[&str] = &["()", "->", "=>", "==", "!=", "&&", "||", "+=", "::", "</", "/>", " = ", "${", "\": ", " --"];
        score += 0.35 * HAS.iter().filter(|p| s.contains(**p)).count().min(3) as f32;
    }
    let n = lines.len() - comments;
    if n == 0 {
        // Nothing but comments: code only when they are the kind that prose never starts with.
        return lines.iter().all(|l| l.trim().starts_with("//") || l.trim().starts_with("/*"));
    }
    let per = score / n as f32;
    if n == 1 {
        per >= 1.0
    } else {
        per >= 0.55
    }
}

pub fn is_json(t: &str) -> bool {
    let t = t.trim();
    let b = t.as_bytes();
    if b.len() < 2 || !matches!((b[0], b[b.len() - 1]), (b'{', b'}') | (b'[', b']')) {
        return false;
    }
    serde_json::from_str::<serde_json::Value>(t).is_ok()
}
