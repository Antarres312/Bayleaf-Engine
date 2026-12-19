//! The game's files. Everything a running game reads or writes goes through here: on a desktop
//! system that is the file system, and in a browser, which has none, a store in memory that the web
//! player fills from the game's pack before the game starts. Editor-only code (importing,
//! exporting, building scripts) may use `std::fs` directly.

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// A desktop system: the file system, under a game's pack when the player mounted one (an exported
/// game's files, read from memory). Writes (saved values) go to the disk.
#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use std::sync::{PoisonError, RwLock, RwLockReadGuard};

    use super::memory::{Part, Store};
    use super::{Path, PathBuf, SystemTime, io};

    static PACK: RwLock<Store> = RwLock::new(Store::new());

    fn pack() -> RwLockReadGuard<'static, Store> {
        PACK.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts a file of a game's pack in memory, where reads find it before the disk.
    pub fn mount(path: &Path, bytes: Vec<u8>) {
        PACK.write().unwrap_or_else(PoisonError::into_inner).mount(path, bytes);
    }

    /// Puts a file of a game's pack where reads find it before the disk, read by `part` when asked.
    pub fn mount_part(path: &Path, part: Part) {
        PACK.write().unwrap_or_else(PoisonError::into_inner).mount_part(path, part);
    }

    /// Takes a mounted file away; whether there was one.
    pub fn unmount(path: &Path) -> bool {
        PACK.write().unwrap_or_else(PoisonError::into_inner).unmount(path)
    }

    pub fn read(path: &Path) -> io::Result<Vec<u8>> {
        // A part is read with the store let go, so other reads need not wait for it.
        let held = pack().held(path);
        match held {
            Some(held) => held.read(),
            None => std::fs::read(path),
        }
    }

    pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
        std::fs::write(path, bytes)
    }

    pub fn len(path: &Path) -> io::Result<u64> {
        pack().len(path).or_else(|_| std::fs::metadata(path).map(|m| m.len()))
    }

    /// A packed file never changes while the game runs.
    pub fn modified(path: &Path) -> Option<SystemTime> {
        if pack().is_file(path) {
            return None;
        }
        std::fs::metadata(path).and_then(|m| m.modified()).ok()
    }

    pub fn is_file(path: &Path) -> bool {
        pack().is_file(path) || path.is_file()
    }

    pub fn is_dir(path: &Path) -> bool {
        pack().is_dir(path) || path.is_dir()
    }

    pub fn read_dir(path: &Path) -> io::Result<Vec<PathBuf>> {
        let packed = pack().read_dir(path);
        let disk: io::Result<Vec<PathBuf>> = std::fs::read_dir(path).and_then(|d| d.map(|entry| entry.map(|e| e.path())).collect());
        match (packed, disk) {
            (Ok(mut packed), Ok(disk)) => {
                packed.extend(disk.into_iter().filter(|p| !pack().is_file(p) && !pack().is_dir(p)));
                Ok(packed)
            }
            (Ok(packed), Err(_)) => Ok(packed),
            (Err(_), disk) => disk,
        }
    }

    pub fn create_dir_all(path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    pub fn remove_file(path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }
}

/// A store in memory: what a game's pack holds, and (in a browser) what the game wrote since.
mod memory {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use super::{Path, PathBuf, io, plain};

    /// A file of a pack read only when asked: its size, and how to read it (a part of a pack file).
    #[derive(Clone)]
    pub struct Part {
        pub len: u64,
        pub read: Arc<dyn Fn() -> io::Result<Vec<u8>> + Send + Sync>,
    }

    /// A file the store holds: its bytes, or a part read when asked.
    #[derive(Clone)]
    pub enum Held {
        Bytes(Arc<[u8]>),
        Part(Part),
    }

    impl Held {
        pub fn read(&self) -> io::Result<Vec<u8>> {
            match self {
                Held::Bytes(bytes) => Ok(bytes.to_vec()),
                Held::Part(part) => (part.read)(),
            }
        }

        fn len(&self) -> u64 {
            match self {
                Held::Bytes(bytes) => bytes.len() as u64,
                Held::Part(part) => part.len,
            }
        }
    }

