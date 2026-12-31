//! Short questions, asked in Apple's own alerts.
use crate::app;
use crate::kit::*;
use magpie_core::engine::Fx;
use magpie_core::model::ItemId;
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::*;
use objc2_foundation::*;

fn alert(title: &str, info: &str, buttons: &[&str]) -> Retained<NSAlert> {
    let a = NSAlert::new(mtm());
    a.setMessageText(&s(title));
    a.setInformativeText(&s(info));
    for b in buttons {
        a.addButtonWithTitle(&s(b));
    }
    a
}

enum Answer {
    Text(String),
    Third,
    Nothing,
}

/// Asks for a few words.
fn ask(title: &str, info: &str, old: &str, hint: &str, yes: &str, third: Option<&str>) -> Answer {
    let mut b = vec![yes, "Cancel"];
    b.extend(third);
    let a = alert(title, info, &b);
    let f = NSTextField::initWithFrame(NSTextField::alloc(mtm()), area(260.0, 24.0));
    f.setStringValue(&s(old));
    f.setPlaceholderString(Some(&s(hint)));
    f.setAccessibilityLabel(Some(&s(title)));
    a.setAccessoryView(Some(&f));
    a.layout();
    a.window().setInitialFirstResponder(Some(&f));
    app::to_front();
    let r = a.runModal();
    if r == NSAlertFirstButtonReturn {
        Answer::Text(f.stringValue().to_string())
    } else if r == NSAlertThirdButtonReturn {
        Answer::Third
    } else {
        Answer::Nothing
    }
}

/// The new collection's number, when one was made.
pub fn new_collection() -> Option<u8> {
    let n = app::with(|e| e.lib.index.collections.len()).unwrap_or(0);
    if n >= 8 {
        alert("You Have 8 Collections", "That is as many as there are number keys for. Delete one to make room.", &["OK"]).runModal();
        return None;
    }
    let Answer::Text(t) = ask("New Collection", "Anything you put in a collection is kept for good.", "", "Name", "Create", None) else { return None };
    if t.trim().is_empty() {
        return None;
    }
    app::act(move |e, _| {
        e.lib.add_collection(&t);
        vec![Fx::Save]
    });
    let after = app::with(|e| e.lib.index.collections.len()).unwrap_or(0);
    (after > n).then_some(after as u8)
}

pub fn rename_collection(c: u8, old: &str) {
    if let Answer::Text(t) = ask("Rename Collection", "", old, "Name", "Rename", None) {
        app::act(move |e, _| {
            e.lib.rename_collection(c, &t);
            vec![Fx::Save]
        });
    }
}

pub fn delete_collection(c: u8, name: &str) {
    let a = alert(&format!("Delete the Collection “{name}”?"), "The items in it stay in your history.", &["Delete", "Cancel"]);
    if let Some(b) = a.buttons().firstObject() {
        b.setHasDestructiveAction(true);
    }
    app::to_front();
    if a.runModal() == NSAlertFirstButtonReturn {
        app::act(move |e, _| {
            e.lib.remove_collection(c);
            vec![Fx::Save]
        });
    }
}

pub fn note(id: ItemId) {
    let Some(old) = app::with(|e| e.lib.get(id).map(|i| i.note.clone())).flatten() else { return };
    let t = match ask("Note", "Your own words about this item. You can find it by them.", &old, "", "Save", (!old.is_empty()).then_some("Remove Note")) {
        Answer::Text(t) => t,
        Answer::Third => String::new(),
        Answer::Nothing => return,
    };
    app::act(move |e, _| {
        e.lib.set_note(id, &t);
        vec![Fx::Save]
    });
}

pub fn clear_history() {
    let a = alert("Clear Your History?", "This can't be undone. You can keep what you pinned or put in a collection.", &["Clear, Keep Pinned and Collections", "Clear Everything", "Cancel"]);
    for b in a.buttons().iter().take(2) {
        b.setHasDestructiveAction(true);
    }
    app::to_front();
    let r = a.runModal();
    let keep = if r == NSAlertFirstButtonReturn {
        true
    } else if r == NSAlertSecondButtonReturn {
        false
    } else {
        return;
    };
    app::act(move |e, _| {
        e.lib.clear(keep);
        e.lib.on_clipboard = e.lib.on_clipboard.filter(|i| e.lib.get(*i).is_some());
        vec![Fx::Save]
    });
}

/// Chooses an app whose copies are never kept.
pub fn pick_app() -> Option<String> {
    let p = NSOpenPanel::openPanel(mtm());
    p.setCanChooseFiles(true);
    p.setCanChooseDirectories(false);
    p.setAllowsMultipleSelection(false);
    p.setDirectoryURL(Some(&NSURL::fileURLWithPath(&s("/Applications"))));
    p.setMessage(Some(&s("Pick an app. Magpie will not keep what you copy in it.")));
    p.setPrompt(Some(&s("Choose")));
    app::to_front();
    if p.runModal() != NSModalResponseOK {
        return None;
    }
    p.URL().and_then(|u| NSBundle::bundleWithURL(&u)).and_then(|b| b.bundleIdentifier()).map(|s| s.to_string())
}

/// A folder to put something in.
pub fn pick_folder(message: &str) -> Option<String> {
    let p = NSOpenPanel::openPanel(mtm());
    p.setCanChooseFiles(false);
    p.setCanChooseDirectories(true);
    p.setCanCreateDirectories(true);
    p.setAllowsMultipleSelection(false);
    p.setMessage(Some(&s(message)));
    p.setPrompt(Some(&s("Save Here")));
    app::to_front();
    if p.runModal() != NSModalResponseOK {
        return None;
    }
    p.URL().and_then(|u| u.path()).map(|p| p.to_string())
}

pub fn tell(title: &str, info: &str) {
    app::to_front();
    alert(title, info, &["OK"]).runModal();
}

/// An older Magpie that not even Force Quit ends.
pub fn older_stays() {
    app::to_front();
    alert("An Older Magpie Is Stuck", "It would not quit, and two at once would fight over ⌘V. Restart your Mac, then open Magpie again.", &["OK"]).runModal();
}

/// The history is not open after a few seconds: nearly always a question from macOS about the keychain.
pub fn still_waiting() {
    app::to_front();
    alert("Magpie Is Waiting for Its History", "If your Mac asks for the keychain password, answer that first, then press OK here.", &["OK"]).runModal();
}

/// No window would come up, so the person hears it this way, with the report at hand.
pub fn no_window() {
    app::to_front();
    let a = alert("Magpie Is Running, but Its Window Would Not Open", "Press Copy Report and paste it in a bug report, so that it can be fixed. It holds nothing you copied. Until then, ⌘V pastes as always.", &["Copy Report", "Close"]);
    if a.runModal() == NSAlertFirstButtonReturn {
        crate::setup::copy_report();
    }
}
