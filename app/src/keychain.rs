//! The key that locks the history lives in the login keychain. It is read through macOS's own `security`
//! tool, so an update of Magpie does not bring up a password question each time.
use crate::util::{log, tool};
use magpie_core::store::{key_from_hex, key_to_hex, new_key};

const TOOL: &str = "/usr/bin/security";
/// The name the key to the history is kept under. Changing it makes an existing history unreadable.
const SERVICE: &str = "app.magpie.personal";
const ACCOUNT: &str = "history-key";
const NOT_FOUND: i32 = 44;

pub enum Key {
    Found([u8; 32]),
    Missing,
    /// The keychain is locked or said no. The history must be left as it is.
    Refused(i32),
}

pub fn read() -> Key {
    match tool(TOOL, &["find-generic-password", "-s", SERVICE, "-a", ACCOUNT, "-w"], None) {
        Some((0, s)) => match key_from_hex(&s) {
            Some(k) => Key::Found(k),
            None => Key::Refused(-2),
        },
        Some((NOT_FOUND, _)) => Key::Missing,
        Some((c, _)) => Key::Refused(c),
        None => Key::Refused(-1),
    }
}

/// Makes a key and stores it. The key goes in through standard input, so it never shows in a process list.
pub fn create() -> Option<[u8; 32]> {
    let k = new_key();
    let line = format!("add-generic-password -s {SERVICE} -a {ACCOUNT} -l \"Magpie history\" -w {}\n", key_to_hex(&k));
    tool(TOOL, &["-i"], Some(&line));
    match read() {
        Key::Found(got) if got == k => Some(k),
        _ => {
            log("the keychain did not keep the key");
            None
        }
    }
}