    #[derive(Default)]
    pub struct Store {
        files: BTreeMap<PathBuf, Held>,
        /// Files written or removed since [`Store::take_written`] was last asked: a browser game
        /// keeps those that are there and forgets those that are not.
        #[cfg(any(target_arch = "wasm32", test))]
        written: Vec<PathBuf>,
    }

    fn missing(path: &Path) -> io::Error {
        io::Error::new(io::ErrorKind::NotFound, format!("the game has no file {}", path.display()))
    }

    impl Store {
        pub const fn new() -> Self {
            Self {
                files: BTreeMap::new(),
                #[cfg(any(target_arch = "wasm32", test))]
                written: Vec::new(),
            }
        }

        pub fn mount(&mut self, path: &Path, bytes: Vec<u8>) {
            self.files.insert(plain(path), Held::Bytes(bytes.into()));
        }

        pub fn mount_part(&mut self, path: &Path, part: Part) {
            self.files.insert(plain(path), Held::Part(part));
        }

        pub fn unmount(&mut self, path: &Path) -> bool {
            self.files.remove(&plain(path)).is_some()
        }

        /// What the store holds at `path`, to read with the store let go.
        pub fn held(&self, path: &Path) -> Option<Held> {
            self.files.get(&plain(path)).cloned()
        }

        #[cfg(any(target_arch = "wasm32", test))]
        pub fn take_written(&mut self) -> Vec<PathBuf> {
            std::mem::take(&mut self.written)
        }

        #[cfg(test)]
        pub fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
            self.files.get(&plain(path)).ok_or_else(|| missing(path))?.read()
        }

        #[cfg(any(target_arch = "wasm32", test))]
        pub fn write(&mut self, path: &Path, bytes: &[u8]) {
            let path = plain(path);
            self.files.insert(path.clone(), Held::Bytes(bytes.into()));
            if !self.written.contains(&path) {
                self.written.push(path);
            }
        }

        pub fn len(&self, path: &Path) -> io::Result<u64> {
            self.files.get(&plain(path)).map(Held::len).ok_or_else(|| missing(path))
        }

        pub fn is_file(&self, path: &Path) -> bool {
            self.files.contains_key(&plain(path))
        }

        /// A folder is there when a file is below it.
        pub fn is_dir(&self, path: &Path) -> bool {
            let folder = plain(path);
            self.files.keys().any(|f| f != &folder && f.starts_with(&folder))
        }

        pub fn read_dir(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
            let folder = plain(path);
            let mut entries: Vec<PathBuf> = self
                .files
                .keys()
                .filter(|f| *f != &folder)
                .filter_map(|f| f.strip_prefix(&folder).ok().and_then(|rest| rest.components().next()).map(|first| folder.join(first)))
                .collect();
            entries.dedup();
            if entries.is_empty() { Err(missing(path)) } else { Ok(entries) }
        }

        #[cfg(any(target_arch = "wasm32", test))]
        pub fn remove_file(&mut self, path: &Path) -> io::Result<()> {
            let path = plain(path);
            self.files.remove(&path).ok_or_else(|| missing(&path))?;
            if !self.written.contains(&path) {
                self.written.push(path);
            }
            Ok(())
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use super::memory::{Part, Store};
    use super::{Path, PathBuf, SystemTime, io};

    static STORE: Mutex<Store> = Mutex::new(Store::new());

    fn store() -> MutexGuard<'static, Store> {
        STORE.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts a file in the store, as the game's pack or the browser's saved data has it.
    pub fn mount(path: &Path, bytes: Vec<u8>) {
        store().mount(path, bytes);
    }

    /// Puts a file in the store, read by `part` when asked.
    pub fn mount_part(path: &Path, part: Part) {
        store().mount_part(path, part);
    }

    /// Takes a file away; whether there was one.
    pub fn unmount(path: &Path) -> bool {
        store().unmount(path)
    }

    /// The files written since this was last asked, so the player can keep them (saved values).
    pub fn take_written() -> Vec<PathBuf> {
        store().take_written()
    }

    pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
        let path = path.as_ref();
        let held = store().held(path);
        held.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("the game has no file {}", path.display())))?.read()
    }

    pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
        store().write(path, bytes);
        Ok(())
    }

    pub fn len(path: impl AsRef<Path>) -> io::Result<u64> {
        let path = path.as_ref();
        store().len(path)
    }

    /// The pack's files never change while the game runs.
    pub fn modified(_path: &Path) -> Option<SystemTime> {
        None
    }

    pub fn is_file(path: impl AsRef<Path>) -> bool {
        let path = path.as_ref();
        store().is_file(path)
    }

    pub fn is_dir(path: impl AsRef<Path>) -> bool {
        let path = path.as_ref();
        store().is_dir(path)
    }

    pub fn read_dir(path: impl AsRef<Path>) -> io::Result<Vec<PathBuf>> {
        let path = path.as_ref();
        store().read_dir(path)
    }

    /// Folders need no making in the store.
    pub fn create_dir_all(_path: &Path) -> io::Result<()> {
        Ok(())
    }

    pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        store().remove_file(path)
    }
}

