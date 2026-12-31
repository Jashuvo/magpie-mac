//! Magpie: a keyboard-first clipboard history for the Mac.
#![allow(clippy::too_many_arguments)]

#[cfg(target_os = "macos")]
mod app;
#[cfg(target_os = "macos")]
mod check;
#[cfg(target_os = "macos")]
mod clip;
#[cfg(target_os = "macos")]
mod demo;
#[cfg(target_os = "macos")]
mod dialogs;
#[cfg(target_os = "macos")]
mod form;
#[cfg(target_os = "macos")]
mod grid;
#[cfg(target_os = "macos")]
mod guardian;
#[cfg(target_os = "macos")]
mod history;
#[cfg(target_os = "macos")]
mod keychain;
#[cfg(target_os = "macos")]
mod kit;
#[cfg(target_os = "macos")]
mod login;
#[cfg(target_os = "macos")]
mod media;
#[cfg(target_os = "macos")]
mod menus;
#[cfg(target_os = "macos")]
mod panels;
#[cfg(target_os = "macos")]
mod paste;
#[cfg(target_os = "macos")]
mod paste_list;
#[cfg(target_os = "macos")]
mod prefs;
#[cfg(target_os = "macos")]
mod rows;
#[cfg(target_os = "macos")]
mod setup;
#[cfg(target_os = "macos")]
mod sys;
#[cfg(target_os = "macos")]
mod tap;
#[cfg(target_os = "macos")]
mod util;

#[cfg(target_os = "macos")]
fn main() {
    util::catch_panics_to_log();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--check") {
        check::from_terminal();
        return;
    }
    if media::helped(&args) {
        return;
    }
    guardian::begin();
    app::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("Magpie runs on macOS.");
}
