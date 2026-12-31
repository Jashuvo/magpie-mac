//! What one clipboard entry is.
use serde::{Deserialize, Serialize};

pub type ItemId = u64;
pub type BlobId = u64;
/// Milliseconds since 1970.
pub type Ms = i64;

/// Text up to this many bytes stays in the index, so it can be searched and shown at once.
pub const INLINE_TEXT: usize = 16 * 1024;

pub mod uti {
    pub const TEXT: &str = "public.utf8-plain-text";
    pub const HTML: &str = "public.html";
    pub const RTF: &str = "public.rtf";
    pub const RTFD: &str = "com.apple.flat-rtfd";
    pub const PNG: &str = "public.png";
    pub const TIFF: &str = "public.tiff";
    pub const JPEG: &str = "public.jpeg";
    pub const GIF: &str = "com.compuserve.gif";
    pub const PDF: &str = "com.adobe.pdf";
    pub const FILE_URL: &str = "public.file-url";
    pub const URL: &str = "public.url";
    /// Marks what we put on the clipboard ourselves, so we never record it twice.
    pub const OWN: &str = "app.magpie.own";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Text,
    Code,
    Link,
    Email,
    Color,
    Image,
    Pdf,
    Files,
    Group,
    /// Digits with what goes around them: a phone number, a price, a date, a code.
    Number,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Text => "Text",
            Kind::Code => "Code",
            Kind::Link => "Link",
            Kind::Email => "Email",
            Kind::Color => "Color",
            Kind::Image => "Image",
            Kind::Pdf => "PDF",
            Kind::Files => "File",
            Kind::Group => "Group",
            Kind::Number => "Number",
        }
    }
    pub fn is_textual(self) -> bool {
        matches!(self, Kind::Text | Kind::Code | Kind::Link | Kind::Email | Kind::Color | Kind::Number)
    }
}

/// One stored form of an entry (rich text, picture, ...). The bytes live in their own encrypted file.
#[derive(Clone, Debug, PartialEq, Hash, Serialize, Deserialize)]
pub struct Rep {
    pub uti: String,
    pub blob: BlobId,
    pub len: u64,
}

#[derive(Clone, Debug, PartialEq, Hash, Serialize, Deserialize)]
pub struct Item {
    pub id: ItemId,
    pub created: Ms,
    /// Last copied or pasted; the list is ordered by this.
    pub used: Ms,
    pub kind: Kind,
    pub title: String,
    /// Plain text, whole when it is short, otherwise its first part (the rest is in `text_blob`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_blob: Option<BlobId>,
    #[serde(default)]
    pub text_len: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app_id: String,
    #[serde(default)]
    pub pinned: bool,
    /// Bit n set = filed in collection n (1 is Work, 2 is Personal, ...). Collection 0, All, needs no bit.
    #[serde(default)]
    pub filed: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reps: Vec<Rep>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixels: Option<(u32, u32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<BlobId>,
    /// Text read out of a picture or PDF, kept once found, so it can be searched too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found_text: Option<String>,
    /// The person's own words about it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The name of the page a link leads to, when the browser or the site gave one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub page: String,
    /// How large the copied files are together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<Item>,
    /// Fingerprint of the content, to spot the same thing copied twice.
    pub hash: u64,
    pub bytes: u64,
}

impl Item {
    pub fn blank(kind: Kind, now: Ms) -> Item {
        Item {
            id: 0, created: now, used: now, kind, title: String::new(), text: String::new(), text_blob: None, text_len: 0, app: String::new(), app_id: String::new(), pinned: false, filed: 0,
            reps: vec![], files: vec![], pixels: None, pages: None, thumb: None, found_text: None, note: String::new(), page: String::new(), weight: None, members: vec![], hash: 0, bytes: 0,
        }
    }
    pub fn blobs(&self, out: &mut Vec<BlobId>) {
        out.extend(self.reps.iter().map(|r| r.blob));
        out.extend(self.text_blob);
        out.extend(self.thumb);
        for m in &self.members {
            m.blobs(out);
        }
    }
    pub fn rep(&self, uti: &str) -> Option<&Rep> {
        self.reps.iter().find(|r| r.uti == uti)
    }
    pub fn is_image_file(&self) -> bool {
        self.files.len() == 1 && has_ext(&self.files[0], IMAGE_EXT)
    }
    pub fn is_pdf_file(&self) -> bool {
        self.files.len() == 1 && has_ext(&self.files[0], &["pdf"])
    }
}

/// The kinds the history sorts itself into. One entry can be on two: a picture file is an image and a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shelf {
    Text,
    Links,
    Images,
    Code,
    Files,
    Pdfs,
    Colors,
    Emails,
    Numbers,
    Media,
    Groups,
}

