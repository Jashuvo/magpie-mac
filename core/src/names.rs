//! Names a person would use, for files and links whose own names were made up by a machine. Only for
//! showing and finding: what is pasted never changes, and the real name stays in the pane beside the list.
use crate::model::{file_name, has_ext, Item, Kind, IMAGE_EXT};
use crate::transforms::percent_decode;

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const FILM: &[&str] = &["mp4", "mov", "m4v", "webm", "mkv", "avi", "3gp"];
const SOUND: &[&str] = &["mp3", "m4a", "ogg", "oga", "opus", "wav", "aac", "flac"];

/// The friendly name of an entry, when its own one says little.
pub fn friendly(it: &Item) -> Option<String> {
    match (&it.files[..], it.kind) {
        ([f], Kind::Files) => file(file_name(f)),
        (_, Kind::Link) => link(it.text.trim().lines().next().unwrap_or("").trim()),
        _ => None,
    }
}

/// "photo_2025-12-30_18-22-10.jpg" -> "Telegram photo, 30 Dec 2025, 6:22 PM"
pub fn file(name: &str) -> Option<String> {
    let stem = name.rsplit_once('.').map_or(name, |x| x.0);
    let low = stem.to_ascii_lowercase();
    let sort = if has_ext(name, IMAGE_EXT) {
        "photo"
    } else if has_ext(name, FILM) {
        "video"
    } else if has_ext(name, SOUND) {
        "sound"
    } else {
        "file"
    };
    let when = |s: &str| moment(s).map_or(String::new(), |m| format!(", {m}"));
    // Telegram: photo_2025-12-30_18-22-10.jpg, telegram-cloud-photo-size-5-60…-y.jpg
    for (start, what) in [("photo_", "photo"), ("video_", "video"), ("audio_", "voice message"), ("document_", "file")] {
        if let (true, Some(m)) = (low.starts_with(start), moment(&low)) {
            return Some(format!("Telegram {what}, {m}"));
        }
    }
    if low.starts_with("telegram-cloud-") || low.starts_with("telegram-peer-") {
        return Some(format!("Telegram {sort}"));
    }
    // WhatsApp: "WhatsApp Image 2025-12-30 at 18.22.10.jpeg", IMG-20251230-WA0007.jpg
    if let Some(rest) = low.strip_prefix("whatsapp ") {
        let what = match rest.split(' ').next().unwrap_or("") {
            "image" => "photo",
            "video" => "video",
            "audio" | "ptt" => "voice message",
            _ => "file",
        };
        return moment(&low).map(|m| format!("WhatsApp {what}, {m}"));
    }
    if low.contains("-wa") && stem.len() >= 15 {
        let what = match low.get(..4).unwrap_or("") {
            "img-" => Some("photo"),
            "vid-" => Some("video"),
            "ptt-" | "aud-" => Some("voice message"),
            "doc-" => Some("file"),
            "stk-" => Some("sticker"),
            _ => None,
        };
        if let (Some(w), Some(m)) = (what, moment(&low)) {
            return Some(format!("WhatsApp {w}, {m}"));
        }
    }
    // Pictures and films of the screen, from macOS, Android and the usual helpers.
    for (start, what) in [
        ("screenshot", "Screenshot"), ("screen shot", "Screenshot"), ("cleanshot", "Screenshot"), ("scr-", "Screenshot"),
        ("screen recording", "Screen recording"), ("screen_recording", "Screen recording"), ("simulator screen", "Simulator screenshot"),
    ] {
        if let (true, Some(m)) = (low.starts_with(start), moment(&low)) {
            return Some(format!("{what}, {m}"));
        }
    }
    if low.starts_with("fb_img_") {
        return Some("Facebook photo".into());
    }
    if low.starts_with("received_") && low[9..].bytes().all(|b| b.is_ascii_digit()) {
        return Some(format!("Messenger {sort}"));
    }
    for (start, what) in [("img_", "Photo"), ("vid_", "Video"), ("mvimg_", "Photo")] {
        if low.starts_with(start) && low.len() >= start.len() + 8 {
            if let Some(m) = moment(&low) {
                return Some(format!("{what}, {m}"));
            }
        }
    }
    // Only a machine names things like this.
    let bare = low.trim_end_matches(|c: char| c == ')' || c == '(' || c == ' ' || c.is_ascii_digit());
    if is_id(stem) || (bare.len() >= 32 && is_id(bare)) {
        let what = match sort {
            "photo" => "Picture",
            "video" => "Video",
            "sound" => "Sound",
            _ => "File",
        };
        return Some(format!("{what}{}", when(&low)));
    }
    None
}

