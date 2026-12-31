//! Settings, in a standard Mac settings window.
use crate::app;
use crate::form::{self, *};
use crate::kit::*;
use crate::util::{guard, on_main_after};
use crate::{dialogs, login, panels, sys, tap};
use magpie_core::engine::{key, Fx, Mods};
use magpie_core::keys::{self, is_modifier, Act, Chord, Keys, Slot, Verdict};
use magpie_core::model::human_bytes;
use magpie_core::settings::*;
use magpie_core::ui::page::{Ink, Style};
use magpie_core::ui::sym;
use magpie_core::ui::window::app_label;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::sync::atomic::Ordering::SeqCst;

const MARGIN: f64 = 22.0;
const TALLEST: f64 = 580.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    General,
    Pasting,
    Keys,
    History,
    Privacy,
}
const TABS: [Tab; 5] = [Tab::General, Tab::Pasting, Tab::Keys, Tab::History, Tab::Privacy];

impl Tab {
    fn name(self) -> &'static str {
        match self {
            Tab::General => "General",
            Tab::Pasting => "Pasting",
            Tab::Keys => "Keys",
            Tab::History => "History",
            Tab::Privacy => "Privacy",
        }
    }
    fn symbol(self) -> &'static str {
        match self {
            Tab::General => sym::GEAR,
            Tab::Pasting => sym::LIST,
            Tab::Keys => sym::KEYS,
            Tab::History => sym::CLOCK,
            Tab::Privacy => sym::HAND,
        }
    }
}

define_class!(
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagpieFlipped"]
    pub struct Flipped;

    unsafe impl NSObjectProtocol for Flipped {}

    impl Flipped {
        /// Counts from the top, so a short page starts there.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl Flipped {
    pub fn make() -> Retained<Flipped> {
        let v = Flipped::alloc(mtm()).set_ivars(());
        let v: Retained<Flipped> = unsafe { msg_send![super(v), initWithFrame: area(100.0, 100.0)] };
        v.setTranslatesAutoresizingMaskIntoConstraints(false);
        v
    }
}

struct Pane {
    tab: Tab,
    form: Form,
    control: Retained<NSViewController>,
    high: Retained<NSLayoutConstraint>,
}

struct KeyRow {
    slot: Slot,
    button: Retained<NSButton>,
    under: Retained<NSTextField>,
    about: String,
}

/// What the pages were last made from.
#[derive(Clone, PartialEq)]
struct Made {
    cfg: Settings,
    collections: Vec<String>,
    login: bool,
}

struct Win {
    win: Retained<NSWindow>,
    tabs: Retained<NSTabViewController>,
    panes: Vec<Pane>,
    made: RefCell<Option<Made>>,
    keys: RefCell<Vec<KeyRow>>,
    /// The key being chosen right now, and what came of the last choice: (went wrong, words).
    recording: Cell<Option<Slot>>,
    note: RefCell<Option<(Slot, bool, String)>>,
    monitor: RefCell<Option<Retained<AnyObject>>>,
}

thread_local!(static WIN: OnceCell<Win> = const { OnceCell::new() });

fn win<R>(f: impl FnOnce(&Win) -> R) -> Option<R> {
    WIN.with(|w| w.get().map(f))
}

pub fn window() -> Option<Retained<NSWindow>> {
    win(|w| w.win.clone())
}
pub fn is_open() -> bool {
    win(|w| w.win.isVisible() || w.win.isMiniaturized()).unwrap_or(false)
}

fn build() -> Win {
    let m = mtm();
    let tabs = NSTabViewController::new(m);
    tabs.setTabStyle(NSTabViewControllerTabStyle::Toolbar);
    tabs.setTransitionOptions(NSViewControllerTransitionOptions::None);
    let panes: Vec<Pane> = TABS
        .iter()
        .map(|t| {
            let form = Form::new();
            let v = plain(m);
            wide(&v, WIDE + MARGIN * 2.0);
            let high = tall(&v, 300.0);
            scrolled(&form, &v, MARGIN);
            let c = NSViewController::new(m);
            c.setView(&v);
            c.setTitle(Some(&s(t.name())));
            let i = NSTabViewItem::tabViewItemWithViewController(&c);
            i.setLabel(&s(t.name()));
            i.setImage(Some(&symbol(t.symbol(), t.name())));
            tabs.addTabViewItem(&i);
            Pane { tab: *t, form, control: c, high }
        })
        .collect();
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable;
    let w = unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(m), area(WIDE + MARGIN * 2.0, 400.0), style, NSBackingStoreType::Buffered, false) };
    unsafe { w.setReleasedWhenClosed(false) };
    w.setIdentifier(Some(&s("settings")));
    w.setTitle(&s("Settings"));
    w.setToolbarStyle(NSWindowToolbarStyle::Preference);
    w.setContentViewController(Some(&tabs));
    w.setTabbingMode(NSWindowTabbingMode::Disallowed);
    w.setAutorecalculatesKeyViewLoop(true);
    app::with_delegate(|d| w.setDelegate(Some(ProtocolObject::from_ref(d))));
    w.center();
    Win { win: w, tabs, panes, made: RefCell::new(None), keys: RefCell::default(), recording: Cell::new(None), note: RefCell::new(None), monitor: RefCell::new(None) }
}

