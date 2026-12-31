//! One press of the paste key, one paste. Follows the key from the moment it goes down until it comes up
//! again, whatever else is going on, so that a press can never reach the front app twice: not by the key
//! repeating while it is held, not by a worn key that bounces, and not when Magpie was too busy to answer.
use crate::model::Ms;

/// A finger needs far longer than this to let a key go and press it again. A worn key does not.
const BOUNCE_MS: Ms = 28;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Now {
    /// Up, or held for something that has nothing to do with pasting.
    Free,
    /// This press belongs to Magpie.
    Ours,
    /// Magpie could not take it, so the front app has it, and has pasted.
    Passed,
    /// Only the key bouncing. Nobody gets to see it.
    Bounce,
}

/// What to do with a key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Let Magpie's engine decide.
    Ask,
    /// Keep it from everyone.
    Drop,
}

/// What becomes of a key the engine had no time for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    /// The front app gets it. An ordinary paste must never wait.
    Pass,
    /// The engine gets it as soon as it can. `keep`: nobody else does.
    Later { keep: bool },
}

#[derive(Debug)]
pub struct Presses {
    now: Now,
    up_at: Ms,
    was: Now,
    /// How often each kind was held back, for the report.
    pub repeats: u32,
    pub bounces: u32,
}

impl Default for Presses {
    fn default() -> Self {
        Presses { now: Now::Free, up_at: -10_000, was: Now::Free, repeats: 0, bounces: 0 }
    }
}

impl Presses {
    /// The paste key went down, or macOS says it is still down. `chord`: the keys that make it a paste are
    /// held. `open`: the list is there or on its way, so the engine wants to hear of everything.
    pub fn down(&mut self, chord: bool, repeat: bool, open: bool, t: Ms) -> Turn {
        if repeat {
            // Whatever is held by now: this press has had its paste, or is about to.
            return match self.now {
                // A letter that was being typed, and ⌘ came down on top of it. That is no paste.
                Now::Free if !chord => Turn::Ask,
                Now::Ours if open => Turn::Ask,
                _ => {
                    self.repeats += 1;
                    Turn::Drop
                }
            };
        }
        if chord && matches!(self.was, Now::Ours | Now::Passed) && (0..BOUNCE_MS).contains(&(t - self.up_at)) {
            self.now = Now::Bounce;
            self.bounces += 1;
            return Turn::Drop;
        }
        self.now = if chord || open { Now::Ours } else { Now::Free };
        Turn::Ask
    }

    /// The engine was in use and could not take a key in time. `chord`: it is the paste shortcut. `list`: the
    /// list is there or on its way. `listening`: the engine has some interest in keys.
    pub fn busy(&mut self, down: bool, chord: bool, list: bool, listening: bool) -> Busy {
        if !down {
            // Letting go counts, only a little later. Without this the paste would come seconds after.
            return Busy::Later { keep: false };
        }
        if list || (listening && chord) {
            // Passed on, it would paste here and once more when the list closes.
            return Busy::Later { keep: true };
        }
        if chord {
            self.now = Now::Passed;
        }
        Busy::Pass
    }

    /// The key came up. True when nobody should hear of it.
    pub fn up(&mut self, t: Ms) -> bool {
        let was = std::mem::replace(&mut self.now, Now::Free);
        if was == Now::Bounce {
            // Counted from the first time it came up, or bouncing could go on for ever.
            return true;
        }
        self.was = was;
        self.up_at = t;
        false
    }
}
