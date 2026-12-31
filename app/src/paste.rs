//! Pasting: put it on the clipboard, then press ⌘V for the person.
use crate::app::{self, store};
use crate::clip::{self, Forms};
use crate::media;
use crate::tap;
use crate::util::{in_background, log, now, on_main, on_main_after, out_dir};
use magpie_core::engine::{Mods, Plan, Step};
use magpie_core::library::full_text;
use magpie_core::model::*;
use objc2_core_graphics::*;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;

/// Marks key presses we make, so we let our own ones through.
pub const OURS: i64 = 0x4D61_6770_6965;

/// Presses and lets go of one key with the given modifiers.
pub fn press(code: u16, mods: Mods) {
    let src = CGEventSource::new(CGEventSourceStateID::CombinedSessionState);
    if let Some(s) = src.as_deref() {
        // Without this, macOS ignores the real keyboard for a moment after ours.
        CGEventSource::set_local_events_filter_during_suppression_state(
            Some(s),
            CGEventFilterMask::PermitLocalMouseEvents | CGEventFilterMask::PermitLocalKeyboardEvents | CGEventFilterMask::PermitSystemDefinedEvents,
            CGEventSuppressionState::EventSuppressionStateSuppressionInterval,
        );
    }
    let mut f = CGEventFlags(0);
    if mods.cmd {
        f |= CGEventFlags::MaskCommand | CGEventFlags(0x8);
    }
    if mods.shift {
        f |= CGEventFlags::MaskShift | CGEventFlags(0x2);
    }
    if mods.opt {
        f |= CGEventFlags::MaskAlternate | CGEventFlags(0x20);
    }
    if mods.ctrl {
        f |= CGEventFlags::MaskControl | CGEventFlags(0x1);
    }
    for down in [true, false] {
        if let Some(e) = CGEvent::new_keyboard_event(src.as_deref(), code, down) {
            CGEvent::set_flags(Some(&e), f);
            CGEvent::set_integer_value_field(Some(&e), CGEventField::EventSourceUserData, OURS);
            CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&e));
        }
    }
}

/// How a paste came about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// What was on the clipboard already.
    AsItIs,
    /// One thing put on the clipboard first.
    Put,
    /// One of several in a row.
    OneOf(usize, usize),
    /// Magpie was busy and let the key through.
    Busy,
    /// Another program pressed ⌘V.
    Other,
    Typed,
}

impl How {
    fn text(self) -> String {
        match self {
            How::AsItIs => "as it was".into(),
            How::Put => "from the list".into(),
            How::OneOf(a, b) => format!("{a} of {b} picked together"),
            How::Busy => "let through while busy".into(),
            How::Other => "by another program".into(),
            How::Typed => "typed out".into(),
        }
    }
}

/// The last pastes: when, and how they came about. Never what was pasted.
static LAST: Mutex<Vec<(i64, How)>> = Mutex::new(Vec::new());

/// Remembers a paste. Two close together that did not belong together go in the log, since that is what a
/// double paste looks like from here.
pub fn note(how: How) {
    let t = now();
    let mut l = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t0, before)) = l.last().copied() {
        let together = matches!(how, How::OneOf(n, _) if n > 1);
        if t - t0 < 900 && !together {
            on_main(move || log(&format!("two pastes {} ms apart: {}, then {}", t - t0, before.text(), how.text())));
        }
    }
    if l.len() >= 12 {
        l.remove(0);
    }
    l.push((t, how));
}

/// For the report, newest first.
pub fn last_pastes() -> Vec<String> {
    let l = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let gap = |i: usize| if i == 0 { String::new() } else { format!(", {:.1} s after the one before", (l[i].0 - l[i - 1].0) as f64 / 1000.0) };
    (0..l.len()).rev().map(|i| format!("{}{}", l[i].1.text(), gap(i))).collect()
}

pub fn press_paste(how: How) {
    note(how);
    press(crate::sys::paste_key(), Mods::CMD);
}

static TYPING: AtomicBool = AtomicBool::new(false);

/// Stops typing something out. False when nothing was being typed.
pub fn stop_typing() -> bool {
    TYPING.swap(false, SeqCst)
}

/// Types a text letter by letter, for places that refuse a paste.
pub fn type_out(t: String) {
    if !tap::is_on() {
        return app::flash("Allow ⌘V first, then Magpie can type for you");
    }
    note(How::Typed);
    TYPING.store(true, SeqCst);
    let letters: Vec<char> = t.chars().filter(|c| !c.is_control()).collect();
    // A moment for the list to go and for ⌘ to come up.
    on_main_after(60, move || type_on(letters, 0, crate::sys::front_pid()));
}