/// Builds the window if there is none yet, without showing it.
pub fn ready() -> bool {
    if win(|_| ()).is_none() {
        let w = build();
        WIN.with(|c| {
            let _ = c.set(w);
        });
    }
    make_again(false);
    win(|_| ()).is_some()
}

pub fn open(tab: Option<Tab>) {
    ready();
    win(|w| {
        if let Some(i) = tab.and_then(|t| TABS.iter().position(|x| *x == t)) {
            w.tabs.setSelectedTabViewItemIndex(i as NSInteger);
        }
        app::bring_forward(&w.win);
    });
}

/// Something changed elsewhere. Pages are only made again when it matters to them.
pub fn refresh() {
    if is_open() {
        make_again(false);
    }
}

fn facts() -> Made {
    let (cfg, collections) = app::with(|e| (e.cfg.clone(), e.lib.index.collections.clone())).unwrap_or_default();
    Made { cfg, collections, login: login::is_on() }
}

/// The person used a control here, which already shows what they chose.
fn seen() {
    let f = facts();
    win(|w| *w.made.borrow_mut() = Some(f));
}

fn make_again(force: bool) {
    let f = facts();
    if !force && win(|w| w.made.borrow().as_ref() == Some(&f)).unwrap_or(true) {
        return;
    }
    win(|w| {
        *w.made.borrow_mut() = Some(f.clone());
        for p in &w.panes {
            guard("a settings page", || {
                p.form.clear();
                match p.tab {
                    Tab::General => general(&p.form, &f),
                    Tab::Pasting => pasting(&p.form, &f.cfg),
                    Tab::Keys => {
                        let rows = keys_page(&p.form, &f.cfg.keys);
                        *w.keys.borrow_mut() = rows;
                    }
                    Tab::History => history(&p.form, &f),
                    Tab::Privacy => privacy(&p.form, &f.cfg),
                }
                let h = (p.form.view.fittingSize().height + MARGIN * 2.0).min(TALLEST).max(120.0).ceil();
                p.high.setConstant(h);
                p.control.setPreferredContentSize(size(WIDE + MARGIN * 2.0, h));
            });
        }
    });
    show_keys();
}

pub fn set(f: impl FnOnce(&mut Settings) + Send + 'static) {
    app::act(move |e, t| {
        f(&mut e.cfg);
        app::save_settings(&e.cfg);
        let cfg = e.cfg.clone();
        if e.lib.trim(&cfg, t) > 0 { vec![Fx::Save] } else { vec![] }
    });
    seen();
}

// ---- the pages ---------------------------------------------------------------------------------------------------

