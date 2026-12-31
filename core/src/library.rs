//! The history while the app runs: adding, ordering, pinning, filing, grouping, deleting.
use crate::classify::{classify, RULES};
use crate::model::*;
use crate::settings::Settings;
use crate::store::{Index, Store};
use std::collections::HashSet;
use std::io;

pub struct Library {
    pub index: Index,
    /// The entry that is on the clipboard right now, if we have it.
    pub on_clipboard: Option<ItemId>,
    /// Set when the clipboard holds something we did not keep. Shown as the first row, never stored.
    pub unsaved: Option<String>,
    trash: Vec<Vec<Item>>,
    dirty: bool,
    wipe: bool,
}

impl Library {
    pub fn new(mut index: Index) -> Self {
        // Entries kept by an older Magpie are sorted again by today's rules.
        let old = index.sorted != RULES;
        if old {
            for i in index.items.iter_mut().flat_map(|i| if i.members.is_empty() { std::slice::from_mut(i) } else { &mut i.members[..] }) {
                if i.kind.is_textual() {
                    i.kind = classify(&i.text);
                }
            }
            index.sorted = RULES;
        }
        Library { index, on_clipboard: None, unsaved: None, trash: vec![], dirty: old, wipe: false }
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
    /// True once after something was deleted for good.
    pub fn take_wipe(&mut self) -> bool {
        std::mem::take(&mut self.wipe)
    }
    pub fn want_wipe(&mut self) {
        self.wipe = true;
    }
    pub fn touch_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn get(&self, id: ItemId) -> Option<&Item> {
        self.index.items.iter().find(|i| i.id == id)
    }
    pub fn get_mut(&mut self, id: ItemId) -> Option<&mut Item> {
        self.dirty = true;
        self.index.items.iter_mut().find(|i| i.id == id)
    }
    pub fn len(&self) -> usize {
        self.index.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.index.items.is_empty()
    }

    /// Turns clipboard content into an entry and writes its large pieces. Does not touch the list, so
    /// it can run without holding it.
    pub fn prepare(new: NewContent, store: &Store, now: Ms) -> io::Result<Option<Item>> {
        if new.is_empty() {
            return Ok(None);
        }
        let NewContent { text, mut reps, files, pixels, pages, thumb, page, weight, app, app_id } = new;
        let text = text.unwrap_or_default();
        let mut it = Item { app, app_id, weight, ..Item::blank(Kind::Text, now) };
        let pick = |reps: &[(String, Vec<u8>)], t: &str| reps.iter().position(|r| r.0 == t && !r.1.is_empty());
        if !files.is_empty() {
            it.kind = Kind::Files;
            it.hash = files.iter().fold(1, |h, f| fnv(h, f.as_bytes()).wrapping_add(1));
            it.title = if files.len() == 1 { file_name(&files[0]).to_string() } else { format!("{} and {} more", file_name(&files[0]), files.len() - 1) };
            it.files = files;
            it.pixels = pixels;
            it.pages = pages;
            reps.clear();
        } else if !text.trim().is_empty() {
            it.kind = classify(&text);
            if it.kind == Kind::Link {
                it.page = title_of(&page).chars().take(160).collect();
            }
            it.title = title_of(&text);
            it.hash = fnv(2, text.as_bytes());
            it.text_len = text.len() as u64;
            it.text = clip(&text, INLINE_TEXT).to_string();
            if text.len() > INLINE_TEXT {
                it.text_blob = Some(store.put(text.as_bytes())?);
            }
            // A picture of the text (spreadsheets add one) is not worth keeping beside the text itself.
            reps.retain(|r| matches!(r.0.as_str(), uti::HTML | uti::RTF | uti::RTFD | uti::URL) && !r.1.is_empty());
        } else if let Some(i) = pick(&reps, uti::PDF) {
            it.kind = Kind::Pdf;
            it.pages = pages;
            it.hash = fnv(3, &reps[i].1);
            it.title = match pages {
                Some(1) => "PDF, 1 page".into(),
                Some(n) => format!("PDF, {n} pages"),
                None => "PDF".into(),
            };
            reps = vec![reps.swap_remove(i)];
        } else if let Some(i) = [uti::GIF, uti::PNG, uti::JPEG, uti::TIFF].iter().find_map(|t| pick(&reps, t)) {
            it.kind = Kind::Image;
            it.pixels = pixels;
            it.hash = fnv(4, &reps[i].1);
            it.title = match pixels {
                Some((w, h)) => format!("Image, {w} × {h}"),
                None => "Image".into(),
            };
            reps = vec![reps.swap_remove(i)];
        } else {
            return Ok(None);
        }
        for (uti, data) in reps {
            it.bytes += data.len() as u64;
            it.reps.push(Rep { uti, len: data.len() as u64, blob: store.put(&data)? });
        }
        it.bytes += it.text_len;
        if let Some(t) = thumb.filter(|t| !t.is_empty()) {
            it.thumb = Some(store.put(&t)?);
        }
        Ok(Some(it))
    }

    /// Puts a prepared entry at the top. The same content copied again moves up instead of doubling.
    pub fn insert(&mut self, mut it: Item) -> ItemId {
        self.dirty = true;
        if it.kind != Kind::Group {
            if let Some(p) = self.index.items.iter().position(|o| o.kind != Kind::Group && o.hash == it.hash && o.text_len == it.text_len && o.files == it.files) {
                let mut old = self.index.items.remove(p);
                old.used = it.used;
                old.app = std::mem::take(&mut it.app);
                old.app_id = std::mem::take(&mut it.app_id);
                if !it.reps.is_empty() {
                    old.reps = it.reps;
                    old.bytes = it.bytes;
                }
                old.thumb = it.thumb.or(old.thumb);
                old.text_blob = it.text_blob.or(old.text_blob);
                if !it.page.is_empty() {
                    old.page = it.page;
                }
                old.weight = it.weight.or(old.weight);
                let id = old.id;
                self.index.items.insert(0, old);
                return id;
            }
        }
        it.id = self.index.next_id;
        self.index.next_id += 1;
        let id = it.id;
        self.index.items.insert(0, it);
        id
    }

    pub fn add(&mut self, new: NewContent, store: &Store, now: Ms) -> io::Result<Option<ItemId>> {
        Ok(Self::prepare(new, store, now)?.map(|i| self.insert(i)))
    }

    /// Moves entries to the top after they are pasted; the first given ends up highest.
    pub fn used(&mut self, ids: &[ItemId], now: Ms) {
        for id in ids.iter().rev() {
            if let Some(p) = self.index.items.iter().position(|i| i.id == *id) {
                let mut it = self.index.items.remove(p);
                it.used = now;
                self.index.items.insert(0, it);
                self.dirty = true;
            }
        }
    }

    /// The kinds that hold something in a collection, with how much.
    pub fn shelves(&self, collection: u8) -> Vec<(Shelf, usize)> {
        Shelf::counts(self.index.items.iter().filter(|i| collection == 0 || i.filed & (1 << collection) != 0))
    }
    /// How many entries are in each collection; the first is everything.
    pub fn filed_counts(&self) -> Vec<usize> {
        (0..=self.index.collections.len()).map(|c| self.index.items.iter().filter(|i| c == 0 || i.filed & (1 << c) != 0).count()).collect()
    }

    /// The order shown: what is on the clipboard, then pinned, then the rest by last use.
    pub fn order(&self, collection: u8, kind: Option<Shelf>) -> Vec<ItemId> {
        self.ordered(collection).into_iter().filter(|i| kind.is_none_or(|k| k.has(i))).map(|i| i.id).collect()
    }

    pub fn ordered(&self, collection: u8) -> Vec<&Item> {
        let mut out: Vec<&Item> = Vec::with_capacity(self.index.items.len());
        let here = |i: &&Item| collection == 0 || i.filed & (1 << collection) != 0;
        out.extend(self.on_clipboard.and_then(|h| self.get(h)).filter(here));
        let first = out.first().map(|i| i.id);
        for pinned in [true, false] {
            out.extend(self.index.items.iter().filter(here).filter(|i| i.pinned == pinned && Some(i.id) != first));
        }
        out
    }

    pub fn toggle_pin(&mut self, id: ItemId) -> bool {
        self.get_mut(id).map(|i| {
            i.pinned = !i.pinned;
            i.pinned
        }).unwrap_or(false)
    }

    /// Writes the person's own words on an entry. Nothing written takes the note away.
    pub fn set_note(&mut self, id: ItemId, note: &str) {
        let n: String = note.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
        if let Some(i) = self.get_mut(id) {
            i.note = n;
        }
    }
    pub fn set_page(&mut self, id: ItemId, page: &str) {
        let p: String = title_of(page).chars().take(160).collect();
        if let (Some(i), false) = (self.get_mut(id), p.is_empty()) {
            i.page = p;
        }
    }

    /// Files an entry in a collection, or takes it out when it is there already. Returns true when it is now in.
    pub fn toggle_filed(&mut self, id: ItemId, collection: u8) -> bool {
        if collection == 0 || collection as usize > self.index.collections.len() {
            return false;
        }
        self.get_mut(id).map(|i| {
            i.filed ^= 1 << collection;
            i.filed & (1 << collection) != 0
        }).unwrap_or(false)
    }

    pub fn add_collection(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || self.index.collections.len() >= 8 {
            return false;
        }
        self.dirty = true;
        self.index.collections.push(name.chars().take(24).collect());
        true
    }
    pub fn rename_collection(&mut self, n: u8, name: &str) {
        let name = name.trim();
        if let (Some(c), false) = (self.index.collections.get_mut((n as usize).wrapping_sub(1)), name.is_empty()) {
            *c = name.chars().take(24).collect();
            self.dirty = true;
        }
    }
    /// Entries in it stay in All; the collections after it move up one.
    pub fn remove_collection(&mut self, n: u8) {
        let k = n as usize;
        if k == 0 || k > self.index.collections.len() {
            return;
        }
        self.index.collections.remove(k - 1);
        for i in &mut self.index.items {
            let low = i.filed & ((1u16 << k) - 1);
            let high = (i.filed as u32 >> (k + 1) << k) as u16;
            i.filed = low | high;
        }
        self.dirty = true;
    }

    pub fn remove(&mut self, ids: &[ItemId]) {
        let (gone, kept): (Vec<Item>, Vec<Item>) = std::mem::take(&mut self.index.items).into_iter().partition(|i| ids.contains(&i.id));
        self.index.items = kept;
        if !gone.is_empty() {
            self.dirty = true;
            self.trash.push(gone);
            if self.trash.len() > 20 {
                self.trash.remove(0);
            }
        }
    }

    /// Brings back the last delete.
    pub fn undo_remove(&mut self) -> Option<ItemId> {
        let back = self.trash.pop()?;
        let id = back.first().map(|i| i.id);
        for it in back {
            let p = self.index.items.iter().position(|o| o.used <= it.used).unwrap_or(self.index.items.len());
            self.index.items.insert(p, it);
        }
        self.dirty = true;
        id
    }
    pub fn can_undo(&self) -> bool {
        !self.trash.is_empty()
    }
    /// Called when the list closes, so deleted content really leaves the disk soon after.
    pub fn empty_trash(&mut self) -> bool {
        let some = !std::mem::take(&mut self.trash).is_empty();
        self.wipe |= some;
        some
    }

    pub fn clear(&mut self, keep_pinned: bool) {
        self.index.items.retain(|i| keep_pinned && (i.pinned || i.filed != 0));
        self.trash.clear();
        self.dirty = true;
        self.wipe = true;
    }

    /// Folds entries into one that pastes them all, in this order.
    pub fn group(&mut self, ids: &[ItemId], now: Ms) -> Option<ItemId> {
        let mut members: Vec<Item> = vec![];
        for id in ids {
            let it = self.get(*id)?.clone();
            if it.kind == Kind::Group {
                members.extend(it.members);
            } else {
                members.push(it);
            }
        }
        if members.len() < 2 {
            return None;
        }
        let pinned = ids.iter().any(|i| self.get(*i).is_some_and(|i| i.pinned));
        let filed = ids.iter().filter_map(|i| self.get(*i)).fold(0, |f, i| f | i.filed);
        self.index.items.retain(|i| !ids.contains(&i.id));
        let names: Vec<String> = members.iter().map(|m| m.title.chars().take(40).collect()).collect();
        let g = Item {
            title: names.join(" + "), pinned, filed,
            hash: members.iter().fold(9, |h, m| fnv(h, &m.hash.to_le_bytes())),
            bytes: members.iter().map(|m| m.bytes).sum(),
            members,
            ..Item::blank(Kind::Group, now)
        };
        Some(self.insert(g))
    }

    pub fn ungroup(&mut self, id: ItemId, now: Ms) -> Vec<ItemId> {
        let Some(p) = self.index.items.iter().position(|i| i.id == id && i.kind == Kind::Group) else { return vec![] };
        let g = self.index.items.remove(p);
        let mut out = vec![];
        for mut m in g.members.into_iter().rev() {
            m.used = now;
            out.push(self.insert(m));
        }
        out.reverse();
        out
    }

    /// Lets go of what is past the limits. Pinned and filed entries always stay.
    pub fn trim(&mut self, s: &Settings, now: Ms) -> usize {
        let before = self.index.items.len();
        let oldest = if s.max_days == 0 { Ms::MIN } else { now - s.max_days as i64 * 86_400_000 };
        let cap = s.max_mb * 1_000_000;
        let mut n = 0;
        let mut bytes = 0u64;
        self.index.items.retain(|i| {
            if i.pinned || i.filed != 0 {
                return true;
            }
            n += 1;
            bytes += i.bytes;
            i.used >= oldest && n <= s.max_items && (bytes <= cap || n == 1)
        });
        let gone = before - self.index.items.len();
        self.dirty |= gone > 0;
        gone
    }

    pub fn live_blobs(&self) -> HashSet<BlobId> {
        let mut v = vec![];
        for i in self.index.items.iter().chain(self.trash.iter().flatten()) {
            i.blobs(&mut v);
        }
        v.into_iter().collect()
    }
}

/// The whole text of an entry, reading the long remainder from disk when there is one.
pub fn full_text(it: &Item, store: &Store) -> String {
    if let Some(b) = it.text_blob {
        if let Ok(s) = store.get(b).map(|v| String::from_utf8_lossy(&v).into_owned()) {
            return s;
        }
    }
    if it.kind == Kind::Files {
        return it.files.join("\n");
    }
    if it.kind == Kind::Group {
        return it.members.iter().map(|m| full_text(m, store)).collect::<Vec<_>>().join("\n");
    }
    if it.text.is_empty() {
        return it.found_text.clone().unwrap_or_default();
    }
    it.text.clone()
}