/// Whether a piece of text is a code rather than a name: long, one word, and digits mixed into it.
pub fn is_id(s: &str) -> bool {
    let n = s.len();
    if n < 8 || !s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'=')) {
        return false;
    }
    let digits = s.bytes().filter(u8::is_ascii_digit).count();
    let letters = s.bytes().filter(u8::is_ascii_alphabetic).count();
    if letters == 0 {
        return n >= 12 && digits >= 12;
    }
    let hex = s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    if hex && digits >= 4 && n >= 16 {
        return true;
    }
    // Words come in one case or start with a capital. Codes change case and slip digits in anywhere.
    let mut turns = 0;
    for part in s.split(['-', '_', '=']) {
        let b = part.as_bytes();
        for w in b.windows(2) {
            let digit = w[0].is_ascii_digit() != w[1].is_ascii_digit();
            let up = w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase();
            turns += (digit || up) as usize;
        }
    }
    turns >= 4 || (turns >= 2 && digits >= 1 && n >= 10 && !s.contains(['-', '_'])) || (n >= 10 && turns * 3 >= n && digits > 0)
}

/// The day and time in a file's name, however they are written.
fn moment(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let num = |i: usize, n: usize| -> Option<u32> {
        let t = b.get(i..i + n)?;
        t.iter().all(u8::is_ascii_digit).then(|| t.iter().fold(0, |v, d| v * 10 + (d - b'0') as u32))
    };
    for i in 0..b.len() {
        if i > 0 && b[i - 1].is_ascii_digit() {
            continue;
        }
        let Some(y) = num(i, 4).filter(|y| (2000..2100).contains(y)) else { continue };
        let dashed = matches!(b.get(i + 4), Some(b'-' | b'.' | b'_'));
        let (m, d, end) = if dashed { (num(i + 5, 2), num(i + 8, 2), i + 10) } else { (num(i + 4, 2), num(i + 6, 2), i + 8) };
        let (Some(m), Some(d)) = (m, d) else { continue };
        if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
            continue;
        }
        let day = format!("{d} {} {y}", MONTHS[m as usize - 1]);
        return Some(match clock(&s[end..]) {
            Some(t) => format!("{day}, {t}"),
            None => day,
        });
    }
    None
}

/// "_18-22-10", " at 6.22.10 PM", "-182210" -> "6:22 PM"
fn clock(s: &str) -> Option<String> {
    let from = s.find(|c: char| c.is_ascii_digit())?;
    // Only right after the day. Further along, digits are something else.
    if !matches!(s[..from].trim_matches([' ', '-', '_', '.', ',']), "" | "at" | "t") || from > 4 {
        return None;
    }
    let rest = &s[from..];
    let run = rest.bytes().take_while(u8::is_ascii_digit).count();
    let two = |t: &str| t.get(..2).filter(|t| t.bytes().all(|b| b.is_ascii_digit())).and_then(|t| t.parse::<u32>().ok());
    let (h, m) = if run >= 4 {
        (two(rest)?, two(&rest[2..])?)
    } else {
        if !matches!(rest.as_bytes().get(run), Some(b'-' | b'.' | b':' | b'_')) {
            return None;
        }
        (rest[..run].parse().ok()?, two(rest.get(run + 1..)?)?)
    };
    if h > 23 || m > 59 {
        return None;
    }
    let (am, pm) = (rest.contains("am"), rest.contains("pm"));
    let h = if pm && h < 12 { h + 12 } else if am && h == 12 { 0 } else { h };
    Some(format!("{}:{m:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" }))
}

