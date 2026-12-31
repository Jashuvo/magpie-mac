//! The heart of the app: turns raw key presses into what happens. It knows nothing about macOS, so all
//! of it is tested on its own. Keys come in, a list of effects comes out for the Mac side to carry out.
use crate::fields::{self, Field};
use crate::keys::{self, Act};
use crate::library::Library;
use crate::model::*;
use crate::search::search;
use crate::settings::Settings;
use crate::transforms::{self, Action};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mods {
    pub cmd: bool,
    pub shift: bool,
    pub opt: bool,
    pub ctrl: bool,
}

impl Mods {
    pub const NONE: Mods = Mods { cmd: false, shift: false, opt: false, ctrl: false };
    pub const CMD: Mods = Mods { cmd: true, shift: false, opt: false, ctrl: false };
}

/// Key positions on the keyboard (macOS virtual key codes).
pub mod key {
    pub const V: u16 = 9;
    pub const C: u16 = 8;
    pub const D: u16 = 2;
    pub const F: u16 = 3;
    pub const G: u16 = 5;
    pub const P: u16 = 35;
    pub const R: u16 = 15;
    pub const X: u16 = 7;
    pub const Z: u16 = 6;
    pub const T: u16 = 17;
    pub const N: u16 = 45;
    pub const M: u16 = 46;
    pub const A: u16 = 0;
    pub const SLASH: u16 = 44;
    pub const O: u16 = 31;
    pub const SPACE: u16 = 49;
    pub const RETURN: u16 = 36;
    pub const ENTER: u16 = 76;
    pub const TAB: u16 = 48;
    pub const ESC: u16 = 53;
    pub const DELETE: u16 = 51;
    pub const FWD_DELETE: u16 = 117;
    pub const LEFT: u16 = 123;
    pub const RIGHT: u16 = 124;
    pub const DOWN: u16 = 125;
    pub const UP: u16 = 126;

    pub fn digit(code: u16) -> Option<u8> {
        const TOP: [u16; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];
        const PAD: [u16; 10] = [82, 83, 84, 85, 86, 87, 88, 89, 91, 92];
        TOP.iter().chain(&PAD).position(|c| *c == code).map(|p| (p % 10) as u8)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ev {
    Down { code: u16, ch: Option<char>, mods: Mods, repeat: bool },
    Up { code: u16 },
    Flags(Mods),
}

/// Something only the Mac side can do; it answers with `job_done`.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// Read the text in a picture, PDF or picture file.
    FindText(Vec<Item>),
    Make { action: Action, items: Vec<Item> },
    Pages { item: Box<Item>, pages: Vec<u32> },
}

#[derive(Clone, Debug)]
pub enum Made {
    Text(String),
    Things(Vec<NewContent>),
    Failed(String),
}

#[derive(Clone, Debug)]
pub enum Part {
    Item(Box<Item>),
    Text(String),
    New(Box<NewContent>),
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub parts: Vec<Part>,
    pub joiner: &'static str,
    pub plain: bool,
    /// Store what was made as a new entry (text read from a picture is worth having again).
    pub keep: bool,
}

#[derive(Clone, Debug)]
pub enum Fx {
    /// Look at the clipboard now, in case something was copied a moment ago.
    Sync,
    Show,
    Hide,
    Redraw,
    Preview(bool),
    Float(ItemId),
    /// Open a link, or show a file where it is.
    Open(ItemId),
    WakeAt(Ms),
    Paste(Plan),
    /// Let the front app paste exactly what is on the clipboard, untouched.
    PasteNative,
    Replay { code: u16, mods: Mods },
    /// Type it key by key, for places that refuse a paste.
    Type(String),
    Job { ticket: u64, job: Job },
    /// A result is still being made after the list closed.
    Busy(Option<&'static str>),
    Queue,
    ClearClipboard,
    Save,
}

#[derive(Default, Debug)]
pub struct Reply {
    pub swallow: bool,
    pub fx: Vec<Fx>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// What is on the clipboard but was not kept.
    Unsaved,
    Item(ItemId),
}

#[derive(Clone, Debug)]
pub enum Res {
    Working(u64),
    Text(String),
    Failed(String),
}

pub struct Actions {
    pub ids: Vec<ItemId>,
    pub list: Vec<Action>,
    pub sel: usize,
    pub results: HashMap<Action, Res>,
}

pub struct Fields {
    pub id: ItemId,
    pub list: Vec<Field>,
    pub sel: usize,
    pub working: Option<u64>,
    pub failed: Option<String>,
}

pub struct Pages {
    pub id: ItemId,
    pub count: Option<u32>,
    pub input: String,
}

pub struct Noting {
    pub id: ItemId,
    pub text: String,
}

pub enum Mode {
    Browse,
    Search,
    Filing,
    Note(Noting),
    Actions(Actions),
    Fields(Fields),
    Pages(Pages),
}

struct Held {
    at: Ms,
    first: bool,
    done: bool,
    back: bool,
}

pub struct Session {
    /// Stays open with no key held; closes on Return, Esc or a click elsewhere.
    pub latched: bool,
    pub visible: bool,
    pub rows: Vec<Row>,
    pub sel: usize,
    pub collection: u8,
    /// Only this kind is listed, or everything.
    pub kind: Option<Shelf>,
    /// The kinds there is something of, and how much.
    pub shelves: Vec<(Shelf, usize)>,
    /// How many there are of every kind together.
    pub total: usize,
    /// Something has been put in a collection, so they are worth showing.
    pub filed: bool,
    pub marks: Vec<ItemId>,
    pub preview: bool,
    /// The pane shows what every key does, instead of the entry.
    pub help: bool,
    pub mode: Mode,
    pub query: String,
    pub notice: Option<String>,
    opened: Ms,
    last: Ms,
    last_space: Ms,
    v: Option<Held>,
    deleted: usize,
}

pub struct Queue {
    pub items: Vec<Item>,
    pub pos: usize,
    last: Ms,
}

pub struct Engine {
    pub lib: Library,
    pub cfg: Settings,
    pub session: Option<Session>,
    pub queue: Option<Queue>,
    waiting: Option<(u64, Vec<ItemId>, bool)>,
    ticket: u64,
    swallowed: HashSet<u16>,
}

const DOUBLE_SPACE_MS: Ms = 400;
const IDLE_MS: Ms = 90_000;
const QUEUE_IDLE_MS: Ms = 10 * 60_000;

impl Engine {
    pub fn new(lib: Library, cfg: Settings) -> Self {
        Engine { lib, cfg, session: None, queue: None, waiting: None, ticket: 0, swallowed: HashSet::new() }
    }

    /// True when a key press could matter to us beyond a plain ⌘V. Lets the Mac side skip everything else.
    pub fn is_listening(&self) -> bool {
        self.session.is_some() || self.queue.is_some() || !self.swallowed.is_empty()
    }

    // ---- keys in ---------------------------------------------------------------------------------