#[cfg(target_arch = "wasm32")]
pub use imp::take_written;
pub use imp::{mount, mount_part, unmount};
pub use memory::Part;

/// Files read in place of others: a game's pictures and sounds in the language it plays in. Each
/// owner (a project folder) gives its own table of a file and the file read in its place; reading
/// a file of the table (its bytes, size, time, whether it is there) reads its stand-in when the
/// stand-in is there, else the file itself. Writes are never turned.
mod stand_ins {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{PoisonError, RwLock};

    use super::{Path, PathBuf, plain};

    type Table = BTreeMap<PathBuf, PathBuf>;

    static TABLES: RwLock<BTreeMap<PathBuf, Table>> = RwLock::new(BTreeMap::new());
    /// Whether any owner has a table, so reads without stand-ins take no lock.
    static ANY: AtomicBool = AtomicBool::new(false);

    pub fn set(owner: &Path, files: BTreeMap<PathBuf, PathBuf>) {
        let owner = plain(owner);
        let table: Table = files.iter().map(|(from, to)| (plain(from), plain(to))).filter(|(from, to)| from != to).collect();
        let mut tables = TABLES.write().unwrap_or_else(PoisonError::into_inner);
        if table.is_empty() {
            tables.remove(&owner);
        } else {
            tables.insert(owner, table);
        }
        ANY.store(!tables.is_empty(), Ordering::Release);
    }

    /// The stand-in given for `path`, there or not.
    pub fn given(path: &Path) -> Option<PathBuf> {
        if !ANY.load(Ordering::Acquire) {
            return None;
        }
        let path = plain(path);
        TABLES.read().unwrap_or_else(PoisonError::into_inner).values().find_map(|table| table.get(&path).cloned())
    }
}

/// Files a running game may not read now: those of a content pack that is not loaded. The engine
/// sets one gate for a game (an exported game with packs, or Play with packs as exported in the
/// editor); a read, size or check of a gated file finds no file, and the gate's reason (which
/// names the file and the packs holding it) is noted once per file for the console.
mod gate {
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, PoisonError, RwLock};

    use super::{Path, PathBuf, plain};

    /// Says why a file may not be read now, or `None` when it may.
    pub type Gate = Arc<dyn Fn(&Path) -> Option<String> + Send + Sync>;

    static GATE: RwLock<Option<Gate>> = RwLock::new(None);
    /// Whether a gate is set, so reads without one take no lock.
    static ON: AtomicBool = AtomicBool::new(false);
    /// The files refused since the gate was set (each noted once), and the reasons not yet taken.
    static NOTED: Mutex<(BTreeSet<PathBuf>, Vec<String>)> = Mutex::new((BTreeSet::new(), Vec::new()));

    pub fn set(gate: Option<Gate>) {
        let mut held = GATE.write().unwrap_or_else(PoisonError::into_inner);
        ON.store(gate.is_some(), Ordering::Release);
        *held = gate;
        *NOTED.lock().unwrap_or_else(PoisonError::into_inner) = (BTreeSet::new(), Vec::new());
    }

    /// Why `path` may not be read now, noted for the console the first time.
    pub fn refused(path: &Path) -> Option<String> {
        if !ON.load(Ordering::Acquire) {
            return None;
        }
        let gate = GATE.read().unwrap_or_else(PoisonError::into_inner).clone()?;
        let why = gate(path)?;
        let mut noted = NOTED.lock().unwrap_or_else(PoisonError::into_inner);
        if noted.0.insert(plain(path)) {
            noted.1.push(why.clone());
        }
        Some(why)
    }

    pub fn take() -> Vec<String> {
        std::mem::take(&mut NOTED.lock().unwrap_or_else(PoisonError::into_inner).1)
    }
}

