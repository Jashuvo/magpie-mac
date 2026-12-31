//! Choices the person can change. Kept as a small readable file; nothing from the clipboard goes in it.
use crate::keys::Keys;
use serde::{Deserialize, Deserializer, Serialize};

/// Reads one setting, and falls back to its usual value when a newer or damaged file holds something else.
/// The other settings are kept.
fn lenient<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Joiner {
    #[default]
    NewLine,
    Space,
    Nothing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Look {
    #[default]
    System,
    Light,
    Dark,
}

/// The accent colour. The first one is whatever the person picked for their whole Mac.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tint {
    #[default]
    Magpie,
    Blue,
    Purple,
    Pink,
    Orange,
    Green,
    Gray,
}

impl Tint {
    pub const ALL: [Tint; 7] = [Tint::Magpie, Tint::Blue, Tint::Purple, Tint::Pink, Tint::Orange, Tint::Green, Tint::Gray];
    pub fn name(self) -> &'static str {
        match self {
            Tint::Magpie => "Like My Mac",
            Tint::Blue => "Blue",
            Tint::Purple => "Purple",
            Tint::Pink => "Pink",
            Tint::Orange => "Orange",
            Tint::Green => "Green",
            Tint::Gray => "Graphite",
        }
    }
    /// The number macOS knows this accent colour by. None leaves it to the whole Mac's setting.
    pub fn number(self) -> Option<i64> {
        Some(match self {
            Tint::Magpie => return None,
            Tint::Gray => -1,
            Tint::Orange => 1,
            Tint::Green => 3,
            Tint::Blue => 4,
            Tint::Purple => 5,
            Tint::Pink => 6,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub max_items: usize,
    /// 0 = keep for good.
    pub max_days: u32,
    pub max_mb: u64,
    /// One copy bigger than this is not kept (it still pastes the normal way).
    pub max_item_mb: u64,
    /// Which Magpie wrote the file, so that a usual value that turned out badly can be changed once.
    #[serde(default)]
    pub version: u32,
    pub mark_ms: i64,
    /// Holding the paste key on an entry picks it, as well as the key for that.
    pub hold_marks: bool,
    pub show_ms: i64,
    #[serde(deserialize_with = "lenient")]
    pub joiner: Joiner,
    pub plain_only: bool,
    #[serde(deserialize_with = "lenient")]
    pub look: Look,
    #[serde(deserialize_with = "lenient")]
    pub tint: Tint,
    /// The list fades in when it opens.
    pub motion: bool,
    pub paused: bool,
    pub setup_done: bool,
    /// Whether to open at login has been offered. It is offered once.
    pub login_asked: bool,
    /// A plain blurred back for the list instead of glass, for whoever finds it easier to read.
    pub frosted: bool,
    /// Copies made while one of these apps is in front are not kept.
    pub skip_apps: Vec<String>,
    /// Ask websites for the names of copied links. Off unless the person turns it on, since it goes online.
    pub ask_titles: bool,
    /// Read the words in copied pictures, on this Mac, so that searching finds them.
    pub read_pictures: bool,
    #[serde(deserialize_with = "lenient")]
    pub keys: Keys,
}

/// Raised when a usual value changes.
const VERSION: u32 = 1;

impl Default for Settings {
    fn default() -> Self {
        Settings {
            max_items: 500,
            max_days: 30,
            max_mb: 500,
            max_item_mb: 50,
            version: VERSION,
            mark_ms: 600,
            hold_marks: false,
            show_ms: 180,
            joiner: Joiner::NewLine,
            plain_only: false,
            look: Look::System,
            tint: Tint::Magpie,
            motion: true,
            paused: false,
            setup_done: false,
            login_asked: false,
            frosted: false,
            skip_apps: [
                "com.apple.Passwords",
                "com.apple.keychainaccess",
                "com.1password.1password",
                "com.agilebits.onepassword7",
                "com.bitwarden.desktop",
                "com.lastpass.LastPass",
                "com.dashlane.dashlanephonefinal",
                "org.keepassxc.keepassxc",
                "in.sinew.Enpass-Desktop",
                "me.proton.pass.electron",
            ]
            .map(String::from)
            .to_vec(),
            ask_titles: false,
            read_pictures: true,
            keys: Keys::default(),
        }
    }
}

impl Settings {
    pub fn load(text: &str) -> Settings {
        let mut s: Settings = serde_json::from_str(text).unwrap_or_default();
        if s.version < 1 {
            // Up to 3.0.3, holding ⌘V for half a second quietly picked the first entry, and holding V on
            // another picked that too. Both were then pasted, which looked like pasting twice.
            s.mark_ms = 600;
            s.hold_marks = false;
            if s.show_ms == 160 {
                s.show_ms = 180;
            }
            s.version = VERSION;
        }
        s.max_items = s.max_items.clamp(20, 5000);
        s.max_mb = s.max_mb.clamp(20, 20_000);
        s.max_item_mb = s.max_item_mb.clamp(1, 500);
        s.mark_ms = s.mark_ms.clamp(150, 1500);
        s.show_ms = s.show_ms.clamp(0, 1000);
        s.keys = s.keys.repaired();
        s
    }
    pub fn save(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
    pub fn joiner_text(&self) -> &'static str {
        match self.joiner {
            Joiner::NewLine => "\n",
            Joiner::Space => " ",
            Joiner::Nothing => "",
        }
    }
}

/// Clipboard types that mean "do not keep this": the shared nspasteboard.org names that password managers
/// use, and older private ones.
pub fn is_private_type(t: &str) -> bool {
    matches!(
        t,
        "org.nspasteboard.ConcealedType"
            | "org.nspasteboard.TransientType"
            | "org.nspasteboard.AutoGeneratedType"
            | "com.agilebits.onepassword"
            | "de.petermaurer.TransientPasteboardType"
            | "com.typeit4me.clipping"
            | "Pasteboard generator type"
            | "com.apple.sensitive"
            | "com.apple.password"
    )
}
