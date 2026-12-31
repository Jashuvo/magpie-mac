//! Which keys do what. All of it can be changed, and nothing here can leave the person without a way in.
use crate::engine::{key, Mods};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::RwLock;

/// Keys held, and the one pressed with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chord {
    pub mods: Mods,
    pub code: u16,
}

/// What a key can do while the list is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Act {
    Look,
    Kind,
    Find,
    Mark,
    Plain,
    Change,
    Pick,
    Note,
    Pin,
    File,
    Group,
    OneByOne,
    Open,
    Delete,
    Undo,
    Keys,
}

impl Act {
    pub const ALL: [Act; 16] = [Act::Look, Act::Kind, Act::Find, Act::Mark, Act::Plain, Act::Change, Act::Pick, Act::Note, Act::Pin, Act::File, Act::Group, Act::OneByOne, Act::Open, Act::Delete, Act::Undo, Act::Keys];
    pub fn usual(self) -> u16 {
        use key::*;
        match self {
            Act::Look => SPACE,
            Act::Kind => T,
            Act::Find => F,
            Act::Mark => M,
            Act::Plain => A,
            Act::Change => X,
            Act::Pick => D,
            Act::Note => N,
            Act::Pin => P,
            Act::File => C,
            Act::Group => G,
            Act::OneByOne => R,
            Act::Open => O,
            Act::Delete => DELETE,
            Act::Undo => Z,
            Act::Keys => SLASH,
        }
    }
    /// One or two words, for hints and messages.
    pub fn name(self) -> &'static str {
        match self {
            Act::Look => "Look",
            Act::Kind => "Kind",
            Act::Find => "Find",
            Act::Mark => "Pick several",
            Act::Plain => "Paste plain",
            Act::Change => "Change",
            Act::Pick => "Pick out",
            Act::Note => "Note",
            Act::Pin => "Pin",
            Act::File => "File",
            Act::Group => "Group",
            Act::OneByOne => "One by one",
            Act::Open => "Open",
            Act::Delete => "Delete",
            Act::Undo => "Bring back",
            Act::Keys => "All keys",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Act::Look => "See it full size. Twice quickly keeps it floating on screen.",
            Act::Kind => "Show only links, images, code and so on. With ⇧, go back.",
            Act::Find => "Search as you type.",
            Act::Mark => "Pick this one and go on to the next. The ones you pick are pasted together.",
            Act::Plain => "Paste it now without its fonts, colours and links.",
            Act::Change => "Change it first: text from a picture, UPPERCASE, PDF pages.",
            Act::Pick => "Paste one part, like a total, a date or an email.",
            Act::Note => "Write a note on it, so you can find it by your own words.",
            Act::Pin => "Keep it near the top, or let it go.",
            Act::File => "Then 2 to 9: put it in one of your collections.",
            Act::Group => "Make the picked items into one.",
            Act::OneByOne => "Paste the picked items one at a time, where you double-click.",
            Act::Open => "Open a link in your browser, or show a file in Finder.",
            Act::Delete => "Remove it from the history.",
            Act::Undo => "Bring back what you just deleted.",
            Act::Keys => "Show what every key does.",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keys {
    /// Held and tapped to go through the history.
    pub main: Chord,
    /// Opens the list and keeps it open. Can be off.
    pub open: Option<Chord>,
    pub acts: BTreeMap<Act, u16>,
}

impl Default for Keys {
    fn default() -> Self {
        Keys {
            main: Chord { mods: Mods::CMD, code: key::V },
            open: Some(Chord { mods: Mods { cmd: true, ctrl: true, ..Mods::NONE }, code: key::V }),
            acts: Act::ALL.iter().map(|a| (*a, a.usual())).collect(),
        }
    }
}

/// What to say about a key someone wants to use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Fine,
    /// Works, but something else gives way.
    Careful(String),
    No(String),
}

/// Which key is being chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Main,
    Open,
    Act(Act),
}

/// Keys that always mean the same: moving, choosing, leaving and the number row.
fn fixed(code: u16) -> bool {
    use key::*;
    matches!(code, RETURN | ENTER | ESC | TAB | UP | DOWN | LEFT | RIGHT) || digit(code).is_some() || is_modifier(code)
}

pub fn is_modifier(code: u16) -> bool {
    matches!(code, 54..=63)
}

impl Keys {
    pub fn act(&self, code: u16) -> Option<Act> {
        if code == key::FWD_DELETE && self.code(Act::Delete) == key::DELETE {
            return Some(Act::Delete);
        }
        self.acts.iter().find(|(_, c)| **c == code).map(|(a, _)| *a)
    }
    pub fn code(&self, act: Act) -> u16 {
        self.acts.get(&act).copied().unwrap_or(act.usual())
    }
    pub fn is_usual(&self) -> bool {
        *self == Keys::default()
    }
    /// True while every key that has to be held is down.
    pub fn held(&self, m: Mods) -> bool {
        let h = self.main.mods;
        (!h.cmd || m.cmd) && (!h.opt || m.opt) && (!h.ctrl || m.ctrl) && (!h.shift || m.shift)
    }

