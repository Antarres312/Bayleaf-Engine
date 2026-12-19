//! A game's files in packs: what an exported game ships instead of its project's files, so they are
//! not left in its folder to read or change one by one. The base pack is `game.pack`, beside the
//! game's program or `index.html` (or built into a native program); with content packs
//! (`crate::packs`) each named pack is a file of its own in `packs/`. A pack starts with a table of
//! contents (each file's path, size and place) and holds each file compressed on its own, so the
//! player reads a pack's table when it opens it and then each file when the game asks for it, never
//! the whole pack (`mount_file`); a pack in memory (built into the program) is read the same way
//! from memory, and a browser reads each part by a range request (`mount_by_parts`).
//!
//! Since the third version (`BLPACK3`) a pack also says what it is ([`Meta`]: its name, version,
//! game, the packs it builds on and its scenes) and carries hashes: each file's (SHA-256 of its bytes
//! as kept), checked when the file is read, and the pack's, of its table of contents with those,
//! checked when the pack is opened, so a pack damaged or changed after export is refused, saying
//! why. Packs written before (`BLPACK2`, and `BLPACK1`, read whole) still read, without the checks.
//! It is not encryption: the pack's format is plain.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The base pack's file name, beside the game's program or `index.html`.
pub const PACK_FILE: &str = "game.pack";
/// The folder beside the program that holds the named packs, each `<name>.pack`, and the packs
/// installed later.
pub const PACKS_FOLDER: &str = "packs";
/// A pack file's extension.
pub const PACK_EXTENSION: &str = "pack";
/// How many bytes start a pack: its version, then the length of its table of contents.
pub const HEAD: u64 = 16;

/// The first bytes of a pack, with its version.
const MAGIC: &[u8; 8] = b"BLPACK3\n";
/// The second version: a table of contents and each file compressed on its own, without what the
/// pack is nor hashes.
const MAGIC_V2: &[u8; 8] = b"BLPACK2\n";
/// The first bytes of a pack of the first version: a list of whole files, read whole.
const MAGIC_V1: &[u8; 8] = b"BLPACK1\n";
/// Most files and the longest path a pack holds.
pub const MAX_FILES: usize = 100_000;
const MAX_PATH: usize = 1024;
/// The largest table of contents read.
const MAX_TABLE: u64 = 64 * 1024 * 1024;
/// The largest description of a pack read.
const MAX_META: usize = 16 * 1024 * 1024;
/// How a file is kept in a pack.
const STORED: u8 = 0;
const DEFLATED: u8 = 1;
/// The bytes of a SHA-256 hash.
const HASH_BYTES: usize = 32;

/// One file of a pack, as its table of contents says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Relative to the game, with `/`.
    pub path: String,
    /// Where its bytes start, after the table of contents.
    pub offset: u64,
    /// How many bytes it takes in the pack.
    pub stored: u64,
    /// Its size once read.
    pub size: u64,
    pub compressed: bool,
    /// The SHA-256 of its bytes as kept in the pack; `None` in a pack written before hashes.
    pub hash: Option<[u8; HASH_BYTES]>,
}

/// What a pack says of itself (from the third version on).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Meta {
    /// The pack's name: `Base` (`crate::packs::BASE`) for the base pack.
    pub name: String,
    /// Its version, which the project raises when it ships the pack again changed (`pack.version`).
    pub version: u32,
    /// The name of the game it belongs to.
    pub game: String,
    /// The packs it builds on, loaded with it.
    pub builds_on: Vec<String>,
    /// The scenes it holds, relative to the game.
    pub scenes: Vec<String>,
    /// A pack the export made for files several packs hold, which they build on.
    pub shared: bool,
    /// The SHA-256 of its table of contents (each file's path, size, place and own hash), in hex.
    pub hash: String,
    /// The base pack only: the named packs exported with it.
    pub packs: Vec<Listed>,
}

/// A named pack as the base pack lists it: the one exported with the game.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Listed {
    pub name: String,
    pub version: u32,
    pub hash: String,
}

/// A pack's table of contents as read: what the pack says of itself, its files, the hash its table
/// has, and where its files' bytes start.
#[derive(Clone, Debug)]
pub struct Opened {
    /// `None` in a pack written before packs said what they are.
    pub meta: Option<Meta>,
    pub entries: Vec<Entry>,
    /// The hash its table has, worked out as read; `None` before hashes.
    pub hash: Option<String>,
    /// Where the files' bytes start, from the pack's start.
    pub data_start: u64,
}

impl Opened {
    /// Refuses a pack whose table of contents does not have the hash the pack states: one damaged,
    /// or changed after it was exported. A pack written without hashes passes.
    pub fn checked(&self) -> Result<(), String> {
        match (&self.meta, &self.hash) {
            (Some(meta), Some(hash)) if !meta.hash.is_empty() && meta.hash != *hash => {
                Err("it is damaged or was changed after export: its contents do not match its hash".to_owned())
            }
            _ => Ok(()),
        }
    }
}

/// Bytes as lowercase hexadecimal.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Writes the files (paths relative to the game, with `/`) into one pack: the table of contents,
/// then each file, compressed when that makes it smaller.
pub fn pack(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    pack_reporting(files, &mut |_| true).unwrap_or_default()
}

/// [`pack`], telling `report` how many files are in before each next one; `None` when `report`
/// says to stop.
pub fn pack_reporting(files: &[(String, Vec<u8>)], report: &mut dyn FnMut(usize) -> bool) -> Option<Vec<u8>> {
    pack_with(&Meta::default(), files, report).map(|(bytes, _)| bytes)
}

/// [`pack_reporting`] with what the pack says of itself, `meta`; returns the pack and its meta with
/// the pack's hash filled in.
pub fn pack_with(meta: &Meta, files: &[(String, Vec<u8>)], report: &mut dyn FnMut(usize) -> bool) -> Option<(Vec<u8>, Meta)> {
    let mut entries = Vec::new();
    let mut data = Vec::new();
    entries.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (n, (path, bytes)) in files.iter().enumerate() {
        if !report(n) {
            return None;
        }
        let squeezed = miniz_oxide::deflate::compress_to_vec(bytes, 6);
        let (kept, method) = if squeezed.len() < bytes.len() { (squeezed.as_slice(), DEFLATED) } else { (bytes.as_slice(), STORED) };
        entries.extend_from_slice(&(path.len() as u32).to_le_bytes());
        entries.extend_from_slice(path.as_bytes());
        entries.extend_from_slice(&(data.len() as u64).to_le_bytes());
        entries.extend_from_slice(&(kept.len() as u64).to_le_bytes());
        entries.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        entries.push(method);
        entries.extend_from_slice(&Sha256::digest(kept));
        data.extend_from_slice(kept);
    }
    let mut meta = meta.clone();
    meta.hash = hex(&Sha256::digest(&entries));
    let described = serde_json::to_vec(&meta).ok()?;
    let table_len = 4 + described.len() + entries.len();
    let mut out = Vec::with_capacity(MAGIC.len() + 8 + table_len + data.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(table_len as u64).to_le_bytes());
    out.extend_from_slice(&(described.len() as u32).to_le_bytes());
    out.extend_from_slice(&described);
    out.extend_from_slice(&entries);
    out.extend_from_slice(&data);
    Some((out, meta))
}