/// A pop-up over a few values. One set elsewhere, that is not among them, shows as none.
fn pick<T: Copy + PartialEq + Send + 'static>(now: T, all: &[(&str, T)], f: impl Fn(&mut Settings, T) + Send + Copy + 'static) -> Retained<NSPopUpButton> {
    let names: Vec<&str> = all.iter().map(|a| a.0).collect();
    let values: Vec<T> = all.iter().map(|a| a.1).collect();
    let at = values.iter().position(|v| *v == now);
    form::choice(&names, at, move |i| {
        let v = values[i.min(values.len() - 1)];
        set(move |c| f(c, v));
    })
}

fn general(f: &Form, m: &Made) {
    let c = &m.cfg;
    let looks = form::choice(&["Like My Mac", "Light", "Dark"], Some([Look::System, Look::Light, Look::Dark].iter().position(|l| *l == c.look).unwrap_or(0)), |i| {
        set(move |c| c.look = [Look::System, Look::Light, Look::Dark][i.min(2)]);
        panels::use_look();
    });
    let names: Vec<&str> = Tint::ALL.iter().map(|t| t.name()).collect();
    let tint = form::choice(&names, Tint::ALL.iter().position(|t| *t == c.tint), |i| {
        set(move |c| c.tint = Tint::ALL[i.min(Tint::ALL.len() - 1)]);
        if app::use_accent() {
            panels::flash("Restart Magpie to see the new color");
        }
    });
    let motion = switch(c.motion, |on| set(move |c| c.motion = on));
    let mut rows = vec![row("Appearance", "", Some(&looks)), row("Accent color", "", Some(&tint)), row("Fade the list in", "Off by itself when your Mac reduces motion.", Some(&motion))];
    if glass_here() {
        let back = form::choice(&["Glass", "Frosted"], Some(c.frosted as usize), |i| {
            set(move |c| c.frosted = i == 1);
            panels::dress_again();
        });
        rows.insert(2, row("List background", "Frosted is steadier over busy screens.", Some(&back)));
    }
    let r: Vec<&NSView> = rows.iter().map(|r| &**r).collect();
    f.group("", &r, "");
    let at_login = switch(m.login, |on| {
        login::set(on);
        // macOS may have said no, so the switch shows what is true.
        on_main_after(300, || {
            let on = login::is_on();
            if win(|w| w.made.borrow().as_ref().is_some_and(|m| m.login != on)).unwrap_or(false) {
                make_again(false);
            }
        });
    });
    f.group("", &[&row("Open at login", "Magpie sits in the menu bar and is ready when you are.", Some(&at_login))], "");
    let b = button("Set Up and Check…", || crate::setup::open());
    f.group("", &[&row("Something not working?", "Goes through the permission and tries every part.", Some(&b))], &format!("Magpie {}", crate::util::VERSION));
}

fn pasting(f: &Form, c: &Settings) {
    let tap = keys::name(c.keys.main.code);
    let near = |ms: i64, all: [i64; 3]| *all.iter().min_by_key(|a| (**a - ms).abs()).unwrap_or(&ms);
    let show = pick(near(c.show_ms, [60, 180, 320]), &[("At Once", 60), ("After a Moment", 180), ("Later", 320)], |c, v| c.show_ms = v);
    let holds = switch(c.hold_marks, |on| set(move |c| c.hold_marks = on));
    let mark = keys::name(c.keys.code(Act::Mark));
    f.group(
        "",
        &[
            &row("Show the list", &format!("How long {} is held before it appears.", c.keys.main.text()), Some(&show)),
            &row(&format!("Holding {tap} picks too"), &format!("Off, so that nothing extra is ever pasted by accident. {mark} picks several to paste together."), Some(&holds)),
        ],
        "",
    );
    let join = pick(c.joiner, &[("New Line", Joiner::NewLine), ("Space", Joiner::Space), ("Nothing", Joiner::Nothing)], |c, v| c.joiner = v);
    let plain = switch(c.plain_only, |on| set(move |c| c.plain_only = on));
    f.group("", &[&row("Between items pasted together", "", Some(&join)), &row("Always paste as plain text", "Drops fonts, sizes and colors from what you copied.", Some(&plain))], "");
}

