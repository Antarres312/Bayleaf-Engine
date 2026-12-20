//! Files a plugin's command keeps in memory until the scene is saved (`Ctx::keep_file`,
//! `docs/plugins.md`), as Terrain keeps the height maps its brushes change: the plugin's own reads
//! (and its geometry's) see the kept bytes, saving the scene (or the open prefab edit) writes them,
//! and opening another scene, or going back from a prefab edit without saving, drops them.
//!
//! Each command's undo step holds each file it kept as it was before (kept or on disk), so undo
//! and redo put it back; a stroke's later calls (one merge key) only add the files they reach for
//! the first time.
//!
//! A kept file also keeps what its file held when it was first kept (`docs/automation.md`, "Files
//! changed on disk"): one another program changed since is listed by `edit.changedOnDisk` (kind
//! `pluginFile`, always with unsaved changes), and saving refuses to write over it unless forced.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bayleaf_core::files::{OnDisk, Since};

use crate::confine::Access;
use crate::{CommandError, Session};

/// Most bytes of files all plugins keep unsaved at once.
pub(crate) const MAX_KEPT_BYTES: usize = 1 << 30;

/// The files kept unsaved, shared with the calls that read and keep them.
pub(crate) type Shared = Arc<Mutex<Kept>>;

/// A file as it was before a command kept it: its bytes (`None`: there was none), and whether it
/// was kept unsaved then.
pub(crate) type Before = (PathBuf, Option<Vec<u8>>, bool);

#[derive(Debug, Default)]
pub(crate) struct Kept {
    /// Each file kept unsaved by its full path: its bytes, or `None` for one taken away when saved
    /// (undo went back to before a command made it).
    pub(crate) files: BTreeMap<PathBuf, Option<Vec<u8>>>,
    /// While a command that may keep files runs: each it kept, as it was before, the first time.
    pub(crate) before: Option<Vec<Before>>,
    /// What each kept file's file held when it was first kept (none for one not there then).
    pub(crate) disk: BTreeMap<PathBuf, OnDisk>,
}

impl Kept {
    /// Bytes the kept files take.
    pub(crate) fn bytes(&self) -> usize {
        self.files.values().map(|b| b.as_ref().map_or(0, Vec::len)).sum()
    }
}

pub(crate) fn lock(shared: &Shared) -> MutexGuard<'_, Kept> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Notes what the file at `full` holds, unless it is already kept with a note: it is about to be
/// kept.
pub(crate) fn note_disk(kept: &mut Kept, full: &Path) {
    if kept.files.contains_key(full) && kept.disk.contains_key(full) {
        return;
    }
    match OnDisk::read(full) {
        Ok((_, disk)) => kept.disk.insert(full.to_path_buf(), disk),
        Err(_) => kept.disk.remove(full),
    };
}

/// The kept files another program changed on disk since they were first kept (or kept anew by
/// Keep Mine): each by its full path, with the file's version.
pub(crate) fn changed(session: &Session) -> Vec<(PathBuf, u64)> {
    let mut kept = lock(&session.plugins.unsaved);
    let Kept { files, disk, .. } = &mut *kept;
    files
        .keys()
        .filter_map(|path| match disk.get_mut(path)?.check(path) {
            Since::Changed(version) => Some((path.clone(), version)),
            _ => None,
        })
        .collect()
}

/// Refuses saving while a kept file (any, or one of `only`) changed on disk since it was kept.
pub(crate) fn refuse_changed(session: &Session, only: Option<&[PathBuf]>) -> Result<(), CommandError> {
    match changed(session).into_iter().find(|(path, _)| only.is_none_or(|only| only.contains(path))) {
        Some((path, _)) => Err(CommandError::ChangedOnDisk(crate::msg!(
            "{file}, which a plugin keeps until the scene is saved, changed on disk since: another program wrote it. Read it again (edit.reloadFromDisk with kind pluginFile), or save with force to write over it",
            file = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
        ))),
        None => Ok(()),
    }
}

/// Whether a plugin keeps the file at `path` (a full path) until the scene is saved.
pub(crate) fn is_kept(session: &Session, path: &Path) -> bool {
    lock(&session.plugins.unsaved).files.contains_key(path)
}

/// Lets go of the kept file at `path`, so plugins read it from disk as another program wrote it;
/// the undo steps that would keep it again forget it, as does an open prefab edit.
pub(crate) fn reload_file(session: &mut Session, path: &Path) -> Result<(), CommandError> {
    {
        let mut kept = lock(&session.plugins.unsaved);
        if kept.files.remove(path).is_none() {
            return Err(CommandError::BadParams(format!("no plugin keeps {}", path.display())));
        }
        kept.disk.remove(path);
    }
    for step in session.undo.iter_mut().chain(session.redo.iter_mut()) {
        step.kept.retain(|(p, _)| p != path);
    }
    for edit in &mut session.prefab_edits {
        edit.plugin_files.0.remove(path);
    }
    session.plugins.geometry.stale_all();
    Ok(())
}