fn number(bytes: &[u8]) -> u64 {
    bytes.iter().rev().fold(0u64, |n, byte| (n << 8) | u64::from(*byte))
}

/// Refuses a path outside the game (absolute, or with `..`), empty or too long.
fn checked_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.len() > MAX_PATH {
        return Err("the game pack names a file with an empty or too long path".to_owned());
    }
    if path.starts_with('/') || path.contains('\\') || path.contains(':') || path.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
        return Err(format!("the game pack names {path:?}, which is not a path inside the game"));
    }
    Ok(())
}

/// Reads `n` bytes off the front of `rest`.
fn take<'a>(rest: &mut &'a [u8], n: usize) -> Result<&'a [u8], String> {
    if rest.len() < n {
        return Err("the game pack is cut short".to_owned());
    }
    let (head, tail) = rest.split_at(n);
    *rest = tail;
    Ok(head)
}

/// The entries of a table of contents (with each file's hash when `hashed`), checked to lie within
/// `data` bytes after it.
fn read_entries(mut rest: &[u8], data: u64, hashed: bool) -> Result<Vec<Entry>, String> {
    let count = number(take(&mut rest, 4)?) as usize;
    if count > MAX_FILES {
        return Err(format!("the game pack holds more than {MAX_FILES} files"));
    }
    let mut entries = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        let length = number(take(&mut rest, 4)?) as usize;
        if length == 0 || length > MAX_PATH {
            return Err("the game pack names a file with an empty or too long path".to_owned());
        }
        let path = std::str::from_utf8(take(&mut rest, length)?).map_err(|_| "the game pack names a file that is not UTF-8")?.to_owned();
        checked_path(&path)?;
        let (offset, stored, size) = (number(take(&mut rest, 8)?), number(take(&mut rest, 8)?), number(take(&mut rest, 8)?));
        let method = take(&mut rest, 1)?[0];
        if method != STORED && method != DEFLATED {
            return Err(format!("the game pack keeps {path} in a way this player does not read"));
        }
        if offset.checked_add(stored).is_none_or(|end| end > data) || (method == STORED && stored != size) {
            return Err(format!("the game pack's table puts {path} outside the pack"));
        }
        let hash = if hashed { take(&mut rest, HASH_BYTES)?.try_into().ok() } else { None };
        entries.push(Entry { path, offset, stored, size, compressed: method == DEFLATED, hash });
    }
    Ok(entries)
}

/// What a pack's first bytes say: `None` for a first-version pack (read whole), else whether it is
/// of the third version and how long its table of contents is.
fn head(bytes: &[u8]) -> Result<Option<(bool, u64)>, String> {
    if bytes.starts_with(MAGIC_V1) {
        return Ok(None);
    }
    let third = bytes.starts_with(MAGIC);
    if !third && !bytes.starts_with(MAGIC_V2) {
        let newer = bytes.starts_with(b"BLPACK") && bytes.len() >= 8;
        return Err(if newer {
            "the game pack was written by a newer version of Bayleaf than this player".to_owned()
        } else {
            "this is not a Bayleaf game pack".to_owned()
        });
    }
    if bytes.len() < HEAD as usize {
        return Err("the game pack is cut short".to_owned());
    }
    let length = number(&bytes[8..16]);
    if length > MAX_TABLE {
        return Err("the game pack's table of contents is too large".to_owned());
    }
    Ok(Some((third, length)))
}

/// Where a pack's table of contents ends, from its first [`HEAD`] bytes: the bytes to read before
/// its files. `None` for a first-version pack, which is read whole.
pub fn table_end(first: &[u8]) -> Result<Option<u64>, String> {
    head(first).map(|h| h.map(|(_, length)| HEAD + length))
}

/// The table of contents of a pack `total` bytes long, from its first bytes (at least up to
/// [`table_end`]). Refuses a first-version pack, which has none.
pub fn opened(first: &[u8], total: u64) -> Result<Opened, String> {
    let (third, length) = head(first)?.ok_or("a first-version game pack has no table of contents")?;
    let end = HEAD.checked_add(length).filter(|end| *end <= total && *end <= first.len() as u64).ok_or("the game pack's table of contents is cut short")?;
    let table = &first[HEAD as usize..end as usize];
    let data = total - end;
    if !third {
        return Ok(Opened { meta: None, entries: read_entries(table, data, false)?, hash: None, data_start: end });
    }
    let mut rest = table;
    let described = number(take(&mut rest, 4)?) as usize;
    if described > MAX_META {
        return Err("the game pack's description is too large".to_owned());
    }
    let meta: Meta = serde_json::from_slice(take(&mut rest, described)?).map_err(|e| format!("the game pack's description cannot be read: {e}"))?;
    let hash = hex(&Sha256::digest(rest));
    Ok(Opened { meta: Some(meta), entries: read_entries(rest, data, true)?, hash: Some(hash), data_start: end })
}

/// A file's bytes as read from the pack, made whole again; refused when they do not match their hash.
fn unpacked(entry: &Entry, stored: &[u8]) -> Result<Vec<u8>, String> {
    if entry.hash.is_some_and(|hash| Sha256::digest(stored).as_slice() != hash) {
        return Err(format!("{} in the game pack is damaged: it does not match its hash", entry.path));
    }
    let size = usize::try_from(entry.size).map_err(|_| format!("{} is too large for this system", entry.path))?;
    if !entry.compressed {
        return Ok(stored.to_vec());
    }
    let bytes = miniz_oxide::inflate::decompress_to_vec_with_limit(stored, size).map_err(|_| format!("{} in the game pack is damaged", entry.path))?;
    if bytes.len() != size {
        return Err(format!("{} in the game pack is damaged", entry.path));
    }
    Ok(bytes)
}

/// The table of contents of a pack held in memory, checked against its hash; `None` for a
/// first-version pack.
fn opened_in(bytes: &[u8]) -> Result<Option<Opened>, String> {
    if head(bytes)?.is_none() {
        return Ok(None);
    }
    let opened = opened(bytes, bytes.len() as u64)?;
    opened.checked().map_err(|e| format!("the game pack: {e}"))?;
    Ok(Some(opened))
}

/// The files in a pack held in memory. Refuses a pack that is cut short, too large, names a path
/// outside the game (absolute, or with `..`), or does not match its hashes.
pub fn unpack(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let Some(opened) = opened_in(bytes)? else {
        return unpack_v1(&bytes[MAGIC_V1.len()..]);
    };
    opened
        .entries
        .iter()
        .map(|entry| {
            let start = usize::try_from(opened.data_start + entry.offset).map_err(|_| "the game pack is too large for this system".to_owned())?;
            let end = start + usize::try_from(entry.stored).map_err(|_| "the game pack is too large for this system".to_owned())?;
            Ok((entry.path.clone(), unpacked(entry, &bytes[start..end])?))
        })
        .collect()
}

/// What a pack held in memory says of itself; `None` for one written before packs said so.
pub fn meta_in(bytes: &[u8]) -> Result<Option<Meta>, String> {
    Ok(opened_in(bytes)?.and_then(|o| o.meta))
}