fn history(f: &Form, m: &Made) {
    let c = &m.cfg;
    let many = pick(c.max_items, &[("200 Items", 200), ("500 Items", 500), ("1,000 Items", 1000), ("2,000 Items", 2000)], |c, v| c.max_items = v);
    let days = pick(c.max_days, &[("7 Days", 7), ("30 Days", 30), ("90 Days", 90), ("Always", 0)], |c, v| c.max_days = v);
    let mb = pick(c.max_mb, &[("250 MB", 250), ("500 MB", 500), ("1 GB", 1000), ("2 GB", 2000)], |c, v| c.max_mb = v);
    let disk = human_bytes(app::store().map(|s| s.disk_bytes()).unwrap_or(0));
    f.group("Keep", &[&row("Up to", "", Some(&many)), &row("For", "", Some(&days)), &row("Using at most", "", Some(&mb))], &format!("Pinned items and collections are kept for good. The history takes {disk} on this Mac and is encrypted."));
    let paused = switch(c.paused, |on| set(move |c| c.paused = on));
    let clear = button("Clear…", dialogs::clear_history);
    f.group("", &[&row("Pause recording", "New copies still paste, but Magpie does not keep them.", Some(&paused)), &row("Clear history", "", Some(&clear))], "");
    let mut rows = vec![];
    for (i, name) in m.collections.iter().enumerate() {
        let n = i as u8 + 1;
        let old = name.clone();
        let b = button("Rename…", move || dialogs::rename_collection(n, &old));
        rows.push(row(name, &format!("Key {}", i + 2), Some(&b)));
    }
    let add = button("Add…", || {
        dialogs::new_collection();
    });
    rows.push(row("New collection", "", Some(&add)));
    let r: Vec<&NSView> = rows.iter().map(|r| &**r).collect();
    f.group("Collections", &r, "In the paste list, press a collection's number to see it. Key 1 shows everything.");
}

fn privacy(f: &Form, c: &Settings) {
    let mut rows = vec![];
    for id in &c.skip_apps {
        let name = app_label(id);
        let gone = id.clone();
        let b = symbol_button(sym::MINUS, &format!("Remove {name}"), move || {
            let gone = gone.clone();
            set(move |c| c.skip_apps.retain(|a| *a != gone));
            on_main_after(10, || make_again(true));
        });
        rows.push(row(&name, "", Some(&b)));
    }
    let add = button("Add…", || {
        if let Some(id) = dialogs::pick_app() {
            set(move |c| {
                if !c.skip_apps.contains(&id) {
                    c.skip_apps.push(id);
                }
            });
            on_main_after(10, || make_again(true));
        }
    });
    rows.push(row("Another app", "", Some(&add)));
    let titles = switch(c.ask_titles, |on| set(move |c| c.ask_titles = on));
    let words = switch(c.read_pictures, |on| {
        set(move |c| c.read_pictures = on);
        if on {
            on_main_after(500, crate::clip::read_older);
        }
    });
    f.group(
        "",
        &[
            &row("Read the words in copied pictures", "Then searching finds a screenshot by what it says. Your Mac does this by itself, and nothing goes online.", Some(&words)),
            &row("Ask websites for the names of copied links", "This goes online. With it off, nothing Magpie does leaves your Mac.", Some(&titles)),
        ],
        "",
    );
    let r: Vec<&NSView> = rows.iter().map(|r| &**r).collect();
    f.group("Never Keep Copies From", &r, "Copies that a password manager marks as private are never kept, whichever app they come from.");
}

// ---- keys ----------------------------------------------------------------------------------------------------------------