    pub fn event(&mut self, ev: Ev, now: Ms) -> Reply {
        let mut r = Reply::default();
        match ev {
            Ev::Down { code, ch, mods, repeat } => {
                r.swallow = self.down(code, ch, mods, repeat, now, &mut r.fx);
                if r.swallow {
                    self.swallowed.insert(code);
                } else {
                    self.swallowed.remove(&code);
                }
            }
            Ev::Up { code } => {
                r.swallow = self.swallowed.remove(&code);
                if code == self.cfg.keys.main.code {
                    self.v_up(now, &mut r.fx);
                }
            }
            Ev::Flags(m) => {
                if !self.cfg.keys.held(m) {
                    self.cmd_released(now, &mut r.fx);
                }
            }
        }
        r
    }

    fn down(&mut self, code: u16, ch: Option<char>, mods: Mods, repeat: bool, now: Ms, fx: &mut Vec<Fx>) -> bool {
        let main = self.cfg.keys.main;
        if repeat && self.session.is_none() && self.swallowed.contains(&code) {
            // Still held from before (after Esc, or after letting go of ⌘ first): it stays ours until it is let go.
            return true;
        }
        if self.session.is_none() {
            if self.queue.is_some() {
                if code == key::ESC && mods == Mods::NONE {
                    self.queue = None;
                    fx.push(Fx::Queue);
                    return true;
                }
                if (code == key::V && mods == Mods::CMD) || (code == main.code && mods == main.mods) {
                    if !repeat {
                        self.queue_next(now, fx);
                    }
                    return true;
                }
                return false;
            }
            if code == main.code && mods == main.mods {
                if repeat {
                    return false;
                }
                self.open(false, now, fx);
                return true;
            }
            return false;
        }

        let s = self.session.as_mut().unwrap();
        s.last = now;
        s.notice = None;
        if repeat && !matches!(code, key::UP | key::DOWN | key::LEFT | key::RIGHT | key::DELETE) {
            return true;
        }
        if repeat && code == key::DELETE && !matches!(s.mode, Mode::Search | Mode::Pages(_) | Mode::Note(_)) {
            return true; // Holding Delete must not empty the history.
        }

        if code == key::TAB && mods.cmd {
            // Switching apps. A quick paste still lands first, in the app that is in front now.
            let quick = !s.visible && !s.latched;
            if quick {
                self.commit(now, fx);
            } else {
                self.close(fx);
            }
            return false;
        }
        // Whatever is pressed next, the page of keys has done its job.
        let helped = std::mem::take(&mut s.help);
        if helped && (code == key::ESC || self.cfg.keys.act(code) == Some(Act::Keys)) {
            fx.push(Fx::Redraw);
            return true;
        }
        if code == key::ESC {
            self.back(now, fx);
            return true;
        }
        if matches!(code, key::RETURN | key::ENTER) {
            self.commit(now, fx);
            return true;
        }

        // Typing goes to the search box or the page box. Once the keyboard is free (latched), ⌘ with a
        // letter still works as a command.
        let command_key = s.latched && mods.cmd;
        match s.mode {
            Mode::Search if !command_key => return self.type_search(code, ch, now, fx),
            Mode::Pages(_) if !command_key => return self.type_pages(code, ch, fx),
            Mode::Note(_) => return self.type_note(code, ch, fx),
            _ => {}
        }

        // Keys held beyond the ones that keep the list open mean something else was wanted.
        let more = (mods.opt && !main.mods.opt) || (mods.ctrl && !main.mods.ctrl) || (mods.cmd && !main.mods.cmd && !s.latched);
        if more || !self.is_ours(code) {
            // Not one of our keys. If the list has not even appeared yet, this was fast ordinary typing
            // such as ⌘V then ⌘S: paste, then hand the key on.
            let s = self.session.as_ref().unwrap();
            if !s.visible && !s.latched && matches!(s.mode, Mode::Browse) {
                self.commit(now, fx);
                fx.push(Fx::Replay { code, mods });
                // The Mac side sends it on as a full press, so its own release stays with us.
                return true;
            }
            return true;
        }
        self.command(code, mods, now, fx);
        true
    }

    fn is_ours(&self, code: u16) -> bool {
        use key::*;
        match self.cfg.keys.act(code) {
            Some(Act::Undo) => self.session.as_ref().is_some_and(|s| s.deleted > 0),
            Some(_) => true,
            None => code == self.cfg.keys.main.code || matches!(code, LEFT | RIGHT | UP | DOWN | TAB) || digit(code).is_some(),
        }
    }

    /// What a hint calls a key, as the person has set it.
    fn cap(&self, a: Act) -> String {
        keys::name(self.cfg.keys.code(a))
    }