/// A first-version pack: whole files one after another.
fn unpack_v1(mut rest: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let count = number(take(&mut rest, 4)?) as usize;
    if count > MAX_FILES {
        return Err(format!("the game pack holds more than {MAX_FILES} files"));
    }
    let mut files = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        let length = number(take(&mut rest, 4)?) as usize;
        if length == 0 || length > MAX_PATH {
            return Err("the game pack names a file with an empty or too long path".to_owned());
        }
        let path = std::str::from_utf8(take(&mut rest, length)?).map_err(|_| "the game pack names a file that is not UTF-8")?.to_owned();
        checked_path(&path)?;
        let size = usize::try_from(number(take(&mut rest, 8)?)).map_err(|_| "the game pack holds a file too large for this browser")?;
        files.push((path, take(&mut rest, size)?.to_vec()));
    }
    Ok(files)
}

/// `path` (with `/`) inside `root`.
fn inside(root: &Path, path: &str) -> PathBuf {
    path.split('/').fold(root.to_path_buf(), |at, part| at.join(part))
}

/// Reads `len` bytes of a pack from `at`, its place from the pack's start.
pub type ReadAt = Arc<dyn Fn(u64, u64) -> std::io::Result<Vec<u8>> + Send + Sync>;

/// Puts the files of an opened pack in the game's file store under `root`, each read by `read_at`
/// and made whole when the game asks for it. Returns the paths mounted.
fn mount_parts(root: &Path, opened: Opened, read_at: &ReadAt) -> Vec<PathBuf> {
    let start = opened.data_start;
    let mut mounted = Vec::with_capacity(opened.entries.len());
    for entry in opened.entries {
        let at = inside(root, &entry.path);
        let (read_at, size) = (read_at.clone(), entry.size);
        let read = move || -> std::io::Result<Vec<u8>> {
            let stored = read_at(start + entry.offset, entry.stored)?;
            if stored.len() as u64 != entry.stored {
                return Err(damaged("the game pack is cut short"));
            }
            unpacked(&entry, &stored).map_err(damaged)
        };
        bayleaf_core::files::mount_part(&at, bayleaf_core::files::Part { len: size, read: Arc::new(read) });
        mounted.push(at);
    }
    mounted
}

/// Puts the files of a pack held in memory in the game's file store under `root`, where the game
/// reads them; returns how many. Each is made whole when the game asks for it.
pub fn mount(root: &Path, bytes: &[u8]) -> Result<usize, String> {
    let Some(opened) = opened_in(bytes)? else {
        let files = unpack(bytes)?;
        let count = files.len();
        for (path, bytes) in files {
            bayleaf_core::files::mount(&inside(root, &path), bytes);
        }
        return Ok(count);
    };
    let held: Arc<[u8]> = bytes.into();
    let read_at: ReadAt = Arc::new(move |at, len| {
        let start = usize::try_from(at).map_err(|_| damaged("the game pack is too large for this system"))?;
        let end = start.checked_add(usize::try_from(len).map_err(|_| damaged("the game pack is too large for this system"))?);
        end.and_then(|end| held.get(start..end)).map(<[u8]>::to_vec).ok_or_else(|| damaged("the game pack is cut short"))
    });
    Ok(mount_parts(root, opened, &read_at).len())
}

/// Puts the files of a pack `total` bytes long in the game's file store under `root`, from its first
/// bytes (up to [`table_end`]) and `read_at`, which reads any other part of it when the game asks for
/// a file: how a browser reads a pack by range requests. Refuses a pack that does not match its
/// hash. Returns the paths mounted and what the pack says of itself.
pub fn mount_by_parts(root: &Path, first: &[u8], total: u64, read_at: ReadAt) -> Result<(Vec<PathBuf>, Option<Meta>), String> {
    let opened = opened(first, total)?;
    opened.checked().map_err(|e| format!("the game pack: {e}"))?;
    let meta = opened.meta.clone();
    Ok((mount_parts(root, opened, &read_at), meta))
}

fn damaged(message: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message.into())
}

/// The table of contents of a pack file and what it says of itself, read without the rest of it;
/// `None` for a first-version pack, which has none. Not checked against its hash
/// ([`Opened::checked`]).
pub fn open_file(file: &Path) -> Result<Option<Opened>, String> {
    let shown = file.display();
    let mut handle = std::fs::File::open(file).map_err(|e| format!("cannot read {shown}: {e}"))?;
    let total = handle.metadata().map_err(|e| format!("cannot read {shown}: {e}"))?.len();
    let mut first = vec![0u8; HEAD as usize];
    let got = handle.read(&mut first).map_err(|e| format!("cannot read {shown}: {e}"))?;
    first.truncate(got);
    let Some(end) = table_end(&first).map_err(|e| format!("{shown}: {e}"))? else { return Ok(None) };
    if end > total {
        return Err(format!("{shown}: the table of contents is cut short"));
    }
    first.resize(end as usize, 0);
    handle.seek(SeekFrom::Start(HEAD)).map_err(|e| format!("cannot read {shown}: {e}"))?;
    handle.read_exact(&mut first[HEAD as usize..]).map_err(|e| format!("cannot read {shown}: {e}"))?;
    opened(&first, total).map(Some).map_err(|e| format!("{shown}: {e}"))
}

/// The table of contents of a pack file, read without the rest of it; `None` for a first-version
/// pack, which has none.
pub fn table(file: &Path) -> Result<Option<Vec<Entry>>, String> {
    Ok(open_file(file)?.map(|o| o.entries))
}

/// Puts the files of a pack file in the game's file store under `root`: its table of contents is
/// read now (and checked against the pack's hash), each file from its place in the pack when the
/// game asks for it. A first-version pack is read whole. Returns the paths mounted.
pub fn mount_file(root: &Path, file: &Path) -> Result<Vec<PathBuf>, String> {
    let Some(opened) = open_file(file)? else {
        let bytes = std::fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let files = unpack(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        return Ok(files
            .into_iter()
            .map(|(path, bytes)| {
                let at = inside(root, &path);
                bayleaf_core::files::mount(&at, bytes);
                at
            })
            .collect());
    };
    opened.checked().map_err(|e| format!("{}: {e}", file.display()))?;
    let pack: Arc<Path> = file.into();
    let read_at: ReadAt = Arc::new(move |at, len| {
        let mut handle = std::fs::File::open(&pack)?;
        handle.seek(SeekFrom::Start(at))?;
        let mut stored = vec![0u8; usize::try_from(len).map_err(|_| damaged("too large for this system"))?];
        handle.read_exact(&mut stored)?;
        Ok(stored)
    });
    Ok(mount_parts(root, opened, &read_at))
}

/// The first file of a pack file whose path `wanted` picks, read alone; `None` when none is.
pub fn unpack_one(file: &Path, wanted: impl Fn(&str) -> bool) -> Result<Option<Vec<u8>>, String> {
    let shown = file.display();
    let Some(opened) = open_file(file)? else {
        let bytes = std::fs::read(file).map_err(|e| format!("cannot read {shown}: {e}"))?;
        return Ok(unpack(&bytes).map_err(|e| format!("{shown}: {e}"))?.into_iter().find(|(path, _)| wanted(path)).map(|(_, bytes)| bytes));
    };
    opened.checked().map_err(|e| format!("{shown}: {e}"))?;
    let Some(entry) = opened.entries.iter().find(|e| wanted(&e.path)) else { return Ok(None) };
    let mut handle = std::fs::File::open(file).map_err(|e| format!("cannot read {shown}: {e}"))?;
    handle.seek(SeekFrom::Start(opened.data_start + entry.offset)).map_err(|e| format!("cannot read {shown}: {e}"))?;
    let mut stored = vec![0u8; usize::try_from(entry.stored).map_err(|_| format!("{shown} is too large for this system"))?];
    handle.read_exact(&mut stored).map_err(|e| format!("cannot read {shown}: {e}"))?;
    unpacked(entry, &stored).map(Some).map_err(|e| format!("{shown}: {e}"))
}

/// The holder of the packs loaded by hand: by a script's Load Pack or an agent's `pack.load`, all
/// together, until Unload Pack lets go.
pub const BY_HAND: &str = "loaded by hand";

/// The named packs a game has beside its program, and those loaded now with what holds them.
#[derive(Default)]
struct Shelf {
    /// The game's folder, where pack files are mounted.
    game: PathBuf,
    /// Each pack the game has, by name: its file, what it builds on, and the files it holds.
    packs: BTreeMap<String, Shelved>,
    /// The packs loaded now, by name: what holds each (a scene, a script's load) and the paths it mounted.
    loaded: BTreeMap<String, Loaded>,
    /// The packs being read on a worker thread, by name, with what will hold them.
    loading: BTreeMap<String, Job>,
    /// The packs that could not be read, with why, until they are asked for again.
    failed: BTreeMap<String, String>,
    /// The packs that arrived (or failed) since [`take_arrived`] was last asked.
    arrived: Vec<(String, Result<(), String>)>,
    /// Play in the editor with packs as exported: the packs are the project's own files, so
    /// loading one reads nothing, and only the gate keeps the files of the others away.
    emulated: bool,
    /// The game was exported without named packs (its project names none), so the packs its own
    /// scenes list are ignored, as the export check says: only packs added later are offered.
    lists_ignored: bool,
}

struct Shelved {
    file: PathBuf,
    builds_on: Vec<String>,
    files: BTreeSet<String>,
}

/// One hold on a pack: what holds it (a scene, [`BY_HAND`]), directly (`via` empty) or through a
/// pack it asked for that builds on this one (`via` that pack's name). A pack stays while anything
/// holds it either way, so a pack loaded by hand and also below another pack loaded by hand stays
/// when that other pack is let go.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Hold {
    holder: String,
    via: Option<String>,
}

