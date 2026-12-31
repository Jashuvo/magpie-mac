//! The set-up window: what is left to allow, whether to open at login, and a check that tries every part.
use crate::app::{self, Delegate};
use crate::form::*;
use crate::kit::*;
use crate::util::{guard, in_background, on_main, on_main_after};
use crate::{check, clip, demo, login, panels, sys, tap};
use magpie_core::ui::page::{Ink, Style};
use magpie_core::ui::sym;
use magpie_core::ui::window::*;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::MainThreadOnly;
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::sync::atomic::Ordering::SeqCst;

const MARGIN: f64 = 24.0;

type Checks = Vec<(bool, String)>;

struct Win {
    win: Retained<NSWindow>,
    form: Form,
    made: RefCell<Option<(Vec<Card>, Checks, bool)>>,
}

thread_local! {
    static WIN: OnceCell<Win> = const { OnceCell::new() };
    static CHECKS: RefCell<Checks> = const { RefCell::new(vec![]) };
    static CHECKING: Cell<bool> = const { Cell::new(false) };
}

fn win<R>(f: impl FnOnce(&Win) -> R) -> Option<R> {
    WIN.with(|w| w.get().map(f))
}
pub fn window() -> Option<Retained<NSWindow>> {
    win(|w| w.win.clone())
}
pub fn is_open() -> bool {
    win(|w| w.win.isVisible() || w.win.isMiniaturized()).unwrap_or(false)
}

pub fn status() -> Status {
    let (a, b, _) = sys::os_version();
    Status {
        era: Era::of(a, b),
        access: app::access(),
        in_apps_folder: app::in_apps_folder(),
        other_app: app::other_app().map(|a| a.1),
        at_login: login::is_on(),
        trouble: if clip::BLOCKED.load(SeqCst) {
            Some("macOS is not letting Magpie read the clipboard. In System Settings, open Privacy & Security, then Paste from Other Apps, and allow Magpie.".into())
        } else if !panels_built() {
            Some("Magpie could not build its list on this version of macOS. ⌘V still pastes as always. Please run the check and send the report.".into())
        } else {
            app::current_trouble()
        },
    }
}

fn panels_built() -> bool {
    crate::paste_list::is_built()
}

fn build(d: &Delegate) -> Win {
    let m = mtm();
    let w = WIDE + MARGIN * 2.0;
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable;
    let window = unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(m), area(w, 560.0), style, NSBackingStoreType::Buffered, false) };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&s("Set Up Magpie"));
    window.setIdentifier(Some(&s("setup")));
    window.setTabbingMode(NSWindowTabbingMode::Disallowed);
    window.setAutorecalculatesKeyViewLoop(true);
    let v = plain(m);
    v.setFrame(area(w, 560.0));
    v.setTranslatesAutoresizingMaskIntoConstraints(true);
    let form = Form::new();
    scrolled(&form, &v, MARGIN);
    window.setContentView(Some(&v));
    window.setContentSize(size(w, 560.0));
    window.setContentMinSize(size(w, 360.0));
    window.setContentMaxSize(size(w, 1200.0));
    window.setDelegate(Some(ProtocolObject::from_ref(d)));
    window.center();
    Win { win: window, form, made: RefCell::new(None) }
}

/// Builds the window if there is none yet, without showing it.
pub fn ready() -> bool {
    if win(|_| ()).is_none() {
        let mut made = None;
        app::with_delegate(|d| made = Some(build(d)));
        if let Some(w) = made {
            WIN.with(|c| {
                let _ = c.set(w);
            });
        }
    }
    make_again();
    win(|_| ()).is_some()
}

pub fn open() {
    ready();
    win(|w| app::bring_forward(&w.win));
}

pub fn refresh() {
    if is_open() {
        make_again();
    }
}

fn make_again() {
    let cfg = app::with(|e| e.cfg.clone()).unwrap_or_default();
    let now = (cards(&cfg, &status()), CHECKS.with(|c| c.borrow().clone()), CHECKING.with(|c| c.get()));
    if win(|w| w.made.borrow().as_ref() == Some(&now)).unwrap_or(true) {
        return;
    }
    win(|w| {
        guard("the set-up page", || {
            w.form.clear();
            let mut main = true;
            for c in &now.0 {
                w.form.group("", &[&card(c, main && c.state == State::Todo)], "");
                main &= c.state != State::Todo;
            }
            check_group(&w.form, &now.1, now.2);
        });
        *w.made.borrow_mut() = Some(now);
    });
}

