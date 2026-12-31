//! What each screen shows, as plain data. The Mac side turns it into Apple's own controls, so everything
//! that can be right or wrong about a screen's words and order is tested here.
pub mod list;
pub mod page;
pub mod window;

/// Names of Apple's own symbols (SF Symbols). All of them come with macOS 14 or earlier.
pub mod sym {
    use crate::model::*;

    pub const ALL_KINDS: &str = "tray.full";
    pub const PIN: &str = "pin.fill";
    pub const UNPIN: &str = "pin.slash";
    pub const PIN_OPEN: &str = "pin";
    pub const NOTE: &str = "note.text";
    pub const FOLDER: &str = "folder";
    pub const ADD: &str = "plus.circle";
    pub const FIND: &str = "magnifyingglass";
    pub const LOCK: &str = "lock.fill";
    pub const COPY: &str = "doc.on.doc";
    pub const OPEN: &str = "arrow.up.forward.app";
    pub const DELETE: &str = "trash";
    pub const LOOK: &str = "eye";
    pub const CHANGE: &str = "wand.and.stars";
    pub const PICK: &str = "text.badge.checkmark";
    pub const PAGES: &str = "doc.on.clipboard";
    pub const GOOD: &str = "checkmark.circle.fill";
    pub const WARN: &str = "exclamationmark.triangle.fill";
    pub const BAD: &str = "xmark.circle.fill";
    pub const TODO: &str = "circle.dashed";
    pub const GEAR: &str = "gearshape";
    pub const LIST: &str = "list.bullet.rectangle";
    pub const KEYS: &str = "keyboard";
    pub const CLOCK: &str = "clock.arrow.circlepath";
    pub const HAND: &str = "hand.raised";
    pub const ONE_BY_ONE: &str = "text.line.first.and.arrowtriangle.forward";
    pub const APP: &str = "app.dashed";
    pub const MINUS: &str = "minus.circle";

    /// Everything above and below, for the check that looks whether this Mac has them.
    pub const ALL: &[&str] = &[
        ALL_KINDS, PIN, UNPIN, PIN_OPEN, NOTE, FOLDER, ADD, FIND, LOCK, COPY, OPEN, DELETE, LOOK, CHANGE, PICK, PAGES, GOOD, WARN, BAD, TODO, GEAR, LIST, KEYS, CLOCK, HAND, ONE_BY_ONE, APP, MINUS,
        "text.alignleft", "link", "photo", "chevron.left.forwardslash.chevron.right", "doc", "doc.richtext", "paintpalette", "envelope", "number", "film", "square.stack",
    ];

    pub fn shelf(s: Option<Shelf>) -> &'static str {
        match s {
            None => ALL_KINDS,
            Some(Shelf::Text) => "text.alignleft",
            Some(Shelf::Links) => "link",
            Some(Shelf::Images) => "photo",
            Some(Shelf::Code) => "chevron.left.forwardslash.chevron.right",
            Some(Shelf::Files) => "doc",
            Some(Shelf::Pdfs) => "doc.richtext",
            Some(Shelf::Colors) => "paintpalette",
            Some(Shelf::Emails) => "envelope",
            Some(Shelf::Numbers) => "number",
            Some(Shelf::Media) => "film",
            Some(Shelf::Groups) => "square.stack",
        }
    }

    pub fn item(it: &Item) -> &'static str {
        match it.kind {
            Kind::Text => "text.alignleft",
            Kind::Code => "chevron.left.forwardslash.chevron.right",
            Kind::Link => "link",
            Kind::Email => "envelope",
            Kind::Color => "paintpalette",
            Kind::Image => "photo",
            Kind::Pdf => "doc.richtext",
            Kind::Files if Shelf::Media.has(it) => "film",
            Kind::Files if it.files.len() > 1 => COPY,
            Kind::Files if it.is_image_file() => "photo",
            Kind::Files if it.is_pdf_file() => "doc.richtext",
            Kind::Files => "doc",
            Kind::Group => "square.stack",
            Kind::Number => "number",
        }
    }
}