    fn command(&mut self, code: u16, mods: Mods, now: Ms, fx: &mut Vec<Fx>) {
        use key::*;
        let hold = self.cfg.mark_ms;
        let main = self.cfg.keys.main;
        let act = if code == main.code { None } else { self.cfg.keys.act(code) };
        let back = mods.shift && !main.mods.shift;
        let s = self.session.as_mut().unwrap();
        match &mut s.mode {
            Mode::Actions(_) | Mode::Fields(_) => {
                // The other key swaps between the two lists.
                match (&s.mode, act) {
                    (Mode::Actions(_), Some(Act::Pick)) => {
                        s.mode = Mode::Browse;
                        return self.open_fields(fx);
                    }
                    (Mode::Fields(_), Some(Act::Change)) => {
                        s.mode = Mode::Browse;
                        return self.open_actions(fx);
                    }
                    (_, Some(Act::Delete)) => return self.back(now, fx),
                    _ => {}
                }
                let forward = code == main.code || matches!(code, DOWN | RIGHT | TAB) || matches!(act, Some(Act::Change | Act::Pick | Act::Look));
                if forward {
                    self.step_sub(if back { -1 } else { 1 }, fx);
                } else if matches!(code, UP | LEFT) {
                    self.step_sub(-1, fx);
                } else if let Some(n) = digit(code).filter(|n| *n > 0) {
                    self.pick_sub(n as usize - 1, fx);
                }
                return;
            }
            Mode::Filing => {
                if let Some(n) = digit(code) {
                    self.file_into(n, fx);
                } else {
                    s.mode = Mode::Browse;
                    fx.push(Fx::Redraw);
                }
                return;
            }
            Mode::Search => {
                // Latched with ⌘ held: run the command on the result, and stop typing.
                s.mode = Mode::Browse;
            }
            _ => {}
        }
        if code == main.code {
            s.v = Some(Held { at: now, first: false, done: false, back });
            if self.cfg.hold_marks {
                fx.push(Fx::WakeAt(now + hold));
            }
            return;
        }
        match code {
            DOWN => return self.step(1, fx),
            UP => return self.step(-1, fx),
            TAB => return self.step(if back { -1 } else { 1 }, fx),
            RIGHT => return self.step_kind(1, fx),
            LEFT => return self.step_kind(-1, fx),
            _ => {}
        }
        let Some(act) = act else {
            if let Some(n) = digit(code) {
                self.go_collection(n, fx);
            }
            return;
        };
        match act {
            Act::Kind => self.step_kind(if back { -1 } else { 1 }, fx),
            Act::Look => {
                if s.preview && now - s.last_space <= DOUBLE_SPACE_MS {
                    if let Some(Row::Item(id)) = s.rows.get(s.sel).copied() {
                        fx.push(Fx::Float(id));
                        self.close(fx);
                        return;
                    }
                }
                s.preview = !s.preview;
                s.last_space = now;
                let on = s.preview;
                self.show(fx);
                fx.push(Fx::Preview(on));
                fx.push(Fx::Redraw);
            }
            Act::Delete => self.delete(now, fx),
            Act::Undo => {
                let back = self.lib.undo_remove();
                let s = self.session.as_mut().unwrap();
                s.deleted = s.deleted.saturating_sub(1);
                s.notice = Some("Brought back".into());
                self.rebuild(back);
                self.after_change(fx);
            }
            Act::Pin => {
                if let Some(id) = self.current() {
                    let on = self.lib.toggle_pin(id);
                    self.say(if on { "Pinned near the top" } else { "Unpinned" });
                    self.rebuild(Some(id));
                    self.after_change(fx);
                } else {
                    self.say("This one isn't saved, so it can't be pinned");
                    fx.push(Fx::Redraw);
                }
            }
            Act::Find => {
                s.mode = Mode::Search;
                self.show(fx);
                fx.push(Fx::Redraw);
            }
            Act::Note => {
                match self.current().and_then(|id| self.lib.get(id)).map(|i| (i.id, i.note.clone())) {
                    Some((id, text)) => self.session.as_mut().unwrap().mode = Mode::Note(Noting { id, text }),
                    None => self.say("This one isn't saved, so it can't have a note"),
                }
                self.show(fx);
                fx.push(Fx::Redraw);
            }
            Act::File => {
                if self.targets().is_empty() {
                    self.say("This one isn't saved, so it can't be filed");
                } else if let Some(s) = self.session.as_mut() {
                    s.mode = Mode::Filing;
                }
                self.show(fx);
                fx.push(Fx::Redraw);
            }
            Act::Open => {
                let it = self.current().and_then(|id| self.lib.get(id));
                match it.map(|i| (i.id, matches!(i.kind, Kind::Link | Kind::Email | Kind::Files))) {
                    Some((id, true)) => {
                        self.close(fx);
                        fx.push(Fx::Open(id));
                    }
                    _ => {
                        self.say("Only links, emails and files can be opened");
                        self.show(fx);
                        fx.push(Fx::Redraw);
                    }
                }
            }
            Act::Mark => self.mark(fx),
            Act::Plain => self.paste_plain(now, fx),
            Act::Keys => {
                s.help = true;
                let look = std::mem::take(&mut s.preview);
                self.show(fx);
                if look {
                    fx.push(Fx::Preview(false));
                }
                fx.push(Fx::Redraw);
            }
            Act::Group => self.group(now, fx),
            Act::OneByOne => self.start_queue(now, fx),
            Act::Change => self.open_actions(fx),
            Act::Pick => self.open_fields(fx),
        }
    }

    fn v_up(&mut self, _now: Ms, fx: &mut Vec<Fx>) {
        let Some(h) = self.session.as_mut().and_then(|s| s.v.take()) else { return };
        if !h.first && !h.done {
            self.step(if h.back { -1 } else { 1 }, fx);
        }
    }

    fn cmd_released(&mut self, now: Ms, fx: &mut Vec<Fx>) {
        let Some(s) = self.session.as_ref() else { return };
        if s.latched {
            return;
        }
        if s.v.is_some() {
            // Let go of ⌘ a moment before V: that tap still counts.
            self.v_up(now, fx);
        }
        let s = self.session.as_mut().unwrap();
        let stay = match &s.mode {
            Mode::Search => s.query.trim().is_empty() || s.rows.is_empty(),
            Mode::Pages(_) | Mode::Note(_) => true,
            _ => false,
        };
        if stay {
            s.latched = true;
            self.show(fx);
            fx.push(Fx::Redraw);
        } else {
            self.commit(now, fx);
        }
    }

    /// Called when a time asked for with `WakeAt` has come.
    pub fn tick(&mut self, now: Ms) -> Vec<Fx> {
        let mut fx = vec![];
        if self.queue.as_ref().is_some_and(|q| now - q.last > QUEUE_IDLE_MS) {
            self.queue = None;
            fx.push(Fx::Queue);
        }
        let Some(s) = self.session.as_mut() else { return fx };
        if now - s.last > IDLE_MS {
            self.save_note(&mut fx);
            self.close(&mut fx);
            return fx;
        }
        if !s.visible && now - s.opened >= self.cfg.show_ms {
            self.show(&mut fx);
        }
        let s = self.session.as_mut().unwrap();
        let hold = self.cfg.mark_ms;
        if let Some(h) = s.v.as_mut().filter(|_| self.cfg.hold_marks) {
            // Never the press that opened the list: holding that one is how you look at it.
            if !h.first && !h.done && now - h.at >= hold && matches!(s.mode, Mode::Browse) {
                h.done = true;
                self.mark(&mut fx);
            }
        }
        fx
    }

    // ---- opening and closing -----------------------------------------------------------------------

    fn open(&mut self, latched: bool, now: Ms, fx: &mut Vec<Fx>) {
        self.waiting = None;
        fx.push(Fx::Busy(None));
        self.session = Some(Session {
            latched,
            visible: false,
            rows: vec![],
            sel: 0,
            collection: 0,
            kind: None,
            shelves: vec![],
            total: 0,
            filed: false,
            marks: vec![],
            preview: false,
            help: false,
            mode: Mode::Browse,
            query: String::new(),
            notice: None,
            opened: now,
            last: now,
            last_space: 0,
            v: (!latched).then_some(Held { at: now, first: true, done: false, back: false }),
            deleted: 0,
        });
        self.rebuild(None);
        fx.push(Fx::Sync);
        if latched {
            self.show(fx);
        } else {
            fx.push(Fx::WakeAt(now + self.cfg.show_ms));
        }
        fx.push(Fx::WakeAt(now + IDLE_MS + 500));
    }

    /// From the menu bar or the second shortcut: the list opens and stays open.
    pub fn open_latched(&mut self, now: Ms) -> Vec<Fx> {
        let mut fx = vec![];
        if self.session.is_some() {
            self.close(&mut fx);
        } else {
            self.queue = None;
            fx.push(Fx::Queue);
            self.open(true, now, &mut fx);
        }
        fx
    }

    fn show(&mut self, fx: &mut Vec<Fx>) {
        if let Some(s) = self.session.as_mut() {
            if !s.visible {
                s.visible = true;
                fx.push(Fx::Show);
            }
        }
    }

    /// Looks at the list as it would open now, with row `sel` chosen, and leaves everything as it was. None
    /// while it is in use.
    pub fn peek<R>(&mut self, now: Ms, sel: usize, f: impl FnOnce(&Engine) -> R) -> Option<R> {
        if self.session.is_some() || self.queue.is_some() || self.waiting.is_some() {
            return None;
        }
        self.open(true, now, &mut vec![]);
        if let Some(s) = self.session.as_mut() {
            s.sel = sel.min(s.rows.len().saturating_sub(1));
        }
        let r = f(self);
        self.session = None;
        Some(r)
    }