    /// A settings file could hold anything. Whatever doesn't make sense goes back to the usual keys.
    pub fn repaired(mut self) -> Keys {
        for a in Act::ALL {
            if !self.acts.contains_key(&a) {
                // A key that came with a newer Magpie must not take one the person already uses.
                let busy = |c: &u16| *c == self.main.code || self.acts.values().any(|k| k == c);
                let free = [a.usual(), 11, 14, 32, 38, 40, 37, 4, 5].into_iter().find(|c| !busy(c)).unwrap_or(a.usual());
                self.acts.insert(a, free);
            }
        }
        let mut seen = vec![self.main.code];
        let clash = self.acts.values().any(|c| fixed(*c) || seen.contains(c) || { seen.push(*c); false });
        if clash || matches!(self.check(Slot::Main, self.main, &[]), Verdict::No(_)) {
            let open = self.open;
            self = Keys::default();
            self.open = open;
        }
        if let Some(o) = self.open {
            if matches!(self.check(Slot::Open, o, &[]), Verdict::No(_)) {
                self.open = Keys::default().open.filter(|d| *d != self.main);
            }
        }
        self
    }

    /// `taken` holds what macOS itself uses, when that is known.
    pub fn check(&self, slot: Slot, c: Chord, taken: &[Chord]) -> Verdict {
        use Verdict::*;
        let m = c.mods;
        if let Slot::Act(_) = slot {
            if fixed(c.code) {
                return No(format!("{} always does the same thing in the list. Pick another key.", name(c.code)));
            }
            return Fine;
        }
        if is_modifier(c.code) {
            return No("Press another key together with it.".into());
        }
        if !(m.cmd || m.opt || m.ctrl) {
            return No("Hold ⌘, ⌥ or ⌃ while you press a key, so ordinary typing is left alone.".into());
        }
        if fixed(c.code) || c.code == key::DELETE {
            return No(format!("{} is needed for moving about in the list. Pick another key.", name(c.code)));
        }
        let plain_cmd = m == Mods::CMD;
        if plain_cmd && matches!(c.code, key::C | key::X) {
            return No(format!("⌘{} has to stay {}, or nothing could be copied.", name(c.code), if c.code == key::C { "Copy" } else { "Cut" }));
        }
        match slot {
            Slot::Main if self.open == Some(c) => return No("That already opens the list and keeps it open.".into()),
            Slot::Open if self.main == c => return No("That is already the one you hold and tap.".into()),
            Slot::Open if plain_cmd && c.code == key::V => return No("⌘V has to stay Paste.".into()),
            _ => {}
        }
        if c.code == key::SPACE && plain_cmd {
            return Careful("⌘Space usually opens Spotlight. One of the two will stop working.".into());
        }
        if c.code == key::SPACE && m.ctrl && !m.cmd && !m.shift {
            return Careful("⌃Space usually switches the keyboard language. One of the two will stop working.".into());
        }
        if taken.contains(&c) {
            return Careful(format!("macOS already uses {} for something. One of the two will stop working.", c.text()));
        }
        if plain_cmd {
            if let Some(w) = usual_meaning(c.code) {
                return Careful(format!("⌘{} is {w} in most apps. It will open Magpie's list instead.", name(c.code)));
            }
        }
        if m.opt && !m.cmd && !m.ctrl && c.code != key::SPACE && !is_function(c.code) {
            return Careful(format!("{} also types a symbol. That symbol will need another way.", c.text()));
        }
        Fine
    }

    /// Uses a key. When it was busy, the two change places, so nothing is ever left without one.
    /// Returns what to tell the person.
    pub fn set(&mut self, slot: Slot, c: Chord, taken: &[Chord]) -> Verdict {
        let v = self.check(slot, c, taken);
        if matches!(v, Verdict::No(_)) {
            return v;
        }
        let swapped = match slot {
            Slot::Open => {
                self.open = Some(c);
                None
            }
            Slot::Main => {
                let old = self.main.code;
                self.main = c;
                let busy = self.acts.iter().find(|(_, k)| **k == c.code).map(|(a, _)| *a);
                busy.map(|a| {
                    self.acts.insert(a, old);
                    (a.name().to_string(), old)
                })
            }
            Slot::Act(a) => {
                let old = self.code(a);
                if c.code == self.main.code {
                    return Verdict::No(format!("{} is the key you tap to move on. Pick another key.", name(c.code)));
                }
                let busy = self.acts.iter().find(|(b, k)| **k == c.code && **b != a).map(|(b, _)| *b);
                self.acts.insert(a, c.code);
                busy.map(|b| {
                    self.acts.insert(b, old);
                    (b.name().to_string(), old)
                })
            }
        };
        match (v, swapped) {
            (Verdict::Fine, Some((a, k))) => Verdict::Careful(format!("They changed places: {a} is now {}.", name(k))),
            (Verdict::Careful(m), Some((a, k))) => Verdict::Careful(format!("{m} {a} is now {}.", name(k))),
            (v, None) => v,
            (v, _) => v,
        }
    }
}