/// Keeps the kept file at `path` as it is although its file changed: the file as it is now
/// counts as seen, and the next save writes over it.
pub(crate) fn keep_mine(session: &mut Session, path: &Path) -> Result<(), CommandError> {
    let (_, disk) = OnDisk::read(path).map_err(|e| CommandError::Said(crate::msg!("cannot read {path}: {e}", path = path.display(), e = e)))?;
    let mut kept = lock(&session.plugins.unsaved);
    if !kept.files.contains_key(path) {
        return Err(CommandError::BadParams(format!("no plugin keeps {}", path.display())));
    }
    kept.disk.insert(path.to_path_buf(), disk);
    drop(kept);
    session.dirty = true;
    Ok(())
}

/// The files `session`'s plugins keep unsaved, by full path.
pub fn unsaved(session: &Session) -> Vec<PathBuf> {
    lock(&session.plugins.unsaved).files.keys().cloned().collect()
}

/// Puts the file at `path` back as `before` held it (kept unsaved), and answers how it is now.
pub(crate) fn put_back(session: &Session, path: &std::path::Path, before: Option<Vec<u8>>) -> Result<Option<Vec<u8>>, String> {
    let mut kept = lock(&session.plugins.unsaved);
    let now = match kept.files.get(path) {
        Some(now) => now.clone(),
        None if bayleaf_core::files::is_file(path) => Some(bayleaf_core::files::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?),
        None => None,
    };
    note_disk(&mut kept, path);
    kept.files.insert(path.to_path_buf(), before);
    Ok(now)
}

/// Writes the kept files among `paths` (all with `None`) and lets go of them; answers how many.
fn write(session: &Session, paths: Option<&[PathBuf]>) -> Result<usize, CommandError> {
    let chosen: Vec<(PathBuf, Option<Vec<u8>>)> = {
        let kept = lock(&session.plugins.unsaved);
        kept.files.iter().filter(|(p, _)| paths.is_none_or(|paths| paths.contains(p))).map(|(p, b)| (p.clone(), b.clone())).collect()
    };
    for (path, bytes) in &chosen {
        let full = session.allowed(path, Access::Write)?;
        let done = match bytes {
            Some(bytes) => full.parent().map_or(Ok(()), bayleaf_core::files::create_dir_all).and_then(|()| bayleaf_core::files::write(&full, bytes)),
            None if bayleaf_core::files::is_file(&full) => bayleaf_core::files::remove_file(&full),
            None => Ok(()),
        };
        done.map_err(|e| CommandError::Failed(format!("{}: {e}", full.display())))?;
        let mut kept = lock(&session.plugins.unsaved);
        kept.files.remove(path);
        kept.disk.remove(path);
    }
    Ok(chosen.len())
}

/// Writes every kept file: with the scene's saving.
pub(crate) fn save_all(session: &Session) -> Result<usize, CommandError> {
    write(session, None)
}

/// Drops every kept file: another scene opens.
pub(crate) fn drop_all(session: &Session) {
    let mut kept = lock(&session.plugins.unsaved);
    kept.files.clear();
    kept.disk.clear();
}

/// The files the open prefab edit kept: what prefab.save writes.
pub(crate) fn prefab_paths(session: &Session) -> Vec<PathBuf> {
    session.prefab_edits.last().map(|edit| edit.plugin_files.0.keys().cloned().collect()).unwrap_or_default()
}

/// The files a prefab edit (`prefab.open`) kept, as they were before it: kept unsaved with those
/// bytes, or `None` for one that was as its file is.
#[derive(Default)]
pub(crate) struct ForPrefab(BTreeMap<PathBuf, Option<Option<Vec<u8>>>>);

/// Remembers the files the command just kept, the first time the open prefab edit keeps each.
pub(crate) fn keep_for_prefab(session: &mut Session, befores: &[Before]) {
    let Some(edit) = session.prefab_edits.last_mut() else { return };
    for (path, bytes, was_kept) in befores {
        edit.plugin_files.0.entry(path.clone()).or_insert_with(|| was_kept.then(|| bytes.clone()));
    }
}

/// Writes the files the open prefab edit kept: with prefab.save.
pub(crate) fn save_for_prefab(session: &mut Session) -> Result<usize, CommandError> {
    let Some(edit) = session.prefab_edits.last() else { return Ok(0) };
    let paths: Vec<PathBuf> = edit.plugin_files.0.keys().cloned().collect();
    let written = write(session, Some(&paths))?;
    // Now as their files are, which is what discarding later goes back to.
    if let Some(edit) = session.prefab_edits.last_mut() {
        edit.plugin_files.0.values_mut().for_each(|before| *before = None);
    }
    Ok(written)
}

/// Puts back the files the prefab edit `kept` was taken for kept: prefab.close with discard.
pub(crate) fn discard_for_prefab(session: &Session, kept: ForPrefab) {
    let mut files = lock(&session.plugins.unsaved);
    for (path, before) in kept.0 {
        match before {
            Some(bytes) => files.files.insert(path, bytes),
            None => files.files.remove(&path),
        };
    }
}