impl Hold {
    fn direct(holder: &str) -> Self {
        Self { holder: holder.to_owned(), via: None }
    }
}

#[derive(Default)]
struct Loaded {
    holds: BTreeSet<Hold>,
    mounted: Vec<PathBuf>,
}

/// A pack being read on a worker thread: its bytes are read through once, so the system has them
/// at hand when the game asks for its files, and the table of contents is mounted when it is done.
struct Job {
    holds: BTreeSet<Hold>,
    /// Bytes read so far, of `total`.
    read: Arc<AtomicU64>,
    total: u64,
    /// Set to stop reading, when nothing holds the pack any more.
    stop: Arc<AtomicBool>,
    /// The outcome, once the reader is done.
    done: Arc<Mutex<Option<Result<(), String>>>>,
}

/// How a pack stands, as agents and scripts read it.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackState {
    pub name: String,
    /// `unloaded`, `loading`, `loaded` or `failed`.
    pub state: &'static str,
    /// From 0 to 1: how much of it is read (1 once loaded).
    pub progress: f32,
    /// The size of its file.
    pub bytes: u64,
    /// How many files it holds.
    pub files: usize,
    /// What holds it, directly or through a pack that builds on it: scenes (`scene <file>`) and
    /// [`BY_HAND`].
    pub holders: Vec<String>,
    /// The packs building on it through which it is held (a pack it is below that a scene or a
    /// load by hand holds); it stays while one of them is held, also when nothing holds it itself.
    pub held_through: Vec<String>,
    pub builds_on: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// Most bytes a reader reads at once.
const CHUNK: usize = 1 << 20;

static SHELF: Mutex<Option<Shelf>> = Mutex::new(None);

/// Tests that offer packs take turns: the shelf is the game's one.
#[cfg(test)]
pub(crate) static SHELF_TURN: Mutex<()> = Mutex::new(());

fn shelf() -> std::sync::MutexGuard<'static, Option<Shelf>> {
    SHELF.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A path of the game (absolute, under `game`) as the packs name it: relative, with `/`.