/// "https://youtu.be/dQw4w9WgXcQ" -> "YouTube video"
pub fn link(u: &str) -> Option<String> {
    let rest = u.split_once("://").map_or(u, |x| x.1);
    let (path, query) = rest.split_once('?').unwrap_or((rest.split('#').next().unwrap_or(rest), ""));
    let query = query.split('#').next().unwrap_or("");
    let mut p = path.split('/');
    let host = p.next().unwrap_or("").to_ascii_lowercase();
    let host = host.trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("mobile.");
    let p: Vec<&str> = p.filter(|x| !x.is_empty()).collect();
    let at = |i: usize| p.get(i).copied().unwrap_or("");
    let ask = |k: &str| {
        query.split('&').find_map(|q| q.split_once('=').filter(|x| x.0 == k).map(|x| x.1)).map(|v| percent_decode(&v.replace('+', " ")).trim().to_string()).filter(|v| !v.is_empty())
    };
    let words = |s: &str| percent_decode(s).replace(['-', '_', '+'], " ").trim().to_string();
    let who = |s: &str| format!("@{}", s.trim_start_matches('@'));
    let some = |s: &str| Some(s.to_string());
    match host {
        "youtu.be" if !at(0).is_empty() => some("YouTube video"),
        "youtube.com" | "music.youtube.com" => match at(0) {
            "watch" | "live" | "embed" => some(if host.starts_with("music") { "Song on YouTube Music" } else { "YouTube video" }),
            "shorts" => some("YouTube Short"),
            "playlist" => some("YouTube playlist"),
            "results" => ask("search_query").map(|q| format!("YouTube search: {q}")),
            a if a.starts_with('@') => Some(format!("{} on YouTube", who(a))),
            "channel" | "c" | "user" => some("YouTube channel"),
            _ => None,
        },
        "docs.google.com" => some(match at(0) {
            "document" => "Google Doc",
            "spreadsheets" => "Google Sheet",
            "presentation" => "Google Slides",
            "forms" => "Google Form",
            _ => return None,
        }),
        "forms.gle" => some("Google Form"),
        "drive.google.com" => some(if p.contains(&"folders") { "Google Drive folder" } else if p.contains(&"d") || !query.is_empty() { "Google Drive file" } else { return None }),
        "meet.google.com" if at(0).len() >= 10 => Some(format!("Google Meet, {}", at(0))),
        "maps.app.goo.gl" => some("Place on Google Maps"),
        "google.com" => match at(0) {
            "search" => ask("q").map(|q| format!("Google search: {q}")),
            "maps" if at(1) == "place" && !at(2).is_empty() => Some(format!("{} on Google Maps", words(at(2)))),
            "maps" if at(1) == "dir" => some("Directions on Google Maps"),
            "maps" => some("Google Maps"),
            _ => None,
        },
        h if (h == "zoom.us" || h.ends_with(".zoom.us")) && matches!(at(0), "j" | "my" | "s") => Some(if at(0) == "my" { format!("Zoom room, {}", at(1)) } else { format!("Zoom meeting {}", at(1)) }),
        "github.com" if p.len() >= 2 => {
            let repo = format!("{}/{}", at(0), at(1).trim_end_matches(".git"));
            Some(match at(2) {
                "pull" if !at(3).is_empty() => format!("{repo}, pull request {}", at(3)),
                "issues" if !at(3).is_empty() => format!("{repo}, issue {}", at(3)),
                "commit" => format!("{repo}, commit {}", at(3).get(..7).unwrap_or(at(3))),
                "blob" => format!("{} in {repo}", p.last().unwrap_or(&"")),
                _ => format!("{repo} on GitHub"),
            })
        }
        "facebook.com" | "fb.com" | "fb.watch" | "web.facebook.com" => {
            let has = |w: &str| p.contains(&w);
            if host == "fb.watch" || has("videos") || at(0) == "watch" || (at(0) == "share" && at(1) == "v") {
                some("Facebook video")
            } else if at(0) == "reel" || (at(0) == "share" && at(1) == "r") {
                some("Facebook reel")
            } else if has("posts") || has("permalink") || at(0).starts_with("permalink.php") || at(0).starts_with("story.php") || at(0) == "share" {
                some("Facebook post")
            } else if at(0).starts_with("photo") || has("photos") {
                some("Facebook photo")
            } else if at(0) == "groups" {
                some("Facebook group")
            } else if at(0) == "marketplace" {
                some("Facebook Marketplace")
            } else if at(0) == "events" {
                some("Facebook event")
            } else if at(0).starts_with("profile.php") {
                some("Facebook profile")
            } else {
                None
            }
        }
        "instagram.com" => match at(0) {
            "p" => some("Instagram post"),
            "reel" | "reels" => some("Instagram reel"),
            "stories" => Some(format!("Instagram story of {}", who(at(1)))),
            "" | "explore" | "accounts" => None,
            a => Some(format!("{} on Instagram", who(a))),
        },
        "x.com" | "twitter.com" => match (at(0), at(1)) {
            ("", _) | ("home" | "i" | "search", _) => None,
            (a, "status") => Some(format!("Post by {} on X", who(a))),
            (a, "") => Some(format!("{} on X", who(a))),
            _ => None,
        },
        "tiktok.com" | "vm.tiktok.com" | "vt.tiktok.com" => {
            if at(0).starts_with('@') {
                Some(if at(1) == "video" { format!("TikTok by {}", who(at(0))) } else { format!("{} on TikTok", who(at(0))) })
            } else {
                (!at(0).is_empty()).then(|| "TikTok".into())
            }
        }
        "reddit.com" | "old.reddit.com" if at(0) == "r" => Some(match (at(2), at(4)) {
            ("comments", t) if !t.is_empty() => format!("{} (r/{})", words(t), at(1)),
            _ => format!("r/{} on Reddit", at(1)),
        }),
        "linkedin.com" => match at(0) {
            "in" => Some(format!("{} on LinkedIn", words(at(1)))),
            "posts" | "feed" => some("LinkedIn post"),
            "jobs" => some("Job on LinkedIn"),
            _ => None,
        },
        "open.spotify.com" => some(match p.iter().find(|x| !x.starts_with("intl")).copied().unwrap_or("") {
            "track" => "Song on Spotify",
            "album" => "Album on Spotify",
            "playlist" => "Spotify playlist",
            "episode" | "show" => "Podcast on Spotify",
            "artist" => "Artist on Spotify",
            _ => return None,
        }),
        "t.me" | "telegram.me" => match at(0) {
            "" => None,
            a if a.starts_with('+') || a == "joinchat" => some("Telegram group invite"),
            "c" => some("Telegram message"),
            a => Some(format!("{} on Telegram", who(a))),
        },
        "wa.me" | "api.whatsapp.com" => some("WhatsApp chat"),
        "chat.whatsapp.com" => some("WhatsApp group invite"),
        "claude.ai" => some(match at(0) {
            "chat" | "share" => "Claude chat",
            "artifact" | "public" => "Claude artifact",
            "project" => "Claude project",
            _ => return None,
        }),
        "chatgpt.com" | "chat.openai.com" => some(match at(0) {
            "c" | "share" => "ChatGPT chat",
            "g" => "Custom GPT",
            _ => return None,
        }),
        "figma.com" if p.len() >= 3 => Some(format!("{} on Figma", words(at(2)))),
        _ => None,
    }
}