/// Sets the gate of the files a running game may not read now (see [`gate`]), or takes it away.
pub fn set_gate(gate: Option<gate::Gate>) {
    gate::set(gate);
}

pub use gate::Gate;

/// Why each file the gate refused since this was last asked could not be read, once per file.
pub fn take_refused() -> Vec<String> {
    gate::take()
}

fn refused(path: &Path) -> io::Result<()> {
    match gate::refused(path) {
        Some(why) => Err(io::Error::new(io::ErrorKind::NotFound, why)),
        None => Ok(()),
    }
}

/// Gives the files of `owner` (a project folder) their stand-ins: each key of `files` is read as
/// its value from now on, where the value is there. It replaces what `owner` gave before; an empty
/// table takes its stand-ins away.
pub fn set_stand_ins(owner: &Path, files: std::collections::BTreeMap<PathBuf, PathBuf>) {
    stand_ins::set(owner, files);
}

/// The file reads of `path` read: its stand-in when it has one that is there, else `path`.
pub fn stand_in(path: &Path) -> std::borrow::Cow<'_, Path> {
    match stand_ins::given(path) {
        Some(found) if imp::is_file(&found) => std::borrow::Cow::Owned(found),
        _ => std::borrow::Cow::Borrowed(path),
    }
}

/// The whole file.
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = stand_in(path.as_ref());
    refused(&path)?;
    imp::read(&path)
}

/// The whole file as UTF-8 text.
pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    let path = stand_in(path.as_ref());
    refused(&path)?;
    String::from_utf8(imp::read(&path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Writes the whole file, replacing what it held.
pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    let path = path.as_ref();
    imp::write(path, bytes.as_ref())
}

/// The file's size in bytes.
pub fn len(path: impl AsRef<Path>) -> io::Result<u64> {
    let path = stand_in(path.as_ref());
    refused(&path)?;
    imp::len(&path)
}

/// When the file last changed, where the system says (never in a browser, where files stay as packed).
pub fn modified(path: impl AsRef<Path>) -> Option<SystemTime> {
    let path = stand_in(path.as_ref());
    refused(&path).ok()?;
    imp::modified(&path)
}

/// How coarsely file systems may keep a file's time: to about 16 ms on Windows, 2 s on FAT.
const COARSE_TIME: std::time::Duration = std::time::Duration::from_secs(2);

/// A file's time as it was when the file was read, to tell later whether it changed since. A file
/// written again soon after it was read can keep the same time, so its time alone says nothing
/// until it is older than that coarseness when read: until then the file counts as changed and is
/// read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    modified: Option<SystemTime>,
    /// Only asked of the clock when the file has a time (a browser has neither).
    read_at: Option<SystemTime>,
}

impl Stamp {
    /// Taken just before `path` is read, so a write after it shows as a change.
    pub fn of(path: impl AsRef<Path>) -> Self {
        let modified = modified(path);
        Self { modified, read_at: modified.map(|_| SystemTime::now()) }
    }

    /// Whether `path` is surely as it was read; a file without a time never is.
    pub fn unchanged(&self, path: impl AsRef<Path>) -> bool {
        let (Some(then), Some(read_at)) = (self.modified, self.read_at) else { return false };
        modified(path) == Some(then) && then.checked_add(COARSE_TIME).is_some_and(|settled| settled <= read_at)
    }
}

/// What a file held when the editor last read or wrote it, to tell whether another program wrote
/// it since: its time and size, and a hash of its bytes. Time and size are asked each time, which
/// is cheap; the bytes are read and hashed again only when they differ, or while the file's time
/// is too new to trust ([`COARSE_TIME`]): two writes within one tick of a coarse clock, of the
/// same size, keep the same time, and only the hash tells them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnDisk {
    modified: Option<SystemTime>,
    len: u64,
    hash: u64,
    /// When the time and size were taken.
    at: SystemTime,
}

/// How a file stands against what [`OnDisk`] knows it held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Since {
    /// It holds the same bytes.
    Same,
    /// It holds other bytes, whose hash is given (the same for the same bytes, while this program
    /// runs).
    Changed(u64),
    /// It is gone, or cannot be read.
    Gone,
}