    /// Closes without pasting.
    pub fn close(&mut self, fx: &mut Vec<Fx>) {
        if self.session.take().is_some() {
            fx.push(Fx::Hide);
            if self.lib.empty_trash() {
                self.lib.touch_dirty();
                fx.push(Fx::Save);
            }
        }
    }

    /// The Mac side noticed ⌘ is no longer down although we never heard it go up.
    pub fn cmd_lost(&mut self, now: Ms) -> Vec<Fx> {
        let mut fx = vec![];
        self.cmd_released(now, &mut fx);
        fx
    }

    fn back(&mut self, _now: Ms, fx: &mut Vec<Fx>) {
        let s = self.session.as_mut().unwrap();
        if s.preview {
            s.preview = false;
            fx.push(Fx::Preview(false));
            fx.push(Fx::Redraw);
            return;
        }
        match s.mode {
            Mode::Browse => {
                if s.query.is_empty() {
                    self.close(fx);
                    return;
                }
                s.query.clear();
            }
            Mode::Search => {
                s.query.clear();
                s.mode = Mode::Browse;
            }
            _ => s.mode = Mode::Browse,
        }
        let keep = self.current();
        self.rebuild(keep);
        fx.push(Fx::Redraw);
    }

    // ---- moving about ------------------------------------------------------------------------------

    /// Works the rows out again, staying on `keep` when it is still there.
    fn rebuild(&mut self, keep: Option<ItemId>) {
        let Some(s) = self.session.as_mut() else { return };
        let searching = !s.query.trim().is_empty();
        let mut found = self.lib.ordered(s.collection);
        if searching {
            found = search(&found, &s.query);
        }
        s.shelves = Shelf::counts(found.iter().copied());
        s.total = found.len();
        s.filed = self.lib.index.items.iter().any(|i| i.filed != 0);
        if !searching && s.kind.is_some_and(|k| !s.shelves.iter().any(|c| c.0 == k)) {
            s.kind = None;
        }
        s.rows = found.into_iter().filter(|i| s.kind.is_none_or(|k| k.has(i))).map(|i| Row::Item(i.id)).collect();
        if s.collection == 0 && s.kind.is_none() && !searching && self.lib.unsaved.is_some() {
            s.rows.insert(0, Row::Unsaved);
        }
        let lib = &self.lib;
        s.marks.retain(|m| lib.get(*m).is_some());
        if let Some(p) = keep.and_then(|k| s.rows.iter().position(|r| *r == Row::Item(k))) {
            s.sel = p;
        }
        s.sel = s.sel.min(s.rows.len().saturating_sub(1));
    }

    /// The history changed underneath (a new copy came in). Keeps your place unless you had not moved yet.
    pub fn refresh(&mut self) -> Vec<Fx> {
        let Some(s) = self.session.as_ref() else { return vec![] };
        let keep = if s.sel == 0 && s.marks.is_empty() { None } else { self.current() };
        self.rebuild(keep);
        vec![Fx::Redraw]
    }

    fn step(&mut self, by: isize, fx: &mut Vec<Fx>) {
        let s = self.session.as_mut().unwrap();
        let n = s.rows.len() as isize;
        if n > 0 {
            s.sel = (s.sel as isize + by).rem_euclid(n) as usize;
            }
        self.show(fx);
        let s = self.session.as_ref().unwrap();
        if s.preview {
            fx.push(Fx::Preview(true));
        }
        fx.push(Fx::Redraw);
    }


    /// Shows the next kind that has something in it; everything comes round between the last and the first.
    fn step_kind(&mut self, by: isize, fx: &mut Vec<Fx>) {
        let s = self.session.as_mut().unwrap();
        let mut stops: Vec<Option<Shelf>> = vec![None];
        stops.extend(s.shelves.iter().map(|c| Some(c.0)));
        let at = stops.iter().position(|k| *k == s.kind).unwrap_or(0) as isize;
        let to = stops[(at + by).rem_euclid(stops.len() as isize) as usize];
        self.go_kind(to, fx);
    }

    fn go_kind(&mut self, kind: Option<Shelf>, fx: &mut Vec<Fx>) {
        let s = self.session.as_mut().unwrap();
        s.kind = kind;
        s.sel = 0;
        self.rebuild(None);
        self.show(fx);
        if self.session.as_ref().is_some_and(|s| s.preview) {
            fx.push(Fx::Preview(true));
        }
        fx.push(Fx::Redraw);
    }

    fn go_collection(&mut self, n: u8, fx: &mut Vec<Fx>) {
        let count = self.lib.index.collections.len() as u8 + 1;
        let s = self.session.as_mut().unwrap();
        if n == 0 || n > count {
            s.notice = Some(format!("There is no collection {n} yet. You can add one in Magpie's window"));
        } else {
            s.collection = n - 1;
            s.sel = 0;
            self.rebuild(None);
        }
        self.show(fx);
        fx.push(Fx::Redraw);
    }

    fn say(&mut self, t: &str) {
        if let Some(s) = self.session.as_mut() {
            s.notice = Some(t.into());
        }
    }

    /// The highlighted entry, unless it is the unsaved row.
    pub fn current(&self) -> Option<ItemId> {
        let s = self.session.as_ref()?;
        match s.rows.get(s.sel) {
            Some(Row::Item(id)) => Some(*id),
            _ => None,
        }
    }

    /// Marked entries if there are any, otherwise the highlighted one.
    fn targets(&self) -> Vec<ItemId> {
        match self.session.as_ref() {
            Some(s) if !s.marks.is_empty() => s.marks.clone(),
            Some(_) => self.current().into_iter().collect(),
            None => vec![],
        }
    }

    fn after_change(&mut self, fx: &mut Vec<Fx>) {
        self.show(fx);
        if self.session.as_ref().is_some_and(|s| s.preview) {
            fx.push(Fx::Preview(true));
        }
        fx.push(Fx::Save);
        fx.push(Fx::Redraw);
    }

    // ---- marking, grouping, filing, deleting ----------------------------------------------------------

    fn mark(&mut self, fx: &mut Vec<Fx>) {
        let Some(id) = self.current() else {
            self.say("This one isn't saved, so it can't be picked");
            self.show(fx);
            fx.push(Fx::Redraw);
            return;
        };
        let s = self.session.as_mut().unwrap();
        if let Some(p) = s.marks.iter().position(|m| *m == id) {
            s.marks.remove(p);
        } else {
            s.marks.push(id);
        }
        let last = s.sel + 1 >= s.rows.len();
        if last {
            self.show(fx);
            fx.push(Fx::Redraw);
        } else {
            self.step(1, fx);
        }
    }