fn type_on(letters: Vec<char>, mut i: usize, into: i32) {
    if !TYPING.load(SeqCst) {
        return;
    }
    if crate::sys::front_pid() != into {
        // Someone moved to another app. The rest must not land there.
        TYPING.store(false, SeqCst);
        return app::flash("Stopped typing, because another app came to the front");
    }
    let src = CGEventSource::new(CGEventSourceStateID::Private);
    for c in letters.iter().skip(i).take(3) {
        let mut buf = [0u16; 2];
        let units = c.encode_utf16(&mut buf);
        for down in [true, false] {
            if let Some(e) = CGEvent::new_keyboard_event(src.as_deref(), 0, down) {
                CGEvent::set_flags(Some(&e), CGEventFlags(0));
                unsafe { CGEvent::keyboard_set_unicode_string(Some(&e), units.len() as _, units.as_ptr()) };
                CGEvent::set_integer_value_field(Some(&e), CGEventField::EventSourceUserData, OURS);
                CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&e));
            }
        }
    }
    i += 3;
    if i < letters.len() {
        on_main_after(14, move || type_on(letters, i, into));
    } else {
        TYPING.store(false, SeqCst);
    }
}

/// The clipboard forms for one step.
pub fn forms(step: Step) -> Result<Forms, String> {
    let text = |t: String| vec![vec![(uti::TEXT.to_string(), t.into_bytes())]];
    let files = |f: Vec<String>| -> Result<Forms, String> {
        if let Some(gone) = f.iter().find(|p| !std::path::Path::new(p).exists()) {
            return Err(format!("{} isn't there any more", file_name(gone)));
        }
        Ok(f.iter().map(|p| vec![(uti::FILE_URL.to_string(), clip::file_url(p).into_bytes())]).collect())
    };
    let picture = |mut v: Vec<(String, Vec<u8>)>| {
        // Some older apps only take TIFF.
        if let Some(t) = v.iter().find(|r| matches!(r.0.as_str(), uti::PNG | uti::JPEG) && r.1.len() < 12_000_000).and_then(|r| media::to_tiff(&r.1)) {
            v.push((uti::TIFF.into(), t));
        }
        vec![v]
    };
    match step {
        Step::Text(t) => Ok(text(t)),
        Step::Files(f) => files(f),
        Step::Item { item, plain } => {
            let st = store().ok_or("The history is not open")?;
            if item.kind == Kind::Files {
                return files(item.files.clone());
            }
            let mut v = vec![];
            if item.kind.is_textual() {
                let t = full_text(&item, &st);
                if plain {
                    return Ok(text(t));
                }
                v.push((uti::TEXT.to_string(), t.into_bytes()));
            }
            for r in &item.reps {
                match st.get(r.blob) {
                    Ok(d) => v.push((r.uti.clone(), d)),
                    Err(_) if !v.is_empty() => {}
                    Err(_) => return Err("That one could not be read from the history".into()),
                }
            }
            Ok(if item.kind == Kind::Image { picture(v) } else { vec![v] })
        }
        Step::New(c) => {
            if !c.files.is_empty() {
                return files(c.files.clone());
            }
            let mut v = vec![];
            if let Some(t) = &c.text {
                v.push((uti::TEXT.to_string(), t.clone().into_bytes()));
            }
            v.extend(c.reps.iter().cloned());
            Ok(picture(v))
        }
    }
}

/// Carries out a plan. The clipboard is filled off the main thread when that could take a moment.
pub fn run(plan: Plan) {
    let keep = plan.keep;
    in_background("paste", move || {
        let steps = plan.steps(&|i| store().map(|s| full_text(i, &s)).unwrap_or_default());
        let mut made: Vec<Forms> = vec![];
        let mut news: Vec<NewContent> = vec![];
        for s in steps {
            if keep {
                match &s {
                    Step::Text(t) => news.push(NewContent::text(t.clone())),
                    // Files made just for pasting are cleared later, so they are not worth an entry.
                    Step::New(c) if !c.files.iter().any(|f| std::path::Path::new(f).starts_with(out_dir())) => news.push((**c).clone()),
                    Step::New(c) => {
                        let n = c.files.len();
                        let what = if n == 1 { file_name(&c.files[0]).to_string() } else { format!("{n} files") };
                        app::act(move |e, _| {
                            e.lib.unsaved = Some(format!("Just pasted: {what}"));
                            vec![]
                        });
                    }
                    _ => {}
                }
            }
            match forms(s) {
                Ok(f) => made.push(f),
                Err(m) => {
                    on_main(move || app::flash(&m));
                    return;
                }
            }
        }
        on_main(move || {
            let n = made.len();
            next(made, n);
        });
        for c in news {
            clip::keep(c, None);
        }
    });
}

fn next(mut left: Vec<Forms>, all: usize) {
    if left.is_empty() {
        return;
    }
    let f = left.remove(0);
    if !clip::put(&f) {
        app::flash("macOS did not take that onto the clipboard");
        return;
    }
    if !tap::is_on() {
        app::flash("Copied. Press ⌘V to paste it");
        return;
    }
    press_paste(if all > 1 { How::OneOf(all - left.len(), all) } else { How::Put });
    if !left.is_empty() {
        // Give the app in front time to take this one before the clipboard changes.
        on_main_after(380, move || next(left, all));
    }
}
