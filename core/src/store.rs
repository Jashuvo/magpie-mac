//! History on disk. Everything that came from the clipboard is encrypted with AES-256-GCM: one file for
//! the list, one file per large piece (pictures, rich text, long text). Most changes are small, so between
//! whole writes of the list only what changed is added to a second file.
use crate::model::{BlobId, Item, ItemId};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const MAGIC: &[u8; 4] = b"MGP1";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Index {
    pub version: u32,
    pub next_id: ItemId,
    pub items: Vec<Item>,
    /// Names of collections 1..; collection 0 is always All.
    pub collections: Vec<String>,
    /// Which version of the sorting rules put the entries on their shelves.
    #[serde(default)]
    pub sorted: u32,
}

impl Default for Index {
    fn default() -> Self {
        Index { version: 1, next_id: 1, items: vec![], collections: vec!["Work".into(), "Personal".into()], sorted: crate::classify::RULES }
    }
}

#[derive(Debug, PartialEq)]
pub enum Opened {
    New,
    Good,
    /// The main file was damaged and the previous copy was used.
    FromBackup,
    /// Neither file could be read with this key. They were set aside, not deleted.
    SetAside(PathBuf),
}

#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
    cipher: Arc<Aes256Gcm>,
    log: Arc<Mutex<Log>>,
}

/// Where the file of changes stands.
#[derive(Default)]
struct Log {
    /// Ties the changes to the list they were made to.
    base: [u8; 12],
    n: u32,
    bytes: u64,
    /// Size of the whole list as last written.
    whole: u64,
    /// The next save writes the whole list.
    fresh: bool,
}

/// One small save: what is new or different, and how the order changed.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Change {
    next: ItemId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    names: Option<Vec<String>>,
    /// Entries now at the very top, in this order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    top: Vec<ItemId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    gone: Vec<ItemId>,
    /// The complete order, when `top` and `gone` can't say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    order: Option<Vec<ItemId>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    put: Vec<Item>,
}

/// Makes many changes one after another without going through the whole history for each.
struct Replay {
    have: HashMap<ItemId, Item>,
    order: Vec<ItemId>,
}

impl Replay {
    fn new(i: &mut Index) -> Replay {
        let order = i.items.iter().map(|x| x.id).collect();
        Replay { have: std::mem::take(&mut i.items).into_iter().map(|x| (x.id, x)).collect(), order }
    }
    fn apply(&mut self, c: Change, i: &mut Index) {
        i.next_id = c.next;
        if let Some(n) = c.names {
            i.collections = n;
        }
        self.have.extend(c.put.into_iter().map(|x| (x.id, x)));
        match c.order {
            Some(o) => self.order = o,
            None if c.top.is_empty() && c.gone.is_empty() => {}
            None => self.order = moved(&self.order, &c.top, &c.gone),
        }
        for g in &c.gone {
            self.have.remove(g);
        }
    }
    fn done(mut self, i: &mut Index) {
        i.items = self.order.iter().filter_map(|id| self.have.remove(id)).collect();
    }
}

fn moved(old: &[ItemId], top: &[ItemId], gone: &[ItemId]) -> Vec<ItemId> {
    if top.len() + gone.len() < 8 {
        let out = |i: &ItemId| top.contains(i) || gone.contains(i);
        return top.iter().copied().chain(old.iter().copied().filter(|i| !out(i))).collect();
    }
    let out: HashSet<ItemId> = top.iter().chain(gone).copied().collect();
    top.iter().copied().chain(old.iter().copied().filter(|i| !out.contains(i))).collect()
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).expect("system random numbers");
    b
}

pub fn new_key() -> [u8; 32] {
    random()
}

