//! Magpie's own windows as data: the history with its sidebar, and the set-up steps.
use super::list::{line, Line};
use super::page::Page;
use super::sym;
use crate::keys;
use crate::library::Library;
use crate::model::*;
use crate::settings::Settings;

// ---- the history --------------------------------------------------------------------------------------------

/// What the history window is showing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub collection: u8,
    pub kind: Option<Shelf>,
    pub query: String,
    /// This Mac's time zone, in milliseconds from UTC.
    pub zone: i64,
}

/// A row of the sidebar.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Head(&'static str),
    Kind(Option<Shelf>, usize),
    Collection(u8, String, usize),
}

pub fn sidebar(lib: &Library) -> Vec<Node> {
    let mut v = vec![Node::Head("Library"), Node::Kind(None, lib.len())];
    v.extend(lib.shelves(0).into_iter().map(|(k, n)| Node::Kind(Some(k), n)));
    let names = &lib.index.collections;
    if !names.is_empty() {
        let filed = lib.filed_counts();
        v.push(Node::Head("Collections"));
        v.extend(names.iter().enumerate().map(|(i, c)| Node::Collection(i as u8 + 1, c.clone(), filed.get(i + 1).copied().unwrap_or(0))));
    }
    v
}

impl Node {
    pub fn is(&self, p: &Place) -> bool {
        match self {
            Node::Head(_) => false,
            Node::Kind(k, _) => p.collection == 0 && p.kind == *k,
            Node::Collection(n, ..) => p.collection == *n,
        }
    }
}

/// A row of the history: a line that says when, or an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Day(&'static str),
    Item(ItemId),
}

pub fn listed<'a>(lib: &'a Library, p: &Place) -> Vec<&'a Item> {
    let mut l = lib.ordered(p.collection);
    l.retain(|i| p.kind.is_none_or(|k| k.has(i)));
    if p.query.trim().is_empty() { l } else { crate::search::search(&l, &p.query) }
}

fn day_name(it: &Item, now: Ms, zone: i64) -> &'static str {
    if it.pinned {
        return "Pinned";
    }
    let day = |ms: Ms| (ms + zone).div_euclid(86_400_000);
    match day(now) - day(it.used) {
        i64::MIN..=0 => "Today",
        1 => "Yesterday",
        2..=6 => "This Week",
        7..=30 => "This Month",
        _ => "Earlier",
    }
}

/// The rows, with a line between days. Results of a search are in order of how well they fit, so those
/// have no days.
pub fn entries(lib: &Library, p: &Place, now: Ms) -> Vec<Entry> {
    let sorted = p.query.trim().is_empty();
    let mut out = vec![];
    let mut day = "";
    for (n, it) in listed(lib, p).into_iter().enumerate() {
        // The one on the clipboard stands first whatever its day.
        let d = if n == 0 && lib.on_clipboard == Some(it.id) { "On the Clipboard" } else { day_name(it, now, p.zone) };
        if sorted && d != day {
            out.push(Entry::Day(d));
            day = d;
        }
        out.push(Entry::Item(it.id));
    }
    out
}

/// Pictures and colours are easier to find by eye, so they stand side by side.
pub fn is_grid(p: &Place) -> bool {
    p.collection == 0 && matches!(p.kind, Some(Shelf::Images | Shelf::Colors))
}

/// The window's title and the line under it.
pub fn heading(lib: &Library, p: &Place, shown: usize) -> (String, String) {
    let name = match (p.kind, p.collection) {
        (Some(k), _) => k.name().to_string(),
        (_, 0) => "Everything".into(),
        (_, c) => lib.index.collections.get(c as usize - 1).cloned().unwrap_or_default(),
    };
    let what = if p.query.trim().is_empty() { "item" } else { "result" };
    (name, format!("{shown} {what}{}", if shown == 1 { "" } else { "s" }))
}

pub fn history_row(lib: &Library, id: ItemId, p: &Place, now: Ms) -> Option<Line> {
    let it = lib.get(id)?;
    let mut l = line(it, &p.query, now);
    for (i, c) in lib.index.collections.iter().enumerate() {
        if it.filed & (1 << (i + 1)) != 0 && p.collection as usize != i + 1 {
            l.under = format!("{} · {c}", l.under);
        }
    }
    Some(l)
}

pub fn nothing(p: &Place) -> Page {
    if !p.query.trim().is_empty() {
        Page::say(sym::FIND, "No Results", &format!("Nothing here has “{}” in it.", clip(p.query.trim(), 60)))
    } else if p.collection > 0 {
        Page::say(sym::FOLDER, "Nothing Here Yet", "Drag an item onto this collection, or right-click one and pick Add to Collection.")
    } else {
        Page::say(sym::ALL_KINDS, "Nothing Copied Yet", "Copy something in any app and it shows up here.")
    }
}

// ---- the permission and the set-up window -----------------------------------------------------------------------

/// How the ⌘V permission stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Working: we hear the keys.
    On,
    /// Not given yet.
    Off,
    /// Given for chosen apps only (macOS 27.3 and later), so the keys never reach us.
    Partial,
    /// Given, but this copy of Magpie has to start again to use it.
    NeedsRestart,
}

/// Where the permission lives, which changed name twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Era {
    /// Up to macOS 26: Accessibility.
    Accessibility,
    /// 27.0 to 27.2: Device Control and Data Access.
    DeviceControl,
    /// 27.3 on: System & App Protection Override.
    Override,
}