fn relative(game: &Path, path: &Path) -> Option<String> {
    let rest = bayleaf_core::files::plain(path);
    let rest = rest.strip_prefix(bayleaf_core::files::plain(game)).ok()?;
    let parts: Vec<String> = rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

impl Shelf {
    /// The packs holding `file` when none of them is loaded: then the game may not read it.
    fn shut(&self, file: &str) -> Option<Vec<String>> {
        let holding: Vec<String> = self.packs.iter().filter(|(_, p)| p.files.contains(file)).map(|(n, _)| n.clone()).collect();
        (!holding.is_empty() && !holding.iter().any(|n| self.loaded.contains_key(n))).then_some(holding)
    }

    /// `name` and the packs it builds on, through those they build on, each after those below it.
    fn with_below(&self, name: &str) -> Result<Vec<String>, String> {
        let mut order = Vec::new();
        let mut pending = vec![name.to_owned()];
        while let Some(next) = pending.pop() {
            let pack = self.packs.get(&next).ok_or_else(|| format!("the game has no pack named {next}"))?;
            if !order.contains(&next) {
                order.push(next.clone());
                pending.extend(pack.builds_on.iter().cloned());
            }
        }
        order.reverse();
        Ok(order)
    }

    /// The holds on a pack loaded or being read.
    fn holds_of(&self, name: &str) -> BTreeSet<Hold> {
        self.loaded.get(name).map(|l| l.holds.clone()).or_else(|| self.loading.get(name).map(|j| j.holds.clone())).unwrap_or_default()
    }

    /// What holds a pack, directly or through a pack that builds on it.
    fn holders_of(&self, name: &str) -> BTreeSet<String> {
        self.holds_of(name).into_iter().map(|h| h.holder).collect()
    }

    /// Takes the holds `gone` says (of a pack, by its name) off every pack loaded or being read: a pack nothing holds any
    /// more is unloaded (its files freed unless another loaded pack has them too), and one still
    /// being read stops. Returns the packs unloaded.
    fn drop_holds(&mut self, gone: &dyn Fn(&str, &Hold) -> bool) -> Vec<String> {
        let reading: Vec<String> = self.loading.keys().cloned().collect();
        for name in reading {
            let unheld = self.loading.get_mut(&name).is_some_and(|j| {
                j.holds.retain(|h| !gone(&name, h));
                j.holds.is_empty()
            });
            if unheld && let Some(job) = self.loading.remove(&name) {
                job.stop.store(true, Ordering::Relaxed);
            }
        }
        let mut unloaded = Vec::new();
        let names: Vec<String> = self.loaded.keys().cloned().collect();
        for name in names {
            let empty = self.loaded.get_mut(&name).is_some_and(|l| {
                l.holds.retain(|h| !gone(&name, h));
                l.holds.is_empty()
            });
            if empty && let Some(gone) = self.loaded.remove(&name) {
                let kept: BTreeSet<&PathBuf> = self.loaded.values().flat_map(|l| &l.mounted).collect();
                for path in gone.mounted.iter().filter(|p| !kept.contains(p)) {
                    bayleaf_core::files::unmount(path);
                }
                unloaded.push(name);
            }
        }
        unloaded
    }

    fn state(&self, name: &str) -> PackState {
        let pack = self.packs.get(name);
        let bytes = pack.and_then(|p| std::fs::metadata(&p.file).ok()).map_or(0, |m| m.len());
        let (state, progress) = if self.loaded.contains_key(name) {
            ("loaded", 1.0)
        } else if let Some(job) = self.loading.get(name) {
            ("loading", if job.total == 0 { 0.0 } else { (job.read.load(Ordering::Relaxed) as f64 / job.total as f64).min(1.0) as f32 })
        } else if self.failed.contains_key(name) {
            ("failed", 0.0)
        } else {
            ("unloaded", 0.0)
        };
        PackState {
            name: name.to_owned(),
            state,
            progress,
            bytes,
            files: pack.map_or(0, |p| p.files.len()),
            holders: self.holders_of(name).into_iter().collect(),
            held_through: self.holds_of(name).into_iter().filter_map(|h| h.via).collect::<BTreeSet<_>>().into_iter().collect(),
            builds_on: pack.map(|p| p.builds_on.clone()).unwrap_or_default(),
            problem: self.failed.get(name).cloned(),
        }
    }

    /// Mounts the packs whose readers are done; returns those that arrived or failed.
    fn settle(&mut self) -> Vec<(String, Result<(), String>)> {
        let done: Vec<String> = self.loading.iter().filter(|(_, j)| lock(&j.done).is_some()).map(|(n, _)| n.clone()).collect();
        let mut out = Vec::new();
        for name in done {
            let Some(job) = self.loading.remove(&name) else { continue };
            let outcome = lock(&job.done).take().unwrap_or_else(|| Err("its reader stopped".to_owned()));
            let file = self.packs.get(&name).map(|p| p.file.clone()).unwrap_or_default();
            match outcome.and_then(|()| mount_file(&self.game, &file)) {
                Ok(mounted) => {
                    self.loaded.insert(name.clone(), Loaded { holds: job.holds, mounted });
                    out.push((name, Ok(())));
                }
                Err(why) => {
                    self.failed.insert(name.clone(), why.clone());
                    out.push((name, Err(why)));
                }
            }
        }
        self.arrived.extend(out.iter().cloned());
        out
    }

    /// Lets go of what `holder` holds of `name`: its own hold on `name`, and its holds through
    /// `name` on the packs `name` builds on. A pack nothing holds any more is unloaded (its files
    /// freed unless another loaded pack has them too), and one still being read stops; a pack
    /// `holder` also holds itself, or through another pack, stays. Returns the packs unloaded.
    fn release(&mut self, name: &str, holder: &str) -> Vec<String> {
        self.drop_holds(&|pack: &str, h: &Hold| h.holder == holder && h.via.as_deref().unwrap_or(pack) == name)
    }

    /// Lets go of everything `holder` holds, directly and through packs. Returns the packs unloaded.
    fn release_holder(&mut self, holder: &str) -> Vec<String> {
        self.drop_holds(&|_: &str, h: &Hold| h.holder == holder)
    }
}

fn lock<T>(held: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts reading `file` through on a worker thread (inline where there are none, as in a
/// browser), counting the bytes read.
fn start_reading(file: &Path, hold: Hold) -> Job {
    let total = std::fs::metadata(file).map_or(0, |m| m.len());
    let job = Job {
        holds: std::iter::once(hold).collect(),
        read: Arc::new(AtomicU64::new(0)),
        total,
        stop: Arc::new(AtomicBool::new(false)),
        done: Arc::new(Mutex::new(None)),
    };
    let (path, read, stop, done) = (file.to_path_buf(), job.read.clone(), job.stop.clone(), job.done.clone());
    let work = move || {
        let outcome = read_through(&path, &read, &stop);
        *lock(&done) = Some(outcome);
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let ran_here = Arc::new(Mutex::new(Some(work)));
        let given = ran_here.clone();
        let spawned = std::thread::Builder::new().name("pack reader".to_owned()).spawn(move || {
            if let Some(work) = lock(&given).take() {
                work();
            }
        });
        // Without a thread (the system has none left), it is read here.
        if spawned.is_err()
            && let Some(work) = lock(&ran_here).take()
        {
            work();
        }
    }
    #[cfg(target_arch = "wasm32")]
    work();
    job
}

/// Reads a pack file from start to end, adding to `read` as it goes; stops when `stop` is set.
fn read_through(file: &Path, read: &AtomicU64, stop: &AtomicBool) -> Result<(), String> {
    let mut handle = std::fs::File::open(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let mut chunk = vec![0u8; CHUNK];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err("nothing holds it any more".to_owned());
        }
        let got = handle.read(&mut chunk).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        if got == 0 {
            return Ok(());
        }
        read.fetch_add(got as u64, Ordering::Relaxed);
    }
}

/// The gate of the game in `game`: a file a named pack holds may be read only while one of the
/// packs holding it is loaded.
fn gate(game: PathBuf) -> bayleaf_core::files::Gate {
    Arc::new(move |path: &Path| {
        let file = relative(&game, path)?;
        let guard = shelf();
        let shelf = guard.as_ref().filter(|s| s.game == game)?;
        let holding = shelf.shut(&file)?;
        let (one, many) = (holding.len() == 1, holding.join(", "));
        Some(if one {
            format!("{file} is in the pack {many}, which is not loaded: list it in the scene's packs, or load it first (Load Pack, pack.load)")
        } else {
            format!("{file} is in the packs {many}, none of them loaded: list one in the scene's packs, or load it first (Load Pack, pack.load)")
        })
    })
}

/// Offers the game in `game` the packs in `folder`, as `crate::installed::survey` finds and checks
/// them: those exported with it and those installed later (`packs`: the game's project's packs, for
/// packs written before packs said what they are; `base`: what the base pack says, with the packs
/// exported with it). Each opens when loaded. Returns their names; what was found and refused, and
/// why, is kept for `pack.installed`.
pub fn offer(game: &Path, folder: &Path, packs: &crate::packs::Packs, base: Option<&Meta>) -> Result<Vec<String>, String> {
    let survey = crate::installed::survey(folder, packs, base);
    let mut found = BTreeMap::new();
    for pack in &survey.found {
        found.insert(pack.name.clone(), Shelved { file: pack.file.clone(), builds_on: pack.builds_on.clone(), files: pack.files.clone() });
    }
    let names = found.keys().cloned().collect();
    withdraw();
    crate::installed::keep(survey);
    let lists_ignored = packs.list.is_empty() && base.is_none_or(|b| b.packs.is_empty());
    *shelf() = Some(Shelf { game: game.to_path_buf(), packs: found, lists_ignored, ..Shelf::default() });
    bayleaf_core::files::set_gate(Some(gate(game.to_path_buf())));
    Ok(names)
}

/// Offers the project in `project` its packs as the export would make them (`plan`), for Play
/// with packs as exported: their files stay where they are, but the game may read a file a named
/// pack holds only while that pack is loaded. Returns the packs' names.
pub fn offer_as_exported(project: &Path, plan: &crate::packs::Plan) -> Vec<String> {
    let found: BTreeMap<String, Shelved> =
        plan.packs.iter().map(|p| (p.name.clone(), Shelved { file: PathBuf::new(), builds_on: p.builds_on.clone(), files: p.holds.clone() })).collect();
    let names = found.keys().cloned().collect();
    withdraw();
    *shelf() = Some(Shelf { game: project.to_path_buf(), packs: found, emulated: true, ..Shelf::default() });
    bayleaf_core::files::set_gate(Some(gate(project.to_path_buf())));
    names
}

/// Forgets the packs offered, as when the game stops (tests start afresh): readers stop, and
/// every file mounted goes.
pub fn withdraw() {
    crate::installed::forget();
    let Some(shelf) = shelf().take() else { return };
    bayleaf_core::files::set_gate(None);
    {
        for job in shelf.loading.into_values() {
            job.stop.store(true, Ordering::Relaxed);
        }
        for path in shelf.loaded.into_values().flat_map(|l| l.mounted) {
            bayleaf_core::files::unmount(&path);
        }
    }
}

/// Whether the game in `game` runs with packs offered (an exported game with named packs, or
/// Play with packs as exported).
pub fn offered(game: &Path) -> bool {
    shelf().as_ref().is_some_and(|s| s.game == game)
}

/// Whether the packs offered are the editor's, for Play with packs as exported.
pub fn as_exported() -> bool {
    shelf().as_ref().is_some_and(|s| s.emulated)
}

/// The named packs holding a file of the game (relative, with `/`).
pub fn holding(file: &str) -> Vec<String> {
    shelf().as_ref().map(|s| s.packs.iter().filter(|(_, p)| p.files.contains(file)).map(|(n, _)| n.clone()).collect()).unwrap_or_default()
}

/// Asks for a pack and those it builds on, for `holder` (a scene, [`BY_HAND`]): the pack is held
/// by `holder` directly, those below it through it. One loaded or being read already gains the
/// hold, the others start being read on worker threads (in the editor's Play as exported they are
/// there at once). [`poll`] mounts them as they arrive. Returns the packs that started loading.
pub fn ask(name: &str, holder: &str) -> Result<Vec<String>, String> {
    let mut guard = shelf();
    let shelf = guard.as_mut().ok_or("this game has no packs to load")?;
    let order = shelf.with_below(name)?;
    let asked = name;
    let mut started = Vec::new();
    for name in order {
        let hold = Hold { holder: holder.to_owned(), via: (name != asked).then(|| asked.to_owned()) };
        if let Some(loaded) = shelf.loaded.get_mut(&name) {
            loaded.holds.insert(hold);
        } else if let Some(job) = shelf.loading.get_mut(&name) {
            job.holds.insert(hold);
        } else if shelf.emulated {
            shelf.failed.remove(&name);
            shelf.loaded.insert(name.clone(), Loaded { holds: std::iter::once(hold).collect(), mounted: Vec::new() });
            shelf.arrived.push((name.clone(), Ok(())));
            started.push(name);
        } else {
            shelf.failed.remove(&name);
            let file = shelf.packs.get(&name).map(|p| p.file.clone()).unwrap_or_default();
            shelf.loading.insert(name.clone(), start_reading(&file, hold));
            started.push(name);
        }
    }
    Ok(started)
}

/// Mounts the packs whose readers are done. Returns those that arrived (or failed) now.
pub fn poll() -> Vec<(String, Result<(), String>)> {
    shelf().as_mut().map(Shelf::settle).unwrap_or_default()
}

/// The packs that arrived or failed since this was last asked, for the console and the scripts.
pub fn take_arrived() -> Vec<(String, Result<(), String>)> {
    let mut guard = shelf();
    let Some(shelf) = guard.as_mut() else { return Vec::new() };
    shelf.settle();
    std::mem::take(&mut shelf.arrived)
}

/// Whether `names` (and what they build on) are all loaded: `Some(Ok)` when they are, `Some(Err)`
/// when one failed, `None` while one is still being read.
pub fn ready(names: &[String]) -> Option<Result<(), String>> {
    let mut guard = shelf();
    let Some(shelf) = guard.as_mut() else { return Some(Ok(())) };
    shelf.settle();
    let mut all = Vec::new();
    for name in names {
        match shelf.with_below(name) {
            Ok(order) => all.extend(order),
            Err(why) => return Some(Err(why)),
        }
    }
    if let Some((name, why)) = all.iter().find_map(|n| shelf.failed.get(n).map(|why| (n, why))) {
        return Some(Err(format!("the pack {name} could not be loaded: {why}")));
    }
    if all.iter().all(|n| shelf.loaded.contains_key(n)) {
        return Some(Ok(()));
    }
    // A pack nothing asked for (let go while being read) never comes.
    if let Some(name) = all.iter().find(|n| !shelf.loading.contains_key(*n) && !shelf.loaded.contains_key(*n)) {
        return Some(Err(format!("the pack {name} is not being loaded")));
    }
    None
}

/// How far `names` (and what they build on) are read, from 0 to 1, by their files' sizes.
pub fn progress(names: &[String]) -> f32 {
    let guard = shelf();
    let Some(shelf) = guard.as_ref() else { return 1.0 };
    let mut all: Vec<String> = names.iter().flat_map(|n| shelf.with_below(n).unwrap_or_default()).collect();
    all.sort();
    all.dedup();
    if all.is_empty() {
        return 1.0;
    }
    let (mut done, mut total) = (0.0f64, 0.0f64);
    for name in &all {
        let state = shelf.state(name);
        let weight = state.bytes.max(1) as f64;
        done += f64::from(state.progress) * weight;
        total += weight;
    }
    (done / total) as f32
}

/// Waits until `names` (every pack being read, when empty) are loaded or failed, or `timeout`
/// passes. Returns whether they are done.
pub fn wait(names: &[String], timeout: std::time::Duration) -> bool {
    let deadline = bayleaf_core::time::Instant::now().checked_add(timeout);
    loop {
        let busy = {
            let mut guard = shelf();
            let Some(shelf) = guard.as_mut() else { return true };
            shelf.settle();
            if names.is_empty() {
                !shelf.loading.is_empty()
            } else {
                names.iter().flat_map(|n| shelf.with_below(n).unwrap_or_default()).any(|n| shelf.loading.contains_key(&n))
            }
        };
        if !busy {
            return true;
        }
        // A browser reads a pack within the frame that asks, so nothing there is still being read;
        // it cannot sleep either.
        if cfg!(target_arch = "wasm32") || deadline.is_some_and(|d| bayleaf_core::time::Instant::now() >= d) {
            return false;
        }
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// Loads a pack and those it builds on for `holder`, waiting for them; a pack loaded already
/// gains the holder. Returns the packs newly loaded.
pub fn load(name: &str, holder: &str) -> Result<Vec<String>, String> {
    let started = ask(name, holder)?;
    wait(std::slice::from_ref(&name.to_owned()), std::time::Duration::MAX);
    ready(std::slice::from_ref(&name.to_owned())).unwrap_or(Ok(()))?;
    Ok(started)
}

/// Lets go of what `holder` holds of a pack (and those it builds on); a pack nothing holds any more
/// is unloaded, its files freed unless another loaded pack has them too. Returns the packs unloaded.
pub fn release(name: &str, holder: &str) -> Vec<String> {
    shelf().as_mut().map(|s| s.release(name, holder)).unwrap_or_default()
}

/// What letting go of a pack loaded by hand did: the packs unloaded, and why the pack stays when
/// it does (a pack loaded by hand builds on it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unloaded {
    pub unloaded: Vec<String>,
    pub stays: Option<String>,
}

/// Lets go of a pack loaded by hand (and of those it builds on, as far as only it held them).
/// Refused while a loaded scene holds the pack, naming the scenes, and for a pack held by hand only
/// through another (one loaded by hand builds on it). A pack also loaded by hand below another
/// stays while that other pack is held.
pub fn unload_by_hand(name: &str) -> Result<Unloaded, String> {
    let mut guard = shelf();
    let shelf = guard.as_mut().ok_or("this game has no packs to unload")?;
    if !shelf.packs.contains_key(name) {
        return Err(format!("the game has no pack named {name}"));
    }
    let holders = shelf.holders_of(name);
    let scenes: Vec<&str> = holders.iter().filter_map(|h| h.strip_prefix("scene ")).collect();
    if !scenes.is_empty() {
        let (one, all) = (scenes.len() == 1, scenes.join(", "));
        return Err(if one {
            format!("the pack {name} stays: the loaded scene {all} uses it")
        } else {
            format!("the pack {name} stays: the loaded scenes {all} use it")
        });
    }
    let holds = shelf.holds_of(name);
    let through = |holds: &BTreeSet<Hold>| -> Vec<String> {
        holds.iter().filter(|h| h.holder == BY_HAND).filter_map(|h| h.via.clone()).collect::<BTreeSet<_>>().into_iter().collect()
    };
    if !holds.contains(&Hold::direct(BY_HAND)) {
        let above = through(&holds);
        return Err(if above.is_empty() {
            format!("the pack {name} was not loaded by hand")
        } else {
            format!("the pack {name} was not loaded by hand itself: it is there because {} builds on it; unload that instead", above.join(", "))
        });
    }
    let unloaded = shelf.release(name, BY_HAND);
    let above = through(&shelf.holds_of(name));
    let stays = (!above.is_empty()).then(|| format!("the pack {name} stays while {}, loaded by hand, builds on it", above.join(", ")));
    Ok(Unloaded { unloaded, stays })
}

/// Lets go of everything `holder` holds in the game in `game`. Returns the packs unloaded.
pub fn release_all(game: &Path, holder: &str) -> Vec<String> {
    let mut guard = shelf();
    let Some(shelf) = guard.as_mut().filter(|s| s.game == game) else { return Vec::new() };
    shelf.release_holder(holder)
}

/// Lets go of what every scene of the game in `game` but those in `keep` holds, as when a scene
/// takes their place.
pub fn release_scenes_except(game: &Path, keep: &[String]) -> Vec<String> {
    let keep: BTreeSet<String> = keep.iter().map(|s| scene_holder(s)).collect();
    let holders: BTreeSet<String> = shelf()
        .as_ref()
        .filter(|s| s.game == game)
        .map(|s| {
            let held = s.loaded.values().map(|l| &l.holds).chain(s.loading.values().map(|j| &j.holds)).flatten().map(|h| &h.holder);
            held.filter(|h| h.starts_with("scene ") && !keep.contains(*h)).cloned().collect()
        })
        .unwrap_or_default();
    holders.iter().flat_map(|holder| release_all(game, holder)).collect()
}

/// The packs loaded now, each with what holds it (directly or through a pack that builds on it).
pub fn loaded() -> Vec<(String, Vec<String>)> {
    shelf().as_ref().map(|s| s.loaded.keys().map(|n| (n.clone(), s.holders_of(n).into_iter().collect())).collect()).unwrap_or_default()
}

/// How every pack the game has stands, by name; empty when it has none offered.
pub fn states() -> Vec<PackState> {
    let mut guard = shelf();
    let Some(shelf) = guard.as_mut() else { return Vec::new() };
    shelf.settle();
    shelf.packs.keys().map(|n| shelf.state(n)).collect()
}

/// How one pack stands; `None` when the game has no pack so named (or none offered).
pub fn state(name: &str) -> Option<PackState> {
    let mut guard = shelf();
    let shelf = guard.as_mut()?;
    shelf.settle();
    shelf.packs.contains_key(name).then(|| shelf.state(name))
}

/// The packs holding the file at `path`, loaded ones first; empty for a file in no named pack, or
/// when the game has no packs offered.
pub fn holding_file(path: &Path) -> Vec<String> {
    let guard = shelf();
    let Some(shelf) = guard.as_ref() else { return Vec::new() };
    let Some(file) = relative(&shelf.game, path) else { return Vec::new() };
    let mut holding: Vec<String> = shelf.packs.iter().filter(|(_, p)| p.files.contains(&file)).map(|(n, _)| n.clone()).collect();
    holding.sort_by_key(|n| !shelf.loaded.contains_key(n));
    holding
}

/// The holder name of a scene, for the packs it needs.
pub fn scene_holder(scene: &str) -> String {
    format!("scene {scene}")
}

/// Before a scene of the game (relative to `game`) is read: asks for the pack holding its file
/// (one loaded already, as for another scene of the same pack, or else one when the file is not
/// there yet), then, once that pack is there, the packs the scene lists, held by the scene.
/// Nothing when the game has no packs offered (the editor, or a game without named packs).
/// Returns the packs the scene waits for; asked again when they are there, it adds those the
/// scene lists, until it adds none. When one cannot be had (the scene lists a pack the game does
/// not have), what the scene held is let go.
pub fn ask_for_scene(game: &Path, scene: &str) -> Result<Vec<String>, String> {
    let asked = asking_for_scene(game, scene);
    if asked.is_err() {
        // What the scene was given before the pack it cannot have goes again.
        release_all(game, &scene_holder(scene));
    }
    asked
}

fn asking_for_scene(game: &Path, scene: &str) -> Result<Vec<String>, String> {
    if !offered(game) {
        return Ok(Vec::new());
    }
    let holder = scene_holder(scene);
    let mut wanted = Vec::new();
    // The scene holds its own pack too, so the pack stays while the scene does, also when the
    // scene that loaded it first is let go.
    let own = {
        let guard = shelf();
        guard.as_ref().and_then(|s| {
            let own: Vec<&String> = s.packs.iter().filter(|(_, p)| p.files.contains(scene)).map(|(n, _)| n).collect();
            let chosen =
                own.iter().find(|n| s.loaded.contains_key(**n) || s.loading.contains_key(**n)).or_else(|| own.first().filter(|_| s.shut(scene).is_some()));
            chosen.map(|n| (*n).clone())
        })
    };
    if let Some(own) = own {
        ask(&own, &holder)?;
        let arrived = shelf().as_mut().is_some_and(|s| {
            s.settle();
            s.loaded.contains_key(&own)
        });
        wanted.push(own);
        // The packs it lists are read from the scene file, once its pack has it there.
        if !arrived {
            return Ok(wanted);
        }
    }
    for pack in crate::packs::scene_packs(game, scene) {
        let (known, ignored) = {
            let guard = shelf();
            let s = guard.as_ref();
            let known = s.is_some_and(|s| s.packs.contains_key(&pack));
            // A scene of a game exported without named packs (one in no pack) lists packs the
            // game never had: the export ignored the list, and so does the game.
            let ignored = s.is_some_and(|s| s.lists_ignored && !s.packs.values().any(|p| p.files.contains(scene)));
            (known, ignored)
        };
        if !known {
            if ignored {
                continue;
            }
            return Err(format!(
                "{scene} needs the pack {pack}, which this game does not have: it was not exported with the game, nor is it installed in its packs folder"
            ));
        }
        ask(&pack, &holder)?;
        wanted.push(pack);
    }
    Ok(wanted)
}

/// [`ask_for_scene`], waiting for the packs to arrive. Returns the packs newly loaded.
pub fn load_for_scene(game: &Path, scene: &str) -> Result<Vec<String>, String> {
    let before: BTreeSet<String> = loaded().into_iter().map(|(n, _)| n).collect();
    let mut wanted = ask_for_scene(game, scene)?;
    loop {
        wait(&wanted, std::time::Duration::MAX);
        ready(&wanted).unwrap_or(Ok(()))?;
        // Once the scene's own pack is there, the packs it lists are asked for too.
        let again = ask_for_scene(game, scene)?;
        if again.iter().all(|n| wanted.contains(n)) {
            break;
        }
        wanted = again;
    }
    let after = loaded().into_iter().map(|(n, _)| n).filter(|n| !before.contains(n));
    let _ = take_arrived();
    Ok(after.collect())
}

#[cfg(test)]
mod tests {
    use super::{MAGIC_V1, MAGIC_V2, Meta, pack, pack_with, unpack};

    #[test]
    fn a_pack_gives_back_the_files_it_was_written_with() {
        let repeated = b"grass ".repeat(400);
        let files = vec![
            ("game.bproject".to_owned(), b"{}".to_vec()),
            ("scenes/main.bscene".to_owned(), vec![0, 255, 7]),
            ("empty.bin".to_owned(), Vec::new()),
            ("art/grass.txt".to_owned(), repeated.clone()),
        ];
        let packed = pack(&files);
        assert_eq!(unpack(&packed).unwrap(), files);
        assert!(packed.len() < repeated.len(), "each file is compressed on its own");
    }

    #[test]
    fn a_first_version_pack_still_reads() {
        let mut old = MAGIC_V1.to_vec();
        old.extend_from_slice(&1u32.to_le_bytes());
        old.extend_from_slice(&5u32.to_le_bytes());
        old.extend_from_slice(b"a.txt");
        old.extend_from_slice(&2u64.to_le_bytes());
        old.extend_from_slice(b"hi");
        assert_eq!(unpack(&old).unwrap(), [("a.txt".to_owned(), b"hi".to_vec())]);
    }

    #[test]
    fn a_second_version_pack_still_reads_without_hashes() {
        let mut old = MAGIC_V2.to_vec();
        let mut table = 1u32.to_le_bytes().to_vec();
        table.extend_from_slice(&5u32.to_le_bytes());
        table.extend_from_slice(b"a.txt");
        table.extend_from_slice(&0u64.to_le_bytes());
        table.extend_from_slice(&2u64.to_le_bytes());
        table.extend_from_slice(&2u64.to_le_bytes());
        table.push(super::STORED);
        old.extend_from_slice(&(table.len() as u64).to_le_bytes());
        old.extend_from_slice(&table);
        old.extend_from_slice(b"hi");
        assert_eq!(unpack(&old).unwrap(), [("a.txt".to_owned(), b"hi".to_vec())]);
        assert_eq!(super::meta_in(&old).unwrap(), None, "it says nothing of itself");
    }

    #[test]
    fn a_pack_says_what_it_is_and_one_changed_after_export_is_refused() {
        let meta = Meta { name: "Forest".to_owned(), version: 3, game: "Quest".to_owned(), ..Meta::default() };
        let files = [("trees/oak.txt".to_owned(), b"an oak".to_vec()), ("trees/elm.txt".to_owned(), b"an elm".to_vec())];
        let (packed, said) = pack_with(&meta, &files, &mut |_| true).unwrap();
        let read = super::meta_in(&packed).unwrap().unwrap();
        assert_eq!((read.name.as_str(), read.version, read.game.as_str()), ("Forest", 3, "Quest"));
        assert!(!read.hash.is_empty() && read.hash == said.hash);
        let again = pack_with(&meta, &files, &mut |_| true).unwrap().1;
        assert_eq!(again.hash, said.hash, "the same files give the same hash");
        let other = pack_with(&meta, &[("trees/oak.txt".to_owned(), b"a birch".to_vec())], &mut |_| true).unwrap().1;
        assert_ne!(other.hash, said.hash, "other files another");

        // A file's bytes changed: the pack opens, but that file is refused when read.
        let mut changed = packed.clone();
        let last = changed.len() - 1;
        changed[last] ^= 1;
        let refused = unpack(&changed).unwrap_err();
        assert!(refused.contains("hash"), "{refused}");
        // Its table changed (a file's size): the pack itself is refused.
        let described = u32::from_le_bytes(packed[16..20].try_into().unwrap()) as usize;
        let mut table = packed;
        let first_path = 20 + described + 4 + 4;
        table[first_path] ^= 0x20;
        let refused = unpack(&table).unwrap_err();
        assert!(refused.contains("changed after export"), "{refused}");
    }

    #[test]
    fn a_hostile_pack_is_refused_without_a_panic() {
        let good = pack(&[("a.bscene".to_owned(), vec![1, 2, 3])]);
        for cut in 0..good.len() {
            assert!(unpack(&good[..cut]).is_err(), "cut at {cut}");
        }
        for path in ["/etc/passwd", "../outside", "a/../../b", "a//b", "a\\b", "C:/x", ""] {
            assert!(unpack(&pack(&[(path.to_owned(), Vec::new())])).is_err(), "{path:?} is outside the game");
        }
        // The table starts after the magic and its length: the description's length and the
        // description, then the count, then the first entry.
        let described = u32::from_le_bytes(good[16..20].try_into().unwrap()) as usize;
        let count_at = 20 + described;
        let mut huge = good.clone();
        huge[count_at..count_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(unpack(&huge).is_err(), "a count past the limit");
        let stored_at = count_at + 4 + 4 + "a.bscene".len() + 8;
        let mut long = good.clone();
        long[stored_at..stored_at + 8].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(unpack(&long).is_err(), "a size past the end");
        let mut table = good.clone();
        table[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(unpack(&table).is_err(), "a table past the end");
        let mut lying = good;
        let size_at = stored_at + 8;
        lying[size_at..size_at + 8].copy_from_slice(&1_000_000u64.to_le_bytes());
        assert!(unpack(&lying).is_err(), "a stored file whose size disagrees");
    }

    #[test]
    fn a_pack_file_is_read_by_parts_and_its_files_only_when_asked() {
        let dir = std::env::temp_dir().join(format!("bayleaf-pack-parts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let big = vec![7u8; 100_000];
        let file = dir.join("forest.pack");
        std::fs::write(&file, pack(&[("trees/oak.glb".to_owned(), big.clone()), ("trees/oak.png".to_owned(), vec![1, 2])])).unwrap();
        let table = super::table(&file).unwrap().unwrap();
        assert_eq!(table.len(), 2);
        assert!(table[0].stored < table[0].size, "kept compressed");
        let game = dir.join("game");
        let mounted = super::mount_file(&game, &file).unwrap();
        assert_eq!(mounted.len(), 2);
        assert_eq!(bayleaf_core::files::len(game.join("trees").join("oak.glb")).unwrap(), 100_000, "its size, without reading it");
        assert_eq!(bayleaf_core::files::read(game.join("trees").join("oak.glb")).unwrap(), big);
        for path in &mounted {
            assert!(bayleaf_core::files::unmount(path));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