fn keys_page(f: &Form, k: &Keys) -> Vec<KeyRow> {
    let hold = k.main.mods.text();
    let tap = keys::name(k.main.code);
    let mut out = vec![];
    let mut key_row = |slot: Slot, name: &str, about: &str, extra: Option<&NSView>| {
        let b = button("", move || {
            if win(|w| w.recording.get()) == Some(Some(slot)) { stop_recording() } else { record(slot) }
        });
        b.widthAnchor().constraintGreaterThanOrEqualToConstant(72.0).setActive(true);
        b.setContentHuggingPriority_forOrientation(800.0, NSLayoutConstraintOrientation::Horizontal);
        let v = plain(mtm());
        let title = label(name, Style::Body, Ink::First);
        let under_ = prose(about, Style::Small, Ink::Second, WIDE - 190.0);
        let words = stack(true, 2.0, &[&title, &under_]);
        left(&words, &v, 12.0);
        top(&words, &v, 9.0);
        bottom(&words, &v, 9.0);
        let right_side = stack(false, 8.0, &[]);
        if let Some(x) = extra {
            right_side.addArrangedSubview(x);
        }
        right_side.addArrangedSubview(&b);
        right(&right_side, &v, 12.0);
        middle(&right_side, &v);
        clear_of(&right_side, &words, 12.0);
        b.setAccessibilityLabel(Some(&s(name)));
        out.push(KeyRow { slot, button: b, under: under_, about: about.into() });
        v
    };
    let off = k.open.is_some().then(|| symbol_button(sym::BAD, "Turn this shortcut off", || change_keys(|k| k.open = None)));
    let main = key_row(Slot::Main, "Hold and tap", &format!("Hold {hold} and tap {tap} to go through your copies. A quick press pastes the newest one, as always."), None);
    let open_ = key_row(Slot::Open, "Open and keep open", "Nothing to hold. Works without the permission too.", off.as_deref().map(|b| b as &NSView));
    let acts: Vec<Retained<NSView>> = Act::ALL.iter().map(|a| key_row(Slot::Act(*a), a.name(), a.about(), None)).collect();
    f.group("Opening the List", &[&main, &open_], "To change a key, press its button and then the key you want.");
    let refs: Vec<&NSView> = acts.iter().map(|v| &**v).collect();
    f.group(&format!("With {hold} Held, or the List Kept Open"), &refs, "");
    let cap = |t: &str| label(t, Style::Body, Ink::Second);
    let fixed = [
        (tap.clone(), "Next", "With ⇧, back.".into()),
        ("↑ ↓".into(), "Up and down", "Move through the list.".into()),
        ("← →".into(), "Kinds", "Go from kind to kind: links, images, code.".into()),
        ("1 to 9".into(), "Collections", "1 shows everything, 2 to 9 are your own.".into()),
        ("⏎".into(), "Paste", format!("Letting go of {hold} does the same.")),
        ("Esc".into(), "Leave", "Closes the list and pastes nothing.".into()),
    ];
    let rows: Vec<Retained<NSView>> = fixed.iter().map(|(k, n, a)| row(n, a, Some(&cap(k)))).collect();
    let refs: Vec<&NSView> = rows.iter().map(|v| &**v).collect();
    f.group("Always the Same", &refs, "");
    if !k.is_usual() {
        let b = button("Restore Defaults", || change_keys(|k| *k = Default::default()));
        f.group("", &[&row("The usual keys", "", Some(&b))], "");
    }
    out
}

/// Puts the keys in use, and what is going on, on the buttons.
fn show_keys() {
    let k = app::keys_now();
    win(|w| {
        let rec = w.recording.get();
        let note = w.note.borrow();
        for r in w.keys.borrow().iter() {
            let on = rec == Some(r.slot);
            let t = match (on, r.slot) {
                (true, Slot::Act(_)) => "Press a Key…".to_string(),
                (true, _) => "Press Keys…".into(),
                (_, Slot::Main) => k.main.text(),
                (_, Slot::Open) => k.open.map_or("Off".into(), |c| c.text()),
                (_, Slot::Act(a)) => keys::name(k.code(a)),
            };
            r.button.setTitle(&s(&t));
            r.button.setBezelColor(on.then(NSColor::controlAccentColor).as_deref());
            let (words, c) = match note.as_ref().filter(|n| n.0 == r.slot) {
                Some((_, bad, m)) => (m.clone(), if *bad { NSColor::systemRedColor() } else { NSColor::controlAccentColor() }),
                None if on => ("Esc leaves it as it was.".into(), NSColor::controlAccentColor()),
                None => (r.about.clone(), NSColor::secondaryLabelColor()),
            };
            set_text(&r.under, &words);
            r.under.setTextColor(Some(&c));
        }
    });
}