fn card(c: &Card, main: bool) -> Retained<NSView> {
    let v = plain(mtm());
    let (sign, tint) = match c.state {
        State::Good => (sym::GOOD, NSColor::systemGreenColor()),
        State::Todo => (sym::TODO, NSColor::controlAccentColor()),
        State::Trouble => (sym::WARN, NSColor::systemOrangeColor()),
    };
    let icon = image_view(Some(&symbol_at(sign, 18.0)));
    icon.setContentTintColor(Some(&tint));
    wide(&icon, 24.0);
    left(&icon, &v, 12.0);
    top(&icon, &v, 12.0);
    let room = WIDE - 60.0;
    let words = stack(true, 6.0, &[&prose(&c.title, Style::Headline, Ink::First, room), &prose(&c.text, Style::Body, Ink::Second, room)]);
    for (i, t) in c.steps.iter().enumerate() {
        let n = label(&format!("{}.", i + 1), Style::Body, Ink::Second);
        n.setAlignment(NSTextAlignment::Right);
        wide(&n, 18.0);
        let line = stack(false, 6.0, &[&n, &prose(t, Style::Body, Ink::First, room - 28.0)]);
        line.setAlignment(NSLayoutAttribute::FirstBaseline);
        words.addArrangedSubview(&line);
    }
    if !c.buttons.is_empty() {
        let row = stack(false, 8.0, &[]);
        for (i, (t, what)) in c.buttons.iter().enumerate() {
            let what = *what;
            let b = button(t, move || press(what));
            if i == 0 && main {
                // Return presses it, and macOS gives it the accent colour.
                b.setKeyEquivalent(&s("\r"));
            }
            row.addArrangedSubview(&b);
        }
        words.addArrangedSubview(&row);
        let all = words.arrangedSubviews();
        if let Some(l) = all.iter().nth(all.len().saturating_sub(2)) {
            words.setCustomSpacing_afterView(12.0, &l);
        }
    }
    if !c.also.is_empty() {
        words.addArrangedSubview(&prose(&c.also, Style::Small, Ink::Second, room));
    }
    v.addSubview(&words);
    after(&words, &icon, 10.0);
    top(&words, &v, 12.0);
    bottom(&words, &v, 14.0);
    words.trailingAnchor().constraintLessThanOrEqualToAnchor_constant(&v.trailingAnchor(), -12.0).setActive(true);
    v
}

fn check_group(f: &Form, checks: &Checks, busy: bool) {
    let run = button(if busy { "Checking…" } else { "Run Check" }, start_check);
    run.setEnabled(!busy);
    let mut rows = vec![row("Try every part", "The report holds nothing you copied.", Some(&run))];
    if !checks.is_empty() {
        let list = stack(true, 5.0, &[]);
        for (ok, t) in checks {
            let i = image_view(Some(&symbol_at(if *ok { sym::GOOD } else { sym::BAD }, 12.0)));
            i.setContentTintColor(Some(&*if *ok { NSColor::systemGreenColor() } else { NSColor::systemRedColor() }));
            wide(&i, 16.0);
            let line = stack(false, 7.0, &[&i, &prose(t, Style::Callout, Ink::First, WIDE - 50.0)]);
            line.setAlignment(NSLayoutAttribute::Top);
            list.addArrangedSubview(&line);
        }
        let v = plain(mtm());
        pin(&list, &v, 11.0, 12.0, 11.0, 12.0);
        rows.push(v);
        let copy = button("Copy Report", copy_report);
        copy.setEnabled(!busy);
        rows.push(row("Report", "Paste it in a bug report on GitHub.", Some(&copy)));
    }
    let pics = button("Save Pictures…", demo::start);
    pics.setEnabled(!busy);
    rows.push(row("Pictures of Magpie", "Its own windows, filled with made-up items. Nothing of yours is in them. If macOS asks about recording the screen, you can say no.", Some(&pics)));
    let r: Vec<&NSView> = rows.iter().map(|r| &**r).collect();
    let (a, b, c) = sys::os_version();
    f.group("Check", &r, &format!("Magpie {} on macOS {a}.{b}.{c}", crate::util::VERSION));
}

fn press(d: Do) {
    match d {
        Do::ShowApps => {
            NSWorkspace::sharedWorkspace().openURL(&NSURL::fileURLWithPath(&s("/Applications")));
        }
        Do::Allow => app::ask_access(),
        Do::Restart => app::restart(),
        Do::QuitOther => {
            if let Some((a, _)) = app::other_app() {
                a.terminate();
                on_main_after(900, refresh);
            }
        }
        Do::LoginYes | Do::LoginNo => {
            if d == Do::LoginYes {
                login::set(true);
            }
            app::act(|e, _| {
                e.cfg.login_asked = true;
                app::save_settings(&e.cfg);
                vec![]
            });
            // The button pressed goes away with its card, so not before this press is over.
            on_main_after(200, refresh);
        }
    }
}

pub fn start_check() {
    if CHECKING.with(|c| c.replace(true)) {
        return;
    }
    on_main_after(30, refresh);
    let pic = guard("a picture to read", check::sample_picture).flatten();
    in_background("the check", move || {
        let first = guard("the check", || check::quiet_part(pic)).unwrap_or_else(|| vec![(false, "The first part of the check stopped short".into())]);
        on_main(move || {
            // It builds this very window, which reads these rows, so they must not be in use meanwhile.
            let second = guard("the check", check::main_part).unwrap_or_else(|| vec![(false, "The second part of the check stopped short".into())]);
            CHECKS.with(|c| *c.borrow_mut() = first.into_iter().chain(second).collect());
            refresh();
            // The last line needs a few seconds in which nothing happens.
            on_main_after(1200, || {
                let before = check::start_resting();
                on_main_after(6000, move || {
                    let line = check::rested(before);
                    CHECKS.with(|c| c.borrow_mut().push(line));
                    CHECKING.with(|c| c.set(false));
                    refresh();
                });
            });
        });
    });
}

pub fn report() -> String {
    check::report(&CHECKS.with(|c| c.borrow().clone()))
}

pub fn copy_report() {
    let t = report();
    clip::put(&vec![vec![(magpie_core::model::uti::TEXT.into(), t.into_bytes())]]);
    app::act(|e, _| {
        e.lib.on_clipboard = None;
        e.lib.unsaved = Some("Magpie's check report".into());
        vec![]
    });
    panels::flash("Report copied");
}

/// The permission changed.
pub fn tap_state_changed() {
    let _ = tap::is_on();
    refresh();
}