pub fn key_to_hex(k: &[u8; 32]) -> String {
    k.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn key_from_hex(s: &str) -> Option<[u8; 32]> {
    let s = s.trim();
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut k = [0u8; 32];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(k)
}

fn private_dir(p: &Path) -> io::Result<()> {
    fs::create_dir_all(p)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(p, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes beside the target, then swaps it in, so a crash never leaves half a file.
pub fn write_whole(path: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("tmp{:x}", u32::from_le_bytes(random())));
    let r = (|| {
        let mut o = fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let mut f = o.open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

impl Store {
    pub fn exists(dir: &Path) -> bool {
        dir.join("history.mgp").exists() || dir.join("history.bak").exists()
    }

    pub fn open(dir: &Path, key: &[u8; 32]) -> io::Result<(Store, Index, Opened)> {
        private_dir(dir)?;
        private_dir(&dir.join("blobs"))?;
        let s = Store { dir: dir.to_path_buf(), cipher: Arc::new(Aes256Gcm::new(key.into())), log: Arc::default() };
        if !Self::exists(dir) {
            return Ok((s, Index::default(), Opened::New));
        }
        if let Some(i) = s.read_index("history.mgp", &["history.log"]) {
            return Ok((s, i, Opened::Good));
        }
        // The changes made to the backup may still be under either name.
        if let Some(i) = s.read_index("history.bak", &["history.bak.log", "history.log"]) {
            s.log().fresh = true;
            return Ok((s, i, Opened::FromBackup));
        }
        let mut n = 1;
        let aside = loop {
            let p = dir.join(format!("unreadable-{n}"));
            if !p.exists() {
                break p;
            }
            n += 1;
        };
        private_dir(&aside)?;
        for f in ["history.mgp", "history.bak", "history.log", "history.bak.log", "blobs"] {
            let from = dir.join(f);
            if from.exists() {
                fs::rename(&from, aside.join(f))?;
            }
        }
        private_dir(&dir.join("blobs"))?;
        Ok((s, Index::default(), Opened::SetAside(aside)))
    }

    fn log(&self) -> std::sync::MutexGuard<'_, Log> {
        self.log.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn read_index(&self, name: &str, logs: &[&str]) -> Option<Index> {
        let raw = fs::read(self.dir.join(name)).ok()?;
        let mut i: Index = serde_json::from_slice(&self.unseal(&raw, "index")?).ok()?;
        let mut l = Log { base: raw[4..16].try_into().ok()?, whole: raw.len() as u64, ..Log::default() };
        let mut replay = Replay::new(&mut i);
        for f in logs {
            let Ok(raw) = fs::read(self.dir.join(f)) else { continue };
            let mut rest = &raw[..];
            while rest.len() > 4 {
                let n = u32::from_le_bytes(rest[..4].try_into().ok()?) as usize;
                let Some(c) = rest.get(4..4 + n).and_then(|r| self.unseal(r, &role(&l))).and_then(|p| serde_json::from_slice::<Change>(&p).ok()) else { break };
                replay.apply(c, &mut i);
                l.n += 1;
                l.bytes += 4 + n as u64;
                rest = &rest[4 + n..];
            }
            // A last change cut short by a crash, or a file that belongs to an older list: start a clean one.
            l.fresh |= !rest.is_empty();
            if l.n > 0 {
                break;
            }
        }
        replay.done(&mut i);
        // An older sorting is about to be redone, which touches everything.
        l.fresh |= i.sorted != crate::classify::RULES;
        *self.log() = l;
        Some(i)
    }

    fn seal(&self, plain: &[u8], role: &str) -> Vec<u8> {
        let nonce: [u8; 12] = random();
        let body = self
            .cipher
            .encrypt(Nonce::from_slice(&nonce), Payload { msg: plain, aad: role.as_bytes() })
            .expect("encrypt");
        let mut out = Vec::with_capacity(16 + body.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&body);
        out
    }

    fn unseal(&self, raw: &[u8], role: &str) -> Option<Vec<u8>> {
        if raw.len() < 32 || &raw[..4] != MAGIC {
            return None;
        }
        self.cipher.decrypt(Nonce::from_slice(&raw[4..16]), Payload { msg: &raw[16..], aad: role.as_bytes() }).ok()
    }

    /// `plain` is the index as JSON; making it is kept apart so the caller can do it under a short lock.
    pub fn save_index(&self, plain: &[u8]) -> io::Result<()> {
        let main = self.dir.join("history.mgp");
        let sealed = self.seal(plain, "index");
        if main.exists() {
            // Keep the last good copy, but never replace a good backup with a damaged file.
            if fs::read(&main).ok().and_then(|r| self.unseal(&r, "index")).is_some() {
                let _ = fs::rename(&main, self.dir.join("history.bak"));
            }
        }
        let log = self.dir.join("history.log");
        if log.exists() {
            let _ = fs::rename(&log, self.dir.join("history.bak.log"));
        } else {
            let _ = fs::remove_file(self.dir.join("history.bak.log"));
        }
        write_whole(&main, &sealed)?;
        *self.log() = Log { base: sealed[4..16].try_into().unwrap(), whole: sealed.len() as u64, ..Log::default() };
        Ok(())
    }

    /// Adds one small change to the file beside the list.
    fn add_change(&self, plain: &[u8]) -> io::Result<()> {
        let mut l = self.log();
        let sealed = self.seal(plain, &role(&l));
        let mut o = fs::OpenOptions::new();
        // The first change to a list starts the file over, whatever an earlier list left there.
        o.create(true).write(true).append(l.n > 0).truncate(l.n == 0);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let mut both = (sealed.len() as u32).to_le_bytes().to_vec();
        both.extend(sealed);
        o.open(self.dir.join("history.log"))?.write_all(&both)?;
        l.n += 1;
        l.bytes += both.len() as u64;
        Ok(())
    }

    /// Makes the backup the same as the list, so what was deleted is in neither.
    fn renew_backup(&self) {
        let (a, b) = (self.dir.join("history.mgp"), self.dir.join("history.bak"));
        if fs::read(a).and_then(|d| write_whole(&b, &d)).is_ok() {
            let _ = fs::remove_file(self.dir.join("history.bak.log"));
        }
    }

    fn blob_path(&self, id: BlobId) -> PathBuf {
        self.dir.join("blobs").join(format!("{id:016x}"))
    }

    pub fn put(&self, data: &[u8]) -> io::Result<BlobId> {
        loop {
            // Kept under 2^53 so any JSON reader holds it exactly.
            let id = u64::from_le_bytes(random()) >> 11;
            let p = self.blob_path(id);
            if id != 0 && !p.exists() {
                write_whole(&p, &self.seal(data, &format!("blob:{id}")))?;
                return Ok(id);
            }
        }
    }

    pub fn get(&self, id: BlobId) -> io::Result<Vec<u8>> {
        let raw = fs::read(self.blob_path(id))?;
        self.unseal(&raw, &format!("blob:{id}")).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "stored piece could not be decrypted"))
    }

    /// Deletes pieces no entry uses any more. Returns how many went.
    pub fn sweep(&self, live: &HashSet<BlobId>) -> usize {
        let mut n = 0;
        let Ok(rd) = fs::read_dir(self.dir.join("blobs")) else { return 0 };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let gone = match u64::from_str_radix(&name, 16) {
                Ok(id) if name.len() == 16 => !live.contains(&id),
                _ => name.contains(".tmp"),
            };
            if gone && fs::remove_file(e.path()).is_ok() {
                n += 1;
            }
        }
        n
    }

    pub fn disk_bytes(&self) -> u64 {
        fn dir(p: &Path) -> u64 {
            fs::read_dir(p).map(|r| r.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()).unwrap_or(0)
        }
        dir(&self.dir) + dir(&self.dir.join("blobs"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

fn role(l: &Log) -> String {
    format!("change:{}:{}", l.base.iter().map(|b| format!("{b:02x}")).collect::<String>(), l.n)
}

/// Remembers what is on disk, and works out the least that has to be written.
pub struct Saver {
    store: Store,
    known: HashMap<ItemId, u64>,
    order: Vec<ItemId>,
    names: Vec<String>,
}

/// What a save will write, made while the history can't change. Writing it can take its time.
pub enum Writing {
    Whole(Vec<u8>, bool),
    Change(Vec<u8>),
}

/// A quick mark of what an entry holds. Any single difference gives another mark, since every step can be undone.
struct Mark(u64);

impl std::hash::Hasher for Mark {
    fn write(&mut self, b: &[u8]) {
        let mut c = b.chunks_exact(8);
        for w in &mut c {
            self.write_u64(u64::from_le_bytes(w.try_into().unwrap()));
        }
        let mut last = [0u8; 8];
        last[..c.remainder().len()].copy_from_slice(c.remainder());
        self.write_u64(u64::from_le_bytes(last) ^ (b.len() as u64) << 56);
    }
    fn write_u64(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(23) ^ w).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    fn write_u8(&mut self, w: u8) {
        self.write_u64(w as u64);
    }
    fn write_u32(&mut self, w: u32) {
        self.write_u64(w as u64);
    }
    fn write_usize(&mut self, w: usize) {
        self.write_u64(w as u64);
    }
    fn write_i64(&mut self, w: i64) {
        self.write_u64(w as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

fn print_of(i: &Item) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut m = Mark(0x5bd1_e995);
    i.hash(&mut m);
    m.finish()
}

/// More small changes than this and the next save writes everything, so starting stays quick.
const MANY: u32 = 400;

impl Saver {
    /// `index` must be what `Store::open` gave.
    pub fn new(store: &Store, index: &Index) -> Saver {
        Saver { store: store.clone(), known: index.items.iter().map(|i| (i.id, print_of(i))).collect(), order: index.items.iter().map(|i| i.id).collect(), names: index.collections.clone() }
    }

    /// `wipe`: something was deleted by the person, so no trace of it may stay in an older file.
    pub fn plan(&mut self, index: &Index, wipe: bool) -> Option<Writing> {
        let mut c = Change { next: index.next_id, ..Change::default() };
        for i in &index.items {
            let h = print_of(i);
            if self.known.insert(i.id, h) != Some(h) {
                c.put.push(i.clone());
            }
        }
        let order: Vec<ItemId> = index.items.iter().map(|i| i.id).collect();
        if order != self.order {
            let now: HashSet<ItemId> = order.iter().copied().collect();
            c.gone = self.order.iter().copied().filter(|i| !now.contains(i)).collect();
            for g in &c.gone {
                self.known.remove(g);
            }
            // Pasting and copying only bring entries to the top, so a few at the top nearly always say it all.
            match (0..=order.len().min(64)).find(|n| moved(&self.order, &order[..*n], &c.gone) == order) {
                Some(n) => c.top = order[..n].to_vec(),
                None => c.order = Some(order.clone()),
            }
        }
        let named = index.collections != self.names;
        if named {
            c.names = Some(index.collections.clone());
        }
        let nothing = c.put.is_empty() && order == self.order && !named;
        self.order = order;
        self.names = index.collections.clone();
        let l = self.store.log();
        let first = !self.store.dir.join("history.mgp").exists();
        let whole = |wipe| serde_json::to_vec(index).ok().map(|v| Writing::Whole(v, wipe));
        if wipe || l.fresh || first || l.n >= MANY {
            return whole(wipe);
        }
        if nothing {
            return None;
        }
        let small = serde_json::to_vec(&c).ok()?;
        if l.bytes + small.len() as u64 > (l.whole / 2).max(256 * 1024) {
            return whole(false);
        }
        Some(Writing::Change(small))
    }

    pub fn write(&self, w: &Writing) -> io::Result<()> {
        let r = match w {
            Writing::Whole(v, wipe) => self.store.save_index(v).map(|_| if *wipe { self.store.renew_backup() }),
            Writing::Change(v) => self.store.add_change(v),
        };
        if r.is_err() {
            self.store.log().fresh = true;
        }
        r
    }
}