    fn group(&mut self, now: Ms, fx: &mut Vec<Fx>) {
        let marks = self.session.as_ref().unwrap().marks.clone();
        if marks.len() < 2 {
            self.say(&format!("Pick two or more items with {} first, then {} groups them", self.cap(Act::Mark), self.cap(Act::Group)));
            self.show(fx);
            fx.push(Fx::Redraw);
            return;
        }
        if let Some(g) = self.lib.group(&marks, now) {
            let s = self.session.as_mut().unwrap();
            s.marks.clear();
            s.notice = Some(format!("{} items are now one", marks.len()));
            if self.lib.on_clipboard.is_some_and(|c| marks.contains(&c)) {
                self.lib.on_clipboard = None;
            }
            self.rebuild(Some(g));
            self.after_change(fx);
        }
    }

    fn file_into(&mut self, n: u8, fx: &mut Vec<Fx>) {
        let ids = self.targets();
        let keep = self.current();
        let names = self.lib.index.collections.clone();
        let s = self.session.as_mut().unwrap();
        s.mode = Mode::Browse;
        if n < 2 || n as usize - 1 > names.len() {
            s.notice = Some(if n == 1 { "Everything is already in All".into() } else { format!("There is no collection {n} yet") });
            fx.push(Fx::Redraw);
            return;
        }
        let name = &names[n as usize - 2];
        let mut inside = false;
        for id in &ids {
            inside = self.lib.toggle_filed(*id, n - 1);
        }
        self.say(&if inside { format!("Filed in {name}") } else { format!("Taken out of {name}") });
        self.rebuild(keep);
        self.after_change(fx);
    }

    fn delete(&mut self, _now: Ms, fx: &mut Vec<Fx>) {
        let Some(id) = self.current() else {
            self.say("This one isn't saved, so there is nothing to delete");
            self.show(fx);
            fx.push(Fx::Redraw);
            return;
        };
        if self.lib.on_clipboard == Some(id) {
            self.lib.on_clipboard = None;
            fx.push(Fx::ClearClipboard);
        }
        self.lib.remove(&[id]);
        let told = format!("Deleted. {} brings it back", self.cap(Act::Undo));
        let s = self.session.as_mut().unwrap();
        s.deleted += 1;
        s.notice = Some(told);
        self.rebuild(None);
        self.after_change(fx);
    }

    // ---- X and D lists -------------------------------------------------------------------------------

    fn open_actions(&mut self, fx: &mut Vec<Fx>) {
        let ids = self.targets();
        let items: Vec<&Item> = ids.iter().filter_map(|i| self.lib.get(*i)).collect();
        let list = transforms::actions_for(&items);
        let s = self.session.as_mut().unwrap();
        if list.is_empty() {
            s.notice = Some(if ids.is_empty() { "This one isn't saved, so it can't be changed" } else { "Nothing fits all of these together" }.into());
        } else {
            if s.preview {
                s.preview = false;
                fx.push(Fx::Preview(false));
            }
            s.mode = Mode::Actions(Actions { ids, list, sel: 0, results: HashMap::new() });
            self.prepare_action(fx);
        }
        self.show(fx);
        fx.push(Fx::Redraw);
    }

    /// Works out the highlighted change, so its result can be seen before pasting.
    fn prepare_action(&mut self, fx: &mut Vec<Fx>) {
        let next = self.ticket + 1;
        let lib = &self.lib;
        let Some(Mode::Actions(a)) = self.session.as_mut().map(|s| &mut s.mode) else { return };
        let act = a.list[a.sel];
        if a.results.contains_key(&act) {
            return;
        }
        let items: Vec<&Item> = a.ids.iter().filter_map(|i| lib.get(*i)).collect();
        if act.is_instant() {
            // Long texts are previewed from their first part and done whole on paste.
            let texts = texts_of(&items, act);
            let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
            a.results.insert(act, Res::Text(transforms::run_text(act, &refs)));
        } else if matches!(act, Action::ReadText | Action::PdfText) {
            let known: Vec<&String> = items.iter().filter_map(|i| i.found_text.as_ref()).collect();
            if known.len() == items.len() {
                let t = known.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n\n");
                a.results.insert(act, if t.trim().is_empty() { Res::Failed("No text was found in it".into()) } else { Res::Text(t) });
            } else {
                self.ticket = next;
                a.results.insert(act, Res::Working(next));
                fx.push(Fx::Job { ticket: next, job: Job::FindText(items.into_iter().cloned().collect()) });
            }
        }
    }

    fn open_fields(&mut self, fx: &mut Vec<Fx>) {
        let next = self.ticket + 1;
        self.show(fx);
        fx.push(Fx::Redraw);
        let Some(id) = self.current() else {
            self.say("This one isn't saved, so it can't be picked apart");
            return;
        };
        let it = self.lib.get(id).cloned().unwrap();
        let source = match it.kind {
            Kind::Group => Some(it.members.iter().map(|m| if m.text.is_empty() { m.files.join("\n") } else { m.text.clone() }).collect::<Vec<_>>().join("\n")),
            k if k.is_textual() => Some(it.text.clone()),
            _ => it.found_text.clone(),
        };
        let s = self.session.as_mut().unwrap();
        let readable = matches!(it.kind, Kind::Image | Kind::Pdf) || it.is_image_file() || it.is_pdf_file();
        if source.is_none() && !readable {
            s.notice = Some("There is no text in this to pick from".into());
            return;
        }
        if s.preview {
            s.preview = false;
            fx.push(Fx::Preview(false));
        }
        let mut f = Fields { id, list: vec![], sel: 0, working: None, failed: None };
        match source {
            Some(t) => f.fill(&t),
            None => {
                self.ticket = next;
                f.working = Some(next);
                fx.push(Fx::Job { ticket: next, job: Job::FindText(vec![it]) });
            }
        }
        s.mode = Mode::Fields(f);
    }

    fn step_sub(&mut self, by: isize, fx: &mut Vec<Fx>) {
        match &mut self.session.as_mut().unwrap().mode {
            Mode::Actions(a) => {
                a.sel = (a.sel as isize + by).rem_euclid(a.list.len() as isize) as usize;
                self.prepare_action(fx);
            }
            Mode::Fields(f) if !f.list.is_empty() => f.sel = (f.sel as isize + by).rem_euclid(f.list.len() as isize) as usize,
            _ => {}
        }
        fx.push(Fx::Redraw);
    }

    fn pick_sub(&mut self, n: usize, fx: &mut Vec<Fx>) {
        match &mut self.session.as_mut().unwrap().mode {
            Mode::Actions(a) if n < a.list.len() => {
                a.sel = n;
                self.prepare_action(fx);
            }
            Mode::Fields(f) if n < f.list.len() => f.sel = n,
            _ => {}
        }
        fx.push(Fx::Redraw);
    }