fn usual_meaning(code: u16) -> Option<&'static str> {
    Some(match code {
        0 => "Select All",
        1 => "Save",
        key::Z => "Undo",
        12 => "Quit",
        13 => "Close",
        key::T => "New Tab",
        key::N => "New",
        key::F => "Find",
        key::P => "Print",
        key::O => "Open",
        46 => "Minimize",
        4 => "Hide",
        15 => "Reload",
        11 => "Bold",
        _ => return None,
    })
}

fn is_function(code: u16) -> bool {
    matches!(code, 122 | 120 | 99 | 118 | 96 | 97 | 98 | 100 | 101 | 109 | 103 | 111 | 105 | 107 | 113 | 106 | 64 | 79 | 80)
}

impl Mods {
    /// In the order macOS writes them.
    pub fn text(self) -> String {
        [(self.ctrl, '⌃'), (self.opt, '⌥'), (self.shift, '⇧'), (self.cmd, '⌘')].iter().filter(|m| m.0).map(|m| m.1).collect()
    }
}

impl Chord {
    pub fn text(self) -> String {
        format!("{}{}", self.mods.text(), name(self.code))
    }
}

/// What is printed on the keys of this keyboard, when the Mac side has told us. Otherwise the US names.
static LAYOUT: RwLock<Vec<(u16, String)>> = RwLock::new(Vec::new());

pub fn set_layout(names: Vec<(u16, String)>) {
    *LAYOUT.write().unwrap_or_else(|e| e.into_inner()) = names;
}

pub fn name(code: u16) -> String {
    let set = match code {
        key::SPACE => "Space",
        key::RETURN | key::ENTER => "⏎",
        key::TAB => "⇥",
        key::ESC => "Esc",
        key::DELETE => "⌫",
        key::FWD_DELETE => "⌦",
        key::LEFT => "←",
        key::RIGHT => "→",
        key::UP => "↑",
        key::DOWN => "↓",
        115 => "Home",
        119 => "End",
        116 => "Page Up",
        121 => "Page Down",
        122 => "F1",
        120 => "F2",
        99 => "F3",
        118 => "F4",
        96 => "F5",
        97 => "F6",
        98 => "F7",
        100 => "F8",
        101 => "F9",
        109 => "F10",
        103 => "F11",
        111 => "F12",
        105 => "F13",
        107 => "F14",
        113 => "F15",
        106 => "F16",
        64 => "F17",
        79 => "F18",
        80 => "F19",
        _ => "",
    };
    if !set.is_empty() {
        return set.into();
    }
    if let Some((_, n)) = LAYOUT.read().unwrap_or_else(|e| e.into_inner()).iter().find(|(c, _)| *c == code) {
        return n.clone();
    }
    us(code, false).map_or_else(|| format!("Key {code}"), |c| c.to_uppercase().to_string())
}

/// What a key types on a US keyboard. A last resort for when the real layout can't be read.
pub fn us(code: u16, shift: bool) -> Option<char> {
    const LOW: &[(u16, char, char)] = &[
        (0, 'a', 'A'), (1, 's', 'S'), (2, 'd', 'D'), (3, 'f', 'F'), (4, 'h', 'H'), (5, 'g', 'G'), (6, 'z', 'Z'), (7, 'x', 'X'), (8, 'c', 'C'), (9, 'v', 'V'),
        (10, '§', '±'), (11, 'b', 'B'), (12, 'q', 'Q'), (13, 'w', 'W'), (14, 'e', 'E'), (15, 'r', 'R'), (16, 'y', 'Y'), (17, 't', 'T'), (18, '1', '!'), (19, '2', '@'),
        (20, '3', '#'), (21, '4', '$'), (22, '6', '^'), (23, '5', '%'), (24, '=', '+'), (25, '9', '('), (26, '7', '&'), (27, '-', '_'), (28, '8', '*'), (29, '0', ')'),
        (30, ']', '}'), (31, 'o', 'O'), (32, 'u', 'U'), (33, '[', '{'), (34, 'i', 'I'), (35, 'p', 'P'), (37, 'l', 'L'), (38, 'j', 'J'), (39, '\'', '"'), (40, 'k', 'K'),
        (41, ';', ':'), (42, '\\', '|'), (43, ',', '<'), (44, '/', '?'), (45, 'n', 'N'), (46, 'm', 'M'), (47, '.', '>'), (49, ' ', ' '), (50, '`', '~'),
    ];
    LOW.iter().find(|k| k.0 == code).map(|k| if shift { k.2 } else { k.1 })
}
