//! Magpie's own menu bar, shown while one of its windows is open. The usual Mac menus in the usual places.
use crate::app;
use crate::kit::*;
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, MainThreadOnly};
use objc2_app_kit::*;

/// A line of a menu: its words, what it does, and its key. Our own commands go to the app itself, the usual
/// ones to whatever is in use, the way macOS passes them on.
enum Line {
    Own(&'static str, Sel, &'static str, NSEventModifierFlags),
    Usual(&'static str, Sel, &'static str, NSEventModifierFlags),
    Rule,
}

fn menu(title: &str, lines: &[Line]) -> Retained<NSMenu> {
    let m = NSMenu::initWithTitle(NSMenu::alloc(mtm()), &s(title));
    for l in lines {
        let (t, what, k, mods, own) = match l {
            Line::Own(t, w, k, m) => (t, w, k, m, true),
            Line::Usual(t, w, k, m) => (t, w, k, m, false),
            Line::Rule => {
                m.addItem(&NSMenuItem::separatorItem(mtm()));
                continue;
            }
        };
        let i = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm()), &s(t), Some(*what), &s(k)) };
        i.setKeyEquivalentModifierMask(*mods);
        if own {
            app::with_delegate(|d| unsafe { i.setTarget(Some(d)) });
        }
        m.addItem(&i);
    }
    m
}

pub fn build() {
    use Line::*;
    let app = NSApplication::sharedApplication(mtm());
    let cmd = NSEventModifierFlags::Command;
    let (shift, opt, ctrl) = (cmd | NSEventModifierFlags::Shift, cmd | NSEventModifierFlags::Option, cmd | NSEventModifierFlags::Control);
    let main = NSMenu::new(mtm());
    let add = |m: &NSMenu| {
        let top = NSMenuItem::new(mtm());
        top.setTitle(&m.title());
        top.setSubmenu(Some(m));
        main.addItem(&top);
    };
    let services = NSMenu::initWithTitle(NSMenu::alloc(mtm()), &s("Services"));
    let own = menu(
        "Magpie",
        &[
            Usual("About Magpie", sel!(orderFrontStandardAboutPanel:), "", cmd),
            Rule,
            Own("Settings…", sel!(openSettings:), ",", cmd),
            Own("Set Up and Check…", sel!(openSetup:), "", cmd),
            Rule,
            Rule,
            Usual("Hide Magpie", sel!(hide:), "h", cmd),
            Usual("Hide Others", sel!(hideOtherApplications:), "h", opt),
            Usual("Show All", sel!(unhideAllApplications:), "", cmd),
            Rule,
            Usual("Quit Magpie", sel!(terminate:), "q", cmd),
        ],
    );
    let i = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm()), &s("Services"), None, &s("")) };
    i.setSubmenu(Some(&services));
    own.insertItem_atIndex(&i, 5);
    add(&own);
    add(&menu(
        "File",
        &[
            Own("New Collection…", sel!(newCollection:), "n", cmd),
            Rule,
            Usual("Close Window", sel!(performClose:), "w", cmd),
            Rule,
            Own("Clear History…", sel!(clearHistory:), "", cmd),
        ],
    ));
    add(&menu(
        "Edit",
        &[
            Usual("Undo", sel!(undo:), "z", cmd),
            Usual("Redo", sel!(redo:), "z", shift),
            Rule,
            Usual("Cut", sel!(cut:), "x", cmd),
            Usual("Copy", sel!(copy:), "c", cmd),
            Usual("Paste", sel!(paste:), "v", cmd),
            Usual("Select All", sel!(selectAll:), "a", cmd),
            Rule,
            Own("Find…", sel!(findItem:), "f", cmd),
        ],
    ));
    add(&menu(
        "Item",
        &[
            Own("Copy Item", sel!(copyItem:), "c", shift),
            Own("Open", sel!(openItem:), "o", cmd),
            Own("Keep on Screen", sel!(floatItem:), "y", cmd),
            Rule,
            Own("Pin or Unpin", sel!(pinItem:), "p", shift),
            Own("Note…", sel!(noteItem:), "i", cmd),
            Rule,
            Own("Delete", sel!(deleteItem:), "\u{8}", cmd),
        ],
    ));
    add(&menu("View", &[Usual("Show or Hide Sidebar", sel!(toggleSidebar:), "s", ctrl), Rule, Usual("Enter Full Screen", sel!(toggleFullScreen:), "f", ctrl)]));
    let window = menu("Window", &[Usual("Minimize", sel!(performMiniaturize:), "m", cmd), Usual("Zoom", sel!(performZoom:), "", cmd), Rule, Own("History", sel!(openHistory:), "0", cmd), Rule, Usual("Bring All to Front", sel!(arrangeInFront:), "", cmd)]);
    add(&window);
    let help = menu("Help", &[Own("Check Magpie", sel!(runCheck:), "", cmd), Own("Save Pictures of Magpie…", sel!(savePictures:), "", cmd)]);
    add(&help);
    app.setMainMenu(Some(&main));
    app.setServicesMenu(Some(&services));
    app.setWindowsMenu(Some(&window));
    app.setHelpMenu(Some(&help));
}