fn content_hash(bytes: &[u8]) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::hash::DefaultHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

impl OnDisk {
    /// Reads `path`: its bytes, and what it holds as read. Its time is taken before it is read, so
    /// a write while it is read shows as a change.
    pub fn read(path: impl AsRef<Path>) -> io::Result<(Vec<u8>, Self)> {
        let path = path.as_ref();
        let modified = modified(path);
        let at = SystemTime::now();
        let bytes = read(path)?;
        let disk = Self { modified, len: bytes.len() as u64, hash: content_hash(&bytes), at };
        Ok((bytes, disk))
    }

    /// What `path` holds just after `bytes` were written to it.
    pub fn written(path: impl AsRef<Path>, bytes: &[u8]) -> Self {
        Self { modified: modified(path), len: bytes.len() as u64, hash: content_hash(bytes), at: SystemTime::now() }
    }

    /// How `path` stands against what it held. When it holds the same bytes, its time and size are
    /// taken again, so a file whose time was too new to trust is trusted once it is old enough.
    pub fn check(&mut self, path: impl AsRef<Path>) -> Since {
        let path = path.as_ref();
        let Ok(len) = len(path) else { return Since::Gone };
        let modified = modified(path);
        let settled = self.modified.and_then(|m| m.checked_add(COARSE_TIME)).is_some_and(|settled| settled <= self.at);
        if settled && modified.is_some() && modified == self.modified && len == self.len {
            return Since::Same;
        }
        let at = SystemTime::now();
        let Ok(bytes) = read(path) else { return Since::Gone };
        let hash = content_hash(&bytes);
        if hash != self.hash || bytes.len() as u64 != self.len {
            return Since::Changed(hash);
        }
        *self = Self { modified, len, hash, at };
        Since::Same
    }
}

pub fn is_file(path: impl AsRef<Path>) -> bool {
    let path = stand_in(path.as_ref());
    refused(&path).is_ok() && imp::is_file(&path)
}

pub fn is_dir(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    imp::is_dir(path)
}

/// The files and folders directly in a folder.
pub fn read_dir(path: impl AsRef<Path>) -> io::Result<Vec<PathBuf>> {
    let path = path.as_ref();
    imp::read_dir(path)
}

pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    imp::create_dir_all(path)
}

pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    imp::remove_file(path)
}

/// `path` with `.` and `..` worked out without asking the file system, so the same file has one name.
pub fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// A path as a file names it, tidied: `\` written as `/`, and a run of separators as one (a
/// leading pair, which starts a network path, stays). Older editors wrote a drive path as
/// `C:/\/Folder/…`; it reads as `C:/Folder/…`.
pub fn tidy_named(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, c) in text.chars().enumerate() {
        let c = if c == '\\' { '/' } else { c };
        if c == '/' && index > 1 && out.ends_with('/') {
            continue;
        }
        out.push(c);
    }
    out
}

/// Whether a named path is absolute on any system: it starts with `/` or `\`, or with a drive
/// letter and a separator (`C:/`), so a project made on one system reads the same on another.
pub fn names_absolute(text: &str) -> bool {
    let bytes = text.as_bytes();
    matches!(bytes.first(), Some(b'/' | b'\\')) || (bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'/' | b'\\'))
}

#[cfg(test)]
mod tests {
    use super::memory::Store;
    use std::path::{Path, PathBuf};