impl Era {
    pub fn of(major: i64, minor: i64) -> Era {
        match (major, minor) {
            (..=26, _) => Era::Accessibility,
            (27, 0..=2) => Era::DeviceControl,
            _ => Era::Override,
        }
    }
    pub fn list_name(self) -> &'static str {
        match self {
            Era::Accessibility => "Accessibility",
            Era::DeviceControl => "Device Control and Data Access",
            Era::Override => "System & App Protection Override",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub era: Era,
    pub access: Access,
    pub in_apps_folder: bool,
    pub other_app: Option<String>,
    pub at_login: bool,
    pub trouble: Option<String>,
}

/// What a button in the set-up window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    ShowApps,
    Allow,
    Restart,
    QuitOther,
    LoginYes,
    LoginNo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Good,
    Todo,
    Trouble,
}

/// One step of setting up.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub state: State,
    pub title: String,
    pub text: String,
    pub steps: Vec<&'static str>,
    /// The first one is the main one.
    pub buttons: Vec<(String, Do)>,
    /// Small print under the buttons.
    pub also: String,
}

/// The steps for allowing ⌘V, worded for the macOS that is running.
pub fn access_steps(era: Era) -> Vec<&'static str> {
    match era {
        Era::Accessibility => vec!["Press Allow. macOS opens its Accessibility list.", "Turn on the switch beside Magpie."],
        Era::DeviceControl => vec!["Press Allow. macOS opens its Device Control and Data Access list.", "Turn on the switch beside Magpie."],
        Era::Override => vec![
            "Press Allow. macOS opens System & App Protection Override.",
            "Press +, and pick Magpie under Recently Requested.",
            "Pick the full option, Override (or Bypass) System Protections. With Choose Apps, ⌘V can't work.",
            "macOS shows strong warnings and asks you to OK each one. Then press Restart Magpie here.",
        ],
    }
}

/// Every step that still needs the person first, then the ones that are done.
pub fn cards(c: &Settings, st: &Status) -> Vec<Card> {
    let k = c.keys.main.text();
    let (hold, tap) = (c.keys.main.mods.text(), keys::name(c.keys.main.code));
    let card = |state, title: String, text: String| Card { state, title, text, steps: vec![], buttons: vec![], also: String::new() };
    let mut v = vec![];
    if let Some(x) = &st.trouble {
        v.push(card(State::Trouble, "Something Went Wrong".into(), x.clone()));
    }
    if !st.in_apps_folder {
        v.push(Card {
            buttons: vec![("Open Applications Folder".into(), Do::ShowApps)],
            ..card(State::Todo, "Move Magpie to Applications".into(), "Quit Magpie, drag it into the Applications folder on your Mac's own drive, and open it from there. Elsewhere, macOS may forget what you allow or not open it at all.".into())
        });
    }
    match st.access {
        Access::On => {}
        Access::NeedsRestart => v.push(Card {
            buttons: vec![("Restart Magpie".into(), Do::Restart)],
            ..card(State::Todo, "Restart Magpie to Finish".into(), "macOS has allowed it, and it takes effect when Magpie starts again.".into())
        }),
        a => {
            let partial = a == Access::Partial;
            v.push(Card {
                steps: access_steps(st.era),
                buttons: vec![("Allow…".into(), Do::Allow), ("Restart Magpie".into(), Do::Restart)],
                also: if st.era == Era::Override {
                    format!("Prefer not to? Magpie works without it too: {} opens the list, Return copies your pick, and ⌘V pastes it.", c.keys.open.map_or("its menu bar icon".into(), |o| o.text()))
                } else {
                    String::new()
                },
                ..card(
                    State::Todo,
                    if partial { format!("{k} Needs a Wider Permission") } else { format!("Allow {k}") },
                    if partial { format!("It was allowed for chosen apps only, so macOS never passes {k} to Magpie. It needs the full option.") } else { format!("Magpie needs your OK to hear {k} and to paste for you.") },
                )
            });
        }
    }
    if let Some(o) = &st.other_app {
        v.push(Card {
            buttons: vec![(format!("Quit {o}"), Do::QuitOther)],
            ..card(State::Todo, format!("Quit {o} While You Use Magpie"), format!("{o} catches ⌘V as well, so only one of them can run at a time."))
        });
    }
    if !st.at_login && !c.login_asked && st.in_apps_folder {
        v.push(Card {
            buttons: vec![("Open at Login".into(), Do::LoginYes), ("Not Now".into(), Do::LoginNo)],
            ..card(State::Todo, "Open Magpie When You Log In?".into(), format!("Then {k} is ready every time you start your Mac. You can change this later in Settings."))
        });
    }
    if st.access == Access::On {
        v.push(card(State::Good, format!("{k} Is On"), format!("Hold {hold} and tap {tap} in any app to try it. A quick press pastes the newest copy, as always.")));
    }
    v
}

/// "com.bitwarden.desktop" -> "Bitwarden", for the ones known by name.
pub fn app_label(id: &str) -> String {
    match id {
        "com.apple.Passwords" => "Passwords",
        "com.apple.keychainaccess" => "Keychain Access",
        "com.1password.1password" => "1Password",
        "com.agilebits.onepassword7" => "1Password 7",
        "com.bitwarden.desktop" => "Bitwarden",
        "com.lastpass.LastPass" => "LastPass",
        "com.dashlane.dashlanephonefinal" => "Dashlane",
        "org.keepassxc.keepassxc" => "KeePassXC",
        "in.sinew.Enpass-Desktop" => "Enpass",
        "me.proton.pass.electron" => "Proton Pass",
        x => return x.to_string(),
    }
    .to_string()
}