    /// The Mac side finished something it was asked for.
    pub fn job_done(&mut self, ticket: u64, made: Made, now: Ms) -> Vec<Fx> {
        let mut fx = vec![];
        if let Some((t, ids, keep)) = self.waiting.take() {
            if t == ticket {
                fx.push(Fx::Busy(None));
                match made {
                    Made::Text(s) if !s.trim().is_empty() => {
                        self.remember_text(&ids, &s);
                        self.send(vec![Part::Text(s)], keep, &[], now, &mut fx);
                    }
                    Made::Things(v) if !v.is_empty() => {
                        let parts = v.into_iter().map(|c| Part::New(Box::new(c))).collect();
                        self.send(parts, keep, &[], now, &mut fx);
                    }
                    _ => {}
                }
                fx.push(Fx::Save);
                return fx;
            }
            self.waiting = Some((t, ids, keep));
        }
        let Some(s) = self.session.as_mut() else { return fx };
        let mut learned: Option<(Vec<ItemId>, String)> = None;
        match &mut s.mode {
            Mode::Actions(a) => {
                let Some((_, slot)) = a.results.iter_mut().find(|(_, r)| matches!(r, Res::Working(t) if *t == ticket)) else { return fx };
                *slot = match made {
                    Made::Text(t) if !t.trim().is_empty() => {
                        learned = Some((a.ids.clone(), t.clone()));
                        Res::Text(t)
                    }
                    Made::Failed(e) => Res::Failed(e),
                    _ => Res::Failed("No text was found in it".into()),
                };
            }
            Mode::Fields(f) if f.working == Some(ticket) => {
                f.working = None;
                match made {
                    Made::Text(t) if !t.trim().is_empty() => {
                        f.fill(&t);
                        learned = Some((vec![f.id], t));
                    }
                    Made::Failed(e) => f.failed = Some(e),
                    _ => f.failed = Some("No text was found in it".into()),
                }
            }
            _ => return fx,
        }
        if let Some((ids, t)) = learned {
            self.remember_text(&ids, &t);
            fx.push(Fx::Save);
        }
        fx.push(Fx::Redraw);
        fx
    }

    /// The words in a picture were read beside everything else, so that searching finds it.
    pub fn picture_read(&mut self, id: ItemId, t: &str) -> Vec<Fx> {
        if self.lib.get(id).is_none_or(|i| i.found_text.is_some()) {
            return vec![];
        }
        self.remember_text(&[id], t);
        vec![Fx::Save]
    }

    /// Text read out of a picture stays with it, so the picture can be found by its words later.
    fn remember_text(&mut self, ids: &[ItemId], t: &str) {
        if let [id] = ids {
            if let Some(i) = self.lib.get_mut(*id) {
                if matches!(i.kind, Kind::Image | Kind::Pdf | Kind::Files) {
                    i.found_text = Some(clip(t, 64 * 1024).to_string());
                }
            }
        }
    }

    // ---- typing ------------------------------------------------------------------------------------

    fn type_search(&mut self, code: u16, ch: Option<char>, _now: Ms, fx: &mut Vec<Fx>) -> bool {
        let s = self.session.as_mut().unwrap();
        match code {
            key::UP => self.step(-1, fx),
            key::DOWN => self.step(1, fx),
            key::TAB => {
                s.mode = Mode::Browse;
                fx.push(Fx::Redraw);
            }
            key::DELETE => {
                if s.query.pop().is_none() {
                    s.mode = Mode::Browse;
                }
                s.sel = 0;
                self.rebuild(None);
                fx.push(Fx::Redraw);
            }
            key::LEFT => self.step_kind(-1, fx),
            key::RIGHT => self.step_kind(1, fx),
            key::FWD_DELETE => {}
            _ => {
                if let Some(c) = ch.filter(|c| !c.is_control() && !('\u{F700}'..='\u{F8FF}').contains(c)) {
                    if s.query.chars().count() < 80 {
                        s.query.push(c);
                    }
                    s.sel = 0;
                    self.rebuild(None);
                    fx.push(Fx::Redraw);
                }
            }
        }
        true
    }

    fn type_note(&mut self, code: u16, ch: Option<char>, fx: &mut Vec<Fx>) -> bool {
        let Some(Mode::Note(n)) = self.session.as_mut().map(|s| &mut s.mode) else { return true };
        if code == key::DELETE {
            n.text.pop();
        } else if let Some(c) = ch.filter(|c| !c.is_control() && !('\u{F700}'..='\u{F8FF}').contains(c)) {
            if n.text.chars().count() < 200 {
                n.text.push(c);
            }
        }
        fx.push(Fx::Redraw);
        true
    }

    /// Keeps the note being written, if one is.
    fn save_note(&mut self, fx: &mut Vec<Fx>) -> bool {
        let Some(s) = self.session.as_mut() else { return false };
        let Mode::Note(n) = &s.mode else { return false };
        let (id, text) = (n.id, n.text.clone());
        s.mode = Mode::Browse;
        s.notice = Some(if text.trim().is_empty() { "No note on it now" } else { "Note kept. Searching finds it too" }.into());
        self.lib.set_note(id, &text);
        self.rebuild(Some(id));
        self.after_change(fx);
        true
    }

    fn type_pages(&mut self, code: u16, ch: Option<char>, fx: &mut Vec<Fx>) -> bool {
        let Some(Mode::Pages(p)) = self.session.as_mut().map(|s| &mut s.mode) else { return true };
        if code == key::DELETE {
            if p.input.pop().is_none() {
                self.session.as_mut().unwrap().mode = Mode::Browse;
            }
        } else if let Some(d) = key::digit(code) {
            p.input.push((b'0' + d) as char);
        } else if let Some(c) = ch.filter(|c| matches!(c, '-' | ',' | ' ')) {
            p.input.push(c);
        }
        fx.push(Fx::Redraw);
        true
    }

    // ---- pasting -------------------------------------------------------------------------------------

    /// Pastes one entry straight away, picked somewhere other than the list.
    pub fn paste_one(&mut self, id: ItemId, now: Ms) -> Vec<Fx> {
        let mut fx = vec![];
        self.close(&mut fx);
        self.queue = None;
        let Some(i) = self.lib.get(id) else { return fx };
        if self.as_it_is(i) {
            fx.push(Fx::PasteNative);
        } else {
            let part = Part::Item(Box::new(i.clone()));
            self.send(vec![part], false, &[id], now, &mut fx);
        }
        fx
    }

    /// Pastes what is chosen as bare words, this once.
    fn paste_plain(&mut self, now: Ms, fx: &mut Vec<Fx>) {
        let ids = self.targets();
        let items: Vec<Item> = ids.iter().filter_map(|i| self.lib.get(*i)).cloned().collect();
        let wordy = |i: &Item| i.kind.is_textual() || (i.kind == Kind::Group && i.members.iter().all(|m| m.kind.is_textual()));
        if items.is_empty() || !items.iter().all(wordy) {
            self.say(if items.is_empty() { "This one isn't saved, so it can only be pasted as it is" } else { "Only text can be pasted plain" });
            self.show(fx);
            fx.push(Fx::Redraw);
            return;
        }
        self.close(fx);
        self.send(items.into_iter().map(|i| Part::Item(Box::new(i))).collect(), false, &ids, now, fx);
        if let Some(p) = fx.iter_mut().rev().find_map(|f| if let Fx::Paste(p) = f { Some(p) } else { None }) {
            p.plain = true;
        }
        // The clipboard now holds less than the entry does, so the next quick paste must not count on it.
        if let [id] = ids[..] {
            if self.lib.get(id).is_some_and(|i| !i.reps.is_empty()) {
                self.lib.on_clipboard = None;
                self.lib.unsaved = Some(format!("Just pasted plain: {}", self.lib.get(id).map(|i| title_of(&i.text)).unwrap_or_default()));
            }
        }
    }

