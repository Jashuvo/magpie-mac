//! Names of web pages, for people who switch that on. Decides which links may be asked about at all, and
//! finds the name in what comes back.

/// The address to ask for a page's name, or nothing when asking could do harm: opening a private link can
/// use it up, and addresses inside a home or office are nobody else's business.
pub fn may_ask(url: &str) -> Option<String> {
    let u = url.trim();
    if u.len() > 1500 || u.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\\') {
        return None;
    }
    let low = u.to_ascii_lowercase();
    let start = if low.starts_with("https://") { 8 } else if low.starts_with("http://") { 7 } else { return None };
    let u = u.split('#').next().unwrap_or(u);
    let rest = u.get(start..)?;
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(end);
    // A name and password in the address, or a port of its own.
    if host.contains(['@', ':', '[', '%']) || !public_host(&host.to_ascii_lowercase()) || secret(tail) {
        return None;
    }
    Some(u.to_string())
}

fn public_host(h: &str) -> bool {
    let h = h.trim_end_matches('.');
    let Some((_, end)) = h.rsplit_once('.') else { return false };
    const INSIDE: [&str; 12] = ["local", "localhost", "internal", "intranet", "lan", "home", "corp", "private", "test", "invalid", "example", "onion"];
    !INSIDE.contains(&end) && !end.is_empty() && !end.bytes().all(|b| b.is_ascii_digit()) && !h.ends_with(".home.arpa")
}

/// Whether the part after the host looks like it opens something only its owner should.
fn secret(tail: &str) -> bool {
    const WORDS: [&str; 34] = [
        "token", "key", "code", "sig", "signature", "auth", "oauth", "password", "passwd", "pwd", "reset", "invite", "invitation", "magic", "session", "sid", "secret", "unsubscribe", "confirm",
        "confirmation", "verify", "verification", "activate", "login", "signin", "logout", "sso", "otp", "ticket", "claim", "accept", "approve", "delete", "cancel",
    ];
    tail.split(['/', '?', '&', '=', ';', '-', '_', '.', '+', '~', ',', ':', '!']).any(|w| WORDS.contains(&w.to_ascii_lowercase().as_str()))
        || tail.split(['/', '?', '&', '=', '-', '.', '+', '~', ',', ':', '_']).any(|p| {
            // Long runs of mixed letters and digits are nearly always made to be hard to guess.
            p.len() >= 20 && p.bytes().any(|b| b.is_ascii_digit()) && p.bytes().any(|b| b.is_ascii_alphabetic()) && !p.contains('%')
        })
}

/// The name a page gives itself.
pub fn title_in(page: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(page);
    // Pages in an older alphabet would come out as nonsense.
    if s.chars().take(200_000).filter(|c| *c == '\u{FFFD}').count() > 8 {
        return None;
    }
    let low = s.to_ascii_lowercase();
    let meta = || {
        let mut from = 0;
        while let Some(at) = low[from..].find("<meta").map(|p| p + from) {
            let end = low[at..].find('>').map_or(low.len(), |e| at + e);
            if low[at..end].contains("og:title") {
                return attr(&s[at..end], &low[at..end], "content").and_then(clean);
            }
            from = end;
        }
        None
    };
    let title = || {
        let at = low.find("<title")?;
        let open = at + low[at..].find('>')? + 1;
        let end = open + low[open..].find("</title")?;
        clean(s[open..end].to_string())
    };
    title().or_else(meta)
}

fn attr(s: &str, low: &str, name: &str) -> Option<String> {
    let at = low.find(&format!("{name}="))? + name.len() + 1;
    let q = s[at..].chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let v = &s[at + 1..];
    Some(v[..v.find(q)?].to_string())
}

fn clean(t: String) -> Option<String> {
    let t = unescape(&t).split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = t.chars().filter(|c| !c.is_control()).take(160).collect();
    // What a guarded page says instead of its name.
    let refused = ["just a moment...", "attention required! | cloudflare", "access denied", "403 forbidden", "404 not found", "are you a robot?", "error"];
    (!short.is_empty() && !refused.contains(&short.to_lowercase().as_str())).then_some(short)
}

fn unescape(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let c = end.and_then(|e| {
            let n = &rest[1..e];
            match n {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "ndash" => Some('\u{2013}'),
                "mdash" => Some('\u{2014}'),
                "hellip" => Some('\u{2026}'),
                "rsquo" => Some('\u{2019}'),
                "lsquo" => Some('\u{2018}'),
                "rdquo" => Some('\u{201D}'),
                "ldquo" => Some('\u{201C}'),
                "middot" => Some('\u{B7}'),
                "bull" => Some('\u{2022}'),
                "laquo" => Some('\u{AB}'),
                "raquo" => Some('\u{BB}'),
                _ => {
                    let d = n.strip_prefix('#')?;
                    let v = match d.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16),
                        None => d.parse(),
                    };
                    char::from_u32(v.ok()?)
                }
            }
            .map(|c| (c, e))
        });
        match c {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}