    #[test]
    fn on_a_desktop_a_mounted_pack_comes_before_the_disk_and_writes_go_to_the_disk() {
        let dir = std::env::temp_dir().join(format!("bayleaf-files-pack-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(dir.join("saves")).unwrap();
        std::fs::write(dir.join("saves").join("progress.json"), "on disk").unwrap();
        super::mount(&dir.join("game.bproject"), b"packed".to_vec());
        assert_eq!(super::read(dir.join("game.bproject")).unwrap(), b"packed", "the pack is read from memory");
        assert!(!dir.join("game.bproject").exists() && super::is_file(dir.join("game.bproject")));
        assert_eq!(super::read(dir.join("saves").join("progress.json")).unwrap(), b"on disk", "what the pack lacks comes from the disk");
        let mut listed = super::read_dir(&dir).unwrap();
        listed.sort();
        assert_eq!(listed, [dir.join("game.bproject"), dir.join("saves")], "a folder lists both");
        super::write(dir.join("saves").join("new.json"), "kept").unwrap();
        assert!(dir.join("saves").join("new.json").is_file(), "saved values go to the disk");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A file with a stand-in reads as the stand-in while it is there; its owner's stand-ins
    /// change together, other owners keep theirs, and writes go to the file itself.
    #[test]
    fn a_gated_file_reads_as_missing_with_the_gates_reason_noted_once() {
        let dir = std::env::temp_dir().join(format!("bayleaf-files-gate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (shut, open) = (dir.join("shut.png"), dir.join("open.png"));
        std::fs::write(&shut, b"x").unwrap();
        std::fs::write(&open, b"y").unwrap();
        let gated = shut.clone();
        super::set_gate(Some(std::sync::Arc::new(move |path: &Path| (super::plain(path) == gated).then(|| "shut.png is in the pack Forest".to_owned()))));
        let error = super::read(&shut).unwrap_err();
        assert!(error.to_string().contains("Forest"), "{error}");
        assert!(!super::is_file(&shut) && super::len(&shut).is_err() && super::modified(&shut).is_none(), "it is not there at all");
        assert_eq!(super::read(&open).unwrap(), b"y", "other files read");
        assert_eq!(super::take_refused(), ["shut.png is in the pack Forest"], "noted once however often it is asked for");
        super::set_gate(None);
        assert_eq!(super::read(&shut).unwrap(), b"x");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_file_with_a_stand_in_reads_as_the_stand_in_while_it_is_there() {
        let dir = std::env::temp_dir().join(format!("bayleaf-files-stand-in-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(dir.join("pl")).unwrap();
        std::fs::write(dir.join("title.png"), b"english").unwrap();
        std::fs::write(dir.join("pl").join("title.png"), b"polski!!").unwrap();
        let other = dir.join("other");
        let table = |pairs: &[(PathBuf, PathBuf)]| pairs.iter().cloned().collect::<std::collections::BTreeMap<_, _>>();
        super::set_stand_ins(&other, table(&[(other.join("a.png"), other.join("b.png"))]));
        super::set_stand_ins(&dir, table(&[(dir.join("title.png"), dir.join("pl/./title.png"))]));
        assert_eq!(super::read(dir.join("scenes").join("..").join("title.png")).unwrap(), b"polski!!", "any spelling of the path");
        assert_eq!(super::len(dir.join("title.png")).unwrap(), 8);
        super::write(dir.join("title.png"), b"english, again").unwrap();
        assert_eq!(std::fs::read(dir.join("title.png")).unwrap(), b"english, again", "writes are not turned");
        std::fs::remove_file(dir.join("pl").join("title.png")).unwrap();
        assert_eq!(super::read(dir.join("title.png")).unwrap(), b"english, again", "a stand-in that is not there leaves the file");
        super::set_stand_ins(&dir, std::collections::BTreeMap::new());
        assert_eq!(super::stand_in(&dir.join("title.png")), dir.join("title.png"));
        assert!(super::stand_ins::given(&other.join("a.png")).is_some(), "another owner keeps its stand-ins");
        super::set_stand_ins(&other, std::collections::BTreeMap::new());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_browser_store_finds_a_file_by_any_spelling_of_its_path_and_lists_its_folders() {
        let mut store = Store::new();
        store.mount(Path::new("/game/scenes/main.bscene"), b"{}".to_vec());
        store.mount(Path::new("/game/scenes/deep/other.bscene"), Vec::new());
        store.mount(Path::new("/game/game.bproject"), Vec::new());
        assert_eq!(store.read(Path::new("/game/./materials/../scenes/main.bscene")).unwrap(), b"{}");
        assert!(store.is_dir(Path::new("/game/scenes")) && !store.is_file(Path::new("/game/scenes")));
        assert!(!store.is_dir(Path::new("/game/game.bproject")), "a file is not a folder");
        let mut listed = store.read_dir(Path::new("/game")).unwrap();
        listed.sort();
        assert_eq!(listed, [PathBuf::from("/game/game.bproject"), PathBuf::from("/game/scenes")], "each entry once, folders by their own name");
        assert!(store.read(Path::new("/game/missing")).is_err());
    }

    #[test]
    fn a_stamp_trusts_a_files_time_only_once_it_was_read_well_after_it() {
        let dir = std::env::temp_dir().join(format!("bayleaf-core-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("layout.bui");
        std::fs::write(&file, b"one").unwrap();
        // Just written: written again with the same size (and, on a coarse clock, the same time),
        // it still reads as changed.
        let fresh = super::Stamp::of(&file);
        assert!(!fresh.unchanged(&file), "a file read right after it was written is read again");
        // Written long ago: its time is trusted, until it is written again.
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
        let settled = super::Stamp::of(&file);
        assert!(settled.unchanged(&file));
        std::fs::write(&file, b"two").unwrap();
        assert!(!settled.unchanged(&file), "a write after the stamp is a change");
        assert!(!super::Stamp::of(dir.join("missing")).unchanged(dir.join("missing")), "no time, never trusted");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Another program's write is seen even when it keeps the file's time and size (two writes in
    /// one tick of a coarse clock); the editor's own write, and a file only touched, are not.
    #[test]
    fn a_write_that_keeps_the_time_and_size_is_still_seen() {
        use super::{OnDisk, Since};
        let dir = std::env::temp_dir().join(format!("bayleaf-core-on-disk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("main.bscene");
        std::fs::write(&file, b"ours").unwrap();
        let mut ours = OnDisk::written(&file, b"ours");
        assert_eq!(ours.check(&file), Since::Same, "the editor's own write is no outside change");
        let time = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::fs::write(&file, b"them").unwrap();
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(time).unwrap();
        let Since::Changed(theirs) = ours.check(&file) else { panic!("a write keeping the time and size is a change") };
        assert!(matches!(ours.check(&file), Since::Changed(again) if again == theirs), "the same bytes give the same version");
        // Read again, then only touched: the bytes are the same.
        let (_, mut read) = OnDisk::read(&file).unwrap();
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(time + std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(read.check(&file), Since::Same);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(read.check(&file), Since::Gone);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_part_is_read_only_when_asked_and_unmounting_takes_it_away() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let reads = Arc::new(AtomicUsize::new(0));
        let counted = reads.clone();
        let mut store = Store::new();
        let path = Path::new("/game/models/big.glb");
        store.mount_part(path, super::Part { len: 3, read: Arc::new(move || Ok(vec![counted.fetch_add(1, Ordering::SeqCst) as u8; 3])) });
        assert!(store.is_file(path) && store.is_dir(Path::new("/game/models")));
        assert_eq!(store.len(path).unwrap(), 3);
        assert_eq!(reads.load(Ordering::SeqCst), 0, "nothing is read to list or measure it");
        assert_eq!(store.read(path).unwrap(), [0, 0, 0]);
        assert_eq!(store.read(path).unwrap(), [1, 1, 1], "read again each time it is asked");
        assert!(store.unmount(path) && !store.is_file(path) && !store.unmount(path));
    }

    #[test]
    fn writes_replace_the_file_are_reported_once_and_removing_forgets_it() {
        let mut store = Store::new();
        let saves = Path::new("/game/saves/progress.json");
        store.write(saves, b"1");
        store.write(saves, b"2");
        assert_eq!(store.read(saves).unwrap(), b"2");
        assert_eq!(store.take_written(), [saves.to_path_buf()]);
        assert!(store.take_written().is_empty(), "asked once, then forgotten");
        assert_eq!(store.len(saves).unwrap(), 1);
        store.remove_file(saves).unwrap();
        assert!(store.read(saves).is_err() && store.remove_file(saves).is_err(), "a removed file is gone");
        assert_eq!(store.take_written(), [saves.to_path_buf()], "and its removal is reported, so a browser forgets it too");
    }

    /// A drive path an older editor wrote with a stray `\` reads as the plain one; a network
    /// path keeps its leading pair.
    #[test]
    fn a_named_path_with_doubled_separators_reads_as_the_plain_one() {
        assert_eq!(super::tidy_named("C:/\\/Workspace/art\\logo.png"), super::tidy_named("C:/Workspace/art/logo.png"));
        assert!(super::tidy_named("\\\\server\\share\\a.png").starts_with("//server/"));
        assert!(super::names_absolute("C:/\\/Workspace/a.png") && super::names_absolute("/home/a.png") && !super::names_absolute("art/a.png"));
    }
}