    /// Whether the clipboard already holds exactly what pasting this entry would put there.
    fn as_it_is(&self, i: &Item) -> bool {
        self.lib.on_clipboard == Some(i.id) && !(self.cfg.plain_only && i.kind.is_textual()) && i.kind != Kind::Group
    }

    /// Pastes whatever the list is on, and closes it.
    pub fn commit(&mut self, now: Ms, fx: &mut Vec<Fx>) {
        if self.save_note(fx) {
            return;
        }
        let Some(s) = self.session.as_mut() else { return };
        match &s.mode {
            Mode::Actions(a) => {
                let act = a.list[a.sel];
                let ids = a.ids.clone();
                let ready = match a.results.get(&act) {
                    Some(Res::Text(t)) => Some(t.clone()),
                    Some(Res::Failed(_)) => {
                        self.close(fx);
                        return;
                    }
                    Some(Res::Working(t)) => {
                        let t = *t;
                        self.close(fx);
                        self.wait_for(t, ids, act, fx);
                        return;
                    }
                    None => None,
                };
                let items: Vec<Item> = ids.iter().filter_map(|i| self.lib.get(*i)).cloned().collect();
                if act == Action::TypeOut {
                    self.close(fx);
                    if let Some(i) = items.first() {
                        self.lib.used(&ids, now);
                        fx.push(Fx::Type(i.text.trim().to_string()));
                        fx.push(Fx::Save);
                    }
                    return;
                }
                if act == Action::Ungroup {
                    let out = self.lib.ungroup(ids[0], now);
                    let s = self.session.as_mut().unwrap();
                    s.mode = Mode::Browse;
                    s.notice = Some(format!("Split into {} items", out.len()));
                    // Nothing to paste; the list stays so you can see them.
                    s.latched = true;
                    self.rebuild(out.first().copied());
                    self.after_change(fx);
                    return;
                }
                if act == Action::PdfPages {
                    let count = items.first().and_then(|i| i.pages);
                    let s = self.session.as_mut().unwrap();
                    s.mode = Mode::Pages(Pages { id: ids[0], count, input: String::new() });
                    s.latched = true;
                    fx.push(Fx::Redraw);
                    return;
                }
                self.close(fx);
                let long = items.iter().any(|i| i.text_blob.is_some());
                match ready {
                    // The shown result came from the first part only; do the whole text now.
                    Some(_) if act.is_instant() && long => {
                        let t = self.start(Job::Make { action: act, items }, fx);
                        self.wait_for(t, ids, act, fx);
                    }
                    Some(t) => self.send(vec![Part::Text(t)], true, &[], now, fx),
                    None => {
                        let t = self.start(Job::Make { action: act, items }, fx);
                        self.wait_for(t, ids, act, fx);
                    }
                }
            }
            Mode::Fields(f) => {
                let v = f.list.get(f.sel).map(|f| f.value.clone());
                self.close(fx);
                if let Some(v) = v {
                    self.send(vec![Part::Text(v)], false, &[], now, fx);
                }
            }
            Mode::Pages(p) => {
                let pages = transforms::parse_pages(&p.input, p.count.unwrap_or(9999));
                let id = p.id;
                let Some(pages) = pages else {
                    s.notice = Some(match p.count {
                        Some(n) => format!("Type pages from 1 to {n}, like 1-3, 5"),
                        None => "Type pages like 1-3, 5".into(),
                    });
                    fx.push(Fx::Redraw);
                    return;
                };
                let Some(item) = self.lib.get(id).cloned() else {
                    self.close(fx);
                    return;
                };
                self.close(fx);
                let t = self.start(Job::Pages { item: Box::new(item), pages }, fx);
                self.wait_for(t, vec![id], Action::PdfPages, fx);
            }
            _ => {
                let ids = if s.marks.is_empty() {
                    match s.rows.get(s.sel) {
                        None => {
                            // An empty history must never swallow an ordinary ⌘V.
                            let plain_paste = s.collection == 0 && s.kind.is_none() && s.query.trim().is_empty();
                            self.close(fx);
                            if plain_paste {
                                fx.push(Fx::PasteNative);
                            }
                            return;
                        }
                        Some(Row::Unsaved) => {
                            self.close(fx);
                            fx.push(Fx::PasteNative);
                            return;
                        }
                        Some(Row::Item(id)) => vec![*id],
                    }
                } else {
                    s.marks.clone()
                };
                // A quick ⌘V, with the list never seen, always means "paste what is on the clipboard".
                let quick = !s.visible && !s.latched && s.sel == 0 && s.marks.is_empty();
                self.close(fx);
                if quick && !(self.cfg.plain_only && self.lib.on_clipboard == Some(ids[0])) {
                    fx.push(Fx::PasteNative);
                    return;
                }
                let one = (ids.len() == 1).then(|| self.lib.get(ids[0])).flatten();
                if one.is_some_and(|i| self.as_it_is(i)) {
                    fx.push(Fx::PasteNative);
                    return;
                }
                let parts = ids.iter().filter_map(|i| self.lib.get(*i)).map(|i| Part::Item(Box::new(i.clone()))).collect();
                self.send(parts, false, &ids, now, fx);
            }
        }
    }

    fn start(&mut self, job: Job, fx: &mut Vec<Fx>) -> u64 {
        self.ticket += 1;
        fx.push(Fx::Job { ticket: self.ticket, job });
        self.ticket
    }

    fn wait_for(&mut self, ticket: u64, ids: Vec<ItemId>, act: Action, fx: &mut Vec<Fx>) {
        self.waiting = Some((ticket, ids, true));
        fx.push(Fx::Busy(Some(match act {
            Action::ReadText | Action::PdfText => "Reading the text...",
            Action::ZipFiles => "Zipping...",
            Action::PdfPages => "Taking out the pages...",
            _ => "Making it...",
        })));
    }

    fn send(&mut self, parts: Vec<Part>, keep: bool, ids: &[ItemId], now: Ms, fx: &mut Vec<Fx>) {
        self.lib.used(ids, now);
        // What the clipboard will hold afterwards, so the first row is right next time.
        self.lib.on_clipboard = None;
        self.lib.unsaved = None;
        match (&parts[..], ids) {
            ([Part::Item(i)], [_]) if i.kind != Kind::Group => self.lib.on_clipboard = Some(i.id),
            ([Part::Text(t)], _) if !keep => self.lib.unsaved = Some(format!("Just pasted: {}", title_of(t))),
            _ if !keep => {
                let n = parts.iter().map(|p| if let Part::Item(i) = p { i.members.len().max(1) } else { 1 }).sum::<usize>();
                self.lib.unsaved = Some(format!("Just pasted: {n} items together"));
            }
            _ => {}
        }
        fx.push(Fx::Paste(Plan { parts, joiner: self.cfg.joiner_text(), plain: self.cfg.plain_only, keep }));
        fx.push(Fx::Save);
    }