/// From now on the next key pressed in this window is the new one. Meanwhile Magpie's own shortcuts rest,
/// so that they can be chosen too.
fn record(slot: Slot) {
    stop_recording();
    win(|w| {
        w.recording.set(Some(slot));
        *w.note.borrow_mut() = None;
        tap::RECORDING.store(true, SeqCst);
        sys::set_open_key(None);
        let see = block2::RcBlock::new(|e: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
            let ev = unsafe { e.as_ref() };
            if win(|w| ev.windowNumber() == w.win.windowNumber()) != Some(true) {
                return e.as_ptr();
            }
            guard("choosing a key", || chosen(ev));
            std::ptr::null_mut()
        });
        *w.monitor.borrow_mut() = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &see) };
    });
    show_keys();
}

/// Goes back to normal, whatever became of it.
pub fn stop_recording() {
    let was = win(|w| {
        let m = w.monitor.borrow_mut().take();
        if let Some(m) = m {
            unsafe { NSEvent::removeMonitor(&m) };
        }
        w.recording.take()
    })
    .flatten();
    if was.is_some() {
        tap::RECORDING.store(false, SeqCst);
        app::use_keys();
        show_keys();
    }
}

fn chosen(e: &NSEvent) {
    let Some(slot) = win(|w| w.recording.get()).flatten() else { return };
    let f = e.modifierFlags();
    let has = |m| f.contains(m);
    let mods = Mods { cmd: has(NSEventModifierFlags::Command), shift: has(NSEventModifierFlags::Shift), opt: has(NSEventModifierFlags::Option), ctrl: has(NSEventModifierFlags::Control) };
    let code = e.keyCode();
    if e.isARepeat() || is_modifier(code) {
        return;
    }
    if code == key::ESC && mods == Mods::NONE {
        return stop_recording();
    }
    let chord = Chord { mods, code };
    let taken = sys::taken();
    let (before, mut v) = app::with(|e| (e.cfg.keys.clone(), e.cfg.keys.set(slot, chord, &taken))).unwrap_or((Default::default(), Verdict::Fine));
    if let Verdict::No(why) = v {
        // Still waiting for one that works.
        win(|w| *w.note.borrow_mut() = Some((slot, true, why)));
        return show_keys();
    }
    let free = app::use_keys();
    if slot == Slot::Open && !free {
        app::with(|e| e.cfg.keys = before);
        v = Verdict::No(format!("Another app already uses {}. Pick another one.", chord.text()));
    }
    let bad = matches!(v, Verdict::No(_));
    win(|w| {
        *w.note.borrow_mut() = match v {
            Verdict::Fine => None,
            Verdict::Careful(m) | Verdict::No(m) => Some((slot, bad, m)),
        }
    });
    if bad {
        sys::set_open_key(None);
        return show_keys();
    }
    app::with(|e| app::save_settings(&e.cfg));
    stop_recording();
    // The words on the page name the keys, so they are made again, once this key press is over.
    on_main_after(10, || make_again(true));
}

fn change_keys(f: impl FnOnce(&mut Keys)) {
    stop_recording();
    app::with(|e| {
        f(&mut e.cfg.keys);
        app::save_settings(&e.cfg);
    });
    app::use_keys();
    win(|w| *w.note.borrow_mut() = None);
    on_main_after(10, || make_again(true));
}

/// The keyboard language changed, so the same keys may have other names.
pub fn keyboard_changed() {
    if is_open() {
        make_again(true);
    }
}