impl Shelf {
    pub const ALL: [Shelf; 11] = [Shelf::Text, Shelf::Links, Shelf::Images, Shelf::Code, Shelf::Files, Shelf::Pdfs, Shelf::Colors, Shelf::Emails, Shelf::Numbers, Shelf::Media, Shelf::Groups];
    pub fn name(self) -> &'static str {
        match self {
            Shelf::Text => "Text",
            Shelf::Links => "Links",
            Shelf::Images => "Images",
            Shelf::Code => "Code",
            Shelf::Files => "Files",
            Shelf::Pdfs => "PDFs",
            Shelf::Colors => "Colors",
            Shelf::Emails => "Emails",
            Shelf::Numbers => "Numbers",
            Shelf::Media => "Video and sound",
            Shelf::Groups => "Groups",
        }
    }
    pub fn has(self, i: &Item) -> bool {
        let files = |e: &[&str]| i.kind == Kind::Files && !i.files.is_empty() && i.files.iter().all(|f| has_ext(f, e));
        match self {
            Shelf::Text => i.kind == Kind::Text,
            Shelf::Links => i.kind == Kind::Link,
            Shelf::Images => i.kind == Kind::Image || files(IMAGE_EXT),
            Shelf::Code => i.kind == Kind::Code,
            Shelf::Files => i.kind == Kind::Files,
            Shelf::Pdfs => i.kind == Kind::Pdf || files(&["pdf"]),
            Shelf::Colors => i.kind == Kind::Color,
            Shelf::Emails => i.kind == Kind::Email,
            Shelf::Numbers => i.kind == Kind::Number,
            Shelf::Media => files(MEDIA_EXT),
            Shelf::Groups => i.kind == Kind::Group,
        }
    }
    /// How many entries are on each, leaving out the empty ones.
    pub fn counts<'a>(items: impl Iterator<Item = &'a Item>) -> Vec<(Shelf, usize)> {
        let mut n = [0usize; Shelf::ALL.len()];
        for i in items {
            for (k, s) in Shelf::ALL.iter().enumerate() {
                n[k] += s.has(i) as usize;
            }
        }
        Shelf::ALL.into_iter().zip(n).filter(|c| c.1 > 0).collect()
    }
}

pub const MEDIA_EXT: &[&str] = &["mp4", "mov", "m4v", "mkv", "avi", "webm", "mp3", "m4a", "wav", "aiff", "aif", "flac", "aac", "ogg", "opus"];
pub const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "heic", "heif", "tif", "tiff", "gif", "webp", "bmp"];

pub fn has_ext(path: &str, exts: &[&str]) -> bool {
    let name = file_name(path);
    match name.rfind('.') {
        Some(i) if i > 0 => {
            let e = name[i + 1..].to_ascii_lowercase();
            exts.contains(&e.as_str())
        }
        _ => false,
    }
}

pub fn file_name(path: &str) -> &str {
    let p = path.trim_end_matches('/');
    p.rsplit('/').next().unwrap_or(p)
}

/// What was just read from the clipboard, before it is stored.
#[derive(Clone, Debug, Default)]
pub struct NewContent {
    pub text: Option<String>,
    /// Extra forms as (uti, bytes): rich text, a picture, a PDF.
    pub reps: Vec<(String, Vec<u8>)>,
    pub files: Vec<String>,
    pub pixels: Option<(u32, u32)>,
    pub pages: Option<u32>,
    pub thumb: Option<Vec<u8>>,
    pub page: String,
    pub weight: Option<u64>,
    pub app: String,
    pub app_id: String,
}

impl NewContent {
    pub fn text(s: impl Into<String>) -> Self {
        NewContent { text: Some(s.into()), ..Default::default() }
    }
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.reps.is_empty() && self.text.as_deref().unwrap_or("").is_empty()
    }
    pub fn size(&self) -> u64 {
        self.text.as_ref().map_or(0, |t| t.len() as u64) + self.reps.iter().map(|r| r.1.len() as u64).sum::<u64>()
    }
}

/// 64-bit FNV-1a, enough to notice a repeat; equality of text is still checked by length too.
pub fn fnv(seed: u64, data: &[u8]) -> u64 {
    let mut h = seed ^ 0xcbf29ce484222325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Cuts at a character boundary at or below `max` bytes.
pub fn clip(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut i = max;
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    &s[..i]
}

/// First line with something on it, with runs of spaces closed up, for the list.
pub fn title_of(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let l = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str("  ");
        }
        out.push_str(&l);
        if out.chars().count() > 160 {
            break;
        }
    }
    out.chars().take(200).collect()
}

pub fn human_bytes(n: u64) -> String {
    let f = n as f64;
    if n == 1 {
        "1 byte".into()
    } else if n < 1000 {
        format!("{n} bytes")
    } else if f < 1e6 {
        format!("{:.0} KB", f / 1e3)
    } else if f < 1e9 {
        format!("{:.1} MB", f / 1e6)
    } else {
        format!("{:.2} GB", f / 1e9)
    }
}

pub fn ago(now: Ms, then: Ms) -> String {
    let s = (now - then).max(0) / 1000;
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86399 => format!("{} hr ago", s / 3600),
        86400..=172799 => "yesterday".into(),
        _ => format!("{} days ago", s / 86400),
    }
}