    // ---- one at a time, into separate places -----------------------------------------------------------

    fn start_queue(&mut self, now: Ms, fx: &mut Vec<Fx>) {
        let ids = self.targets();
        let mut items: Vec<Item> = vec![];
        for id in ids {
            match self.lib.get(id) {
                Some(i) if i.kind == Kind::Group => items.extend(i.members.iter().cloned()),
                Some(i) => items.push(i.clone()),
                None => {}
            }
        }
        if items.len() < 2 {
            self.say(&format!("Pick the items you want with {} first, then {} pastes them one by one", self.cap(Act::Mark), self.cap(Act::OneByOne)));
            self.show(fx);
            fx.push(Fx::Redraw);
            return;
        }
        self.close(fx);
        self.queue = Some(Queue { items, pos: 0, last: now });
        fx.push(Fx::Queue);
        fx.push(Fx::WakeAt(now + QUEUE_IDLE_MS + 500));
    }

    fn queue_next(&mut self, now: Ms, fx: &mut Vec<Fx>) {
        let Some(q) = self.queue.as_mut() else { return };
        let it = q.items[q.pos].clone();
        q.pos += 1;
        q.last = now;
        if q.pos >= q.items.len() {
            self.queue = None;
        }
        let id = it.id;
        let known = self.lib.get(id).is_some();
        self.send(vec![Part::Item(Box::new(it))], false, if known { std::slice::from_ref(&id) } else { &[] }, now, fx);
        fx.push(Fx::Queue);
    }

    /// A double-click landed somewhere while pasting one by one.
    pub fn double_click(&mut self, now: Ms) -> Vec<Fx> {
        let mut fx = vec![];
        self.queue_next(now, &mut fx);
        fx
    }

    pub fn stop_queue(&mut self) -> Vec<Fx> {
        if self.queue.take().is_some() { vec![Fx::Queue] } else { vec![] }
    }

    // ---- the mouse -------------------------------------------------------------------------------------

    pub fn click(&mut self, hit: Click, now: Ms) -> Vec<Fx> {
        let mut fx = vec![];
        let Some(s) = self.session.as_mut() else { return fx };
        s.last = now;
        s.notice = None;
        if std::mem::take(&mut s.help) && hit == Click::Key(Act::Keys) {
            fx.push(Fx::Redraw);
            return fx;
        }
        match hit {
            Click::Row(n) if n < s.rows.len() => {
                if !matches!(s.mode, Mode::Browse | Mode::Search) {
                    s.mode = Mode::Browse;
                }
                s.sel = n;
                if s.latched {
                    s.marks.clear();
                    self.commit(now, &mut fx);
                } else {
                    if s.preview {
                        fx.push(Fx::Preview(true));
                    }
                    fx.push(Fx::Redraw);
                }
            }
            Click::Collection(n) => self.go_collection(n, &mut fx),
            Click::Sub(n) => {
                self.pick_sub(n, &mut fx);
                if self.session.as_ref().is_some_and(|s| s.latched) {
                    self.commit(now, &mut fx);
                }
            }
            Click::Kind(k) => self.go_kind(k, &mut fx),
            Click::Key(a) => {
                let code = self.cfg.keys.code(a);
                self.command(code, Mods::NONE, now, &mut fx);
            }
            Click::Search => {
                s.mode = Mode::Search;
                fx.push(Fx::Redraw);
            }
            _ => {}
        }
        fx
    }

    pub fn click_outside(&mut self) -> Vec<Fx> {
        let mut fx = vec![];
        if self.session.as_ref().is_some_and(|s| s.latched) {
            self.close(&mut fx);
        }
        fx
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Row(usize),
    Collection(u8),
    Kind(Option<Shelf>),
    /// A hint in the bottom row was clicked.
    Key(Act),
    Sub(usize),
    Search,
}

impl Fields {
    fn fill(&mut self, text: &str) {
        self.list = fields::extract(text);
        self.sel = 0;
        if self.list.is_empty() {
            self.failed = Some("No totals, dates, emails or numbers stood out in this".into());
        }
    }
}

/// The text each entry gives to an instant change.
pub fn texts_of(items: &[&Item], act: Action) -> Vec<String> {
    let mut out = vec![];
    for i in items {
        match i.kind {
            Kind::Group => out.extend(texts_of(&i.members.iter().collect::<Vec<_>>(), act)),
            Kind::Files if act == Action::FileNames => out.extend(i.files.iter().map(|f| file_name(f).to_string())),
            Kind::Files => out.extend(i.files.iter().cloned()),
            Kind::Link if act == Action::PageName => out.push(i.page.clone()),
            Kind::Link if act == Action::MarkdownLink && !i.page.is_empty() => out.push(format!("{}\n{}", i.text.trim(), i.page)),
            _ => out.push(i.text.clone()),
        }
    }
    out
}

/// One trip through the clipboard.
#[derive(Clone, Debug)]
pub enum Step {
    Text(String),
    Item { item: Box<Item>, plain: bool },
    Files(Vec<String>),
    New(Box<NewContent>),
}

impl Plan {
    /// Folds the parts into as few pastes as possible: all text becomes one paste, so do all files.
    pub fn steps(self, text_of: &dyn Fn(&Item) -> String) -> Vec<Step> {
        let mut flat: Vec<Part> = vec![];
        for p in self.parts {
            match p {
                Part::Item(i) if i.kind == Kind::Group => flat.extend(i.members.into_iter().map(|m| Part::Item(Box::new(m)))),
                p => flat.push(p),
            }
        }
        if flat.len() > 1 {
            let textual = |p: &Part| match p {
                Part::Item(i) => i.kind.is_textual(),
                Part::Text(_) => true,
                Part::New(c) => c.files.is_empty() && c.reps.is_empty(),
            };
            if flat.iter().all(textual) {
                let t: Vec<String> = flat
                    .iter()
                    .map(|p| match p {
                        Part::Item(i) => text_of(i),
                        Part::Text(t) => t.clone(),
                        Part::New(c) => c.text.clone().unwrap_or_default(),
                    })
                    .map(|t| if self.joiner == "\n" { t.trim_end_matches(['\n', '\r']).to_string() } else { t })
                    .collect();
                return vec![Step::Text(t.join(self.joiner))];
            }
            if flat.iter().all(|p| matches!(p, Part::Item(i) if i.kind == Kind::Files)) {
                let f = flat.iter().flat_map(|p| if let Part::Item(i) = p { i.files.clone() } else { vec![] }).collect();
                return vec![Step::Files(f)];
            }
        }
        flat.into_iter()
            .map(|p| match p {
                Part::Item(item) => Step::Item { plain: self.plain && item.kind.is_textual(), item },
                Part::Text(t) => Step::Text(t),
                Part::New(c) => Step::New(c),
            })
            .collect()
    }
}
