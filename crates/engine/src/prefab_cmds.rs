//! Prefabs: an object and its children saved to a `.bprefab` file, to place again and again.
//!
//! A placed copy keeps a `prefab` link to its file. Apply writes a copy's objects to the file and
//! updates every other copy in the scene; opening a scene updates every copy from its file; Revert
//! reads the file again and drops the copy's own changes. Each copy keeps its own name and
//! transform, and the component changes made to it (its overrides) survive updates. A prefab may
//! hold copies of other prefabs: they update from their own files, inside the copy.
//!
//! A variant (`prefab.variant.create`) is a prefab made from another, its base: its file names the
//! base and keeps only its own changes (`crate::prefab_variants`), so it follows the base's.

use std::path::{Path, PathBuf};

use bayleaf_core::StableId;
use bayleaf_core::files::OnDisk;
use bayleaf_scene::Scene;
use bayleaf_scene::components::{Prefab, Transform};
use bayleaf_scene::doc::ObjectDoc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::confine::Access;
use crate::prefab_variants::{ObjectChanges, ValueChange, VariantChanges};
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// `format` of prefab files.
pub const PREFAB_FORMAT: &str = "bayleaf.prefab";
/// File extension of prefab files.
pub const PREFAB_EXTENSION: &str = "bprefab";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PrefabFile {
    format: String,
    /// The scene format version the components are written in.
    version: u32,
    /// A variant's base prefab, as links name it (scene format 69).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<String>,
    /// The prefab's root first, then its children, parents before their children. A variant has
    /// none of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    objects: Vec<ObjectDoc>,
    /// What a variant changes on its base.
    #[serde(default, skip_serializing_if = "VariantChanges::is_empty")]
    changes: VariantChanges,
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec =
        |id, label, params, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates: Mutates::Scene, enabled: always, run };
    vec![
        spec(
            "scene.prefab.create",
            "Save as Prefab",
            "{id, path}: saves the object and its children to a .bprefab file and links the object to it",
            prefab_create,
        ),
        spec("scene.prefab.place", "Place Prefab", "{path, parent?, index?}: adds a linked copy of a .bprefab file; returns {id}", prefab_place),
        spec(
            "scene.prefab.apply",
            "Apply to Prefab",
            "{id}: writes this copy to its prefab file and updates the other copies in the scene; returns {updated}",
            prefab_apply,
        ),
        spec(
            "scene.prefab.revert",
            "Revert to Prefab",
            "{id}: replaces this copy's objects with the prefab file's, keeping its name and transform",
            prefab_revert,
        ),
        spec(
            "scene.prefab.update",
            "Update from Files",
            "{sources?: [path]}: every copy of these prefab or model files (of every file when left out) reads its file again, keeping its own changes, as opening the scene does; for a file changed outside the editor (a model exported again). Returns {updated, problems}",
            prefab_update,
        ),
        CommandSpec {
            id: "prefab.open",
            label: "Open Prefab",
            menu: "",
            shortcut: "",
            params: "{path}: edits the prefab on its own: the scene and its undo history wait underneath, and prefab.close goes back; returns {source, depth}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| if s.is_playing() { Err(crate::msg!("stop play mode first")) } else { Ok(()) },
            run: prefab_open,
        },
        CommandSpec {
            id: "prefab.save",
            label: "Save Prefab",
            menu: "",
            shortcut: "",
            params: "{force?}: writes the open prefab to its file, with the height maps sculpted and the files plugins kept while it is open; returns {path}. Refused when another program changed the file since it was opened or last saved, or one of those since it was read or kept (edit.changedOnDisk); force writes over them",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| if s.prefab_edits.is_empty() { Err(crate::msg!("no prefab is open")) } else { Ok(()) },
            run: prefab_save,
        },
        CommandSpec {
            id: "prefab.close",
            label: "Back from Prefab",
            menu: "",
            shortcut: "",
            params: "{discard?}: goes back to the scene (or the prefab) underneath, whose copies update from the file; refuses unsaved changes unless discard",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| if s.prefab_edits.is_empty() { Err(crate::msg!("no prefab is open")) } else { Ok(()) },
            run: prefab_close,
        },
        CommandSpec {
            id: "prefab.variant.create",
            label: "Create Variant",
            menu: "",
            shortcut: "",
            params: "{base, path}: writes a new .bprefab at path made from the prefab base, keeping only its own changes (none yet but its root's name, the new file's name) and following the base's; a variant may be the base of another. Returns {path, source, base}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: variant_create,
        },
        CommandSpec {
            id: "prefab.variant.changes",
            label: "Variant Changes",
            menu: "",
            shortcut: "",
            params: "{path?}: what a variant changes on its base: the open prefab's (as edited, unsaved changes too) or the file's at path. Returns {base, bases, changes: {values, removedComponents, removedObjects, moved, added, order}}, bases being its base, that one's base and so on",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: variant_changes_cmd,
        },
        CommandSpec {
            id: "prefab.variant.revert",
            label: "Revert to Base",
            menu: "",
            shortcut: "",
            params: "{id, component, field?}: in the open variant, gives object id's component (or one field of it) the base's value again; a component the base lacks goes, one it has comes back",
            prompt: Prompt::None,
            mutates: Mutates::Scene,
            enabled: variant_open,
            run: variant_revert,
        },
        CommandSpec {
            id: "prefab.variant.apply",
            label: "Apply to Base",
            menu: "",
            shortcut: "",
            params: "{id, component, field?}: in the open variant, writes object id's component (or one field of it) to the base's file, so the base and its other variants get it; a component the object lacks goes from the base. Returns {base}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: variant_open,
            run: variant_apply,
        },
    ]
}

fn variant_open(session: &Session) -> Result<(), crate::Message> {
    match session.prefab_edits.last() {
        Some(edit) if edit.variant.is_some() => Ok(()),
        Some(_) => Err(crate::msg!("the open prefab is not a variant")),
        None => Err(crate::msg!("no prefab is open")),
    }
}

/// A prefab open on its own (`prefab.open`), and the scene it stands in front of.
pub(crate) struct PrefabEdit {
    /// The prefab's path as links name it.
    pub(crate) source: String,
    scene: Scene,
    dirty: bool,
    undo: Vec<crate::HistoryStep>,
    redo: Vec<crate::HistoryStep>,
    /// The height maps sculpted while it is open, as they were before (the session holds one copy
    /// of each map, which the scene underneath shares).
    pub(crate) terrain: crate::terrain_cmds::Kept,
    /// The files plugins kept until saving while it is open, as they were before.
    pub(crate) plugin_files: crate::plugins::held::ForPrefab,
    /// When the prefab is a variant: its base, and what it would hold with no changes of its own.
    variant: Option<OpenVariant>,
    /// The scene's saved point and floor in the undo history ([`Session::swap_scene_points`]).
    points: (Option<u64>, Option<u64>),
    /// What the prefab's own file held when it was opened or last saved ([`crate::disk_changes`]).
    pub(crate) disk: Option<OnDisk>,
    /// What the scene underneath hides in the Scene view; the prefab starts with nothing hidden.
    hidden: std::collections::BTreeSet<StableId>,
}

/// The base of a variant open on its own.
struct OpenVariant {
    base: String,
    /// The base's objects as the variant opens with no changes of its own ([`base_view`]).
    objects: Vec<ObjectDoc>,
}

impl PrefabEdit {
    /// The scene it stands in front of.
    pub(crate) fn scene(&self) -> &Scene {
        &self.scene
    }

    /// The scene it stands in front of, whether that has unsaved changes, and its undo and redo steps.
    /// The undo steps of the scene it stands in front of.
    pub(crate) fn undo_steps(&self) -> &[crate::HistoryStep] {
        &self.undo
    }

    /// Whether the scene it stands in front of has unsaved changes.
    pub(crate) fn underneath_dirty(&self) -> bool {
        self.dirty
    }

    pub(crate) fn underneath(&mut self) -> (&mut Scene, &mut bool, &mut Vec<crate::HistoryStep>, &mut Vec<crate::HistoryStep>) {
        (&mut self.scene, &mut self.dirty, &mut self.undo, &mut self.redo)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenParams {
    path: PathBuf,
}

fn prefab_open(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: OpenParams = parse(params)?;
    let source = link_path(session, &session.script_dir().join(&p.path));
    refuse_model(&source)?;
    if session.prefab_edits.iter().any(|e| e.source == source) {
        return Err(CommandError::Said(crate::msg!("{source} is already open", source = source)));
    }
    if session.prefab_edits.len() >= MAX_NESTING {
        return Err(CommandError::Said(crate::msg!("prefabs open inside one another at most {max_nesting} deep", max_nesting = MAX_NESTING)));
    }
    // A variant open underneath is edited against its base as it was when it opened.
    if let Some(edit) = session.prefab_edits.iter().find(|e| bases(session, &e.source).contains(&source)) {
        return Err(CommandError::Said(crate::msg!(
            "{source} is the base of {variant}, which is open: save it and go back first",
            source = source,
            variant = edit.source
        )));
    }
    let (scene, root, disk) = prefab_scene(session, &source)?;
    let edit = PrefabEdit {
        source: source.clone(),
        scene: std::mem::replace(&mut session.scene, scene),
        dirty: std::mem::take(&mut session.dirty),
        undo: std::mem::take(&mut session.undo),
        redo: std::mem::take(&mut session.redo),
        terrain: crate::terrain_cmds::Kept::default(),
        plugin_files: crate::plugins::held::ForPrefab::default(),
        variant: None,
        // The prefab starts as its file is, with no steps of its own.
        points: {
            let fresh = session.fresh_serial();
            session.swap_scene_points((Some(fresh), Some(fresh)))
        },
        disk,
        hidden: session.take_hidden_in_scene_view(),
    };
    session.prefab_edits.push(edit);
    let problems = follow_inside(session, &source, root);
    let mut result = json!({ "source": source, "depth": session.prefab_edits.len(), "problems": problems });
    if let Some(variant) = session.prefab_edits.last().and_then(|e| e.variant.as_ref()) {
        result["base"] = json!(variant.base);
    }
    Ok(result)
}

/// Prefab `source` as it opens on its own: a scene of its objects, its root at the origin; its
/// root; and what its own file held, taken before it was read (a variant's is its own file, not
/// its base's).
fn prefab_scene(session: &Session, source: &str) -> Result<(Scene, StableId, Option<OnDisk>), CommandError> {
    let own = session.allowed(&session.script_dir().join(source), Access::Read)?;
    let disk = OnDisk::read(&own).ok().map(|(_, disk)| disk);
    let objects = read_prefab(session, source)?;
    // The objects keep their ids from the file, so saving keeps them too and what names them
    // (a keyframe animation's parts) stays valid.
    let root = objects.first().map(|o| o.id).ok_or_else(|| CommandError::Said(crate::msg!("the prefab is empty")))?;
    let doc = bayleaf_scene::doc::SceneDoc {
        format: bayleaf_scene::doc::FORMAT.to_owned(),
        version: bayleaf_scene::doc::VERSION,
        settings: bayleaf_scene::lighting::SceneSettings::default(),
        objects,
    };
    let mut scene = Scene::from_doc(&doc)?;
    // Around the origin: copies keep their own transform anyway.
    at_origin(&mut scene, root)?;
    Ok((scene, root, disk))
}

/// After the prefab open on its own (`source`, with `root`) was read: copies of other prefabs
/// inside it come from their own files, and a variant's base is read. The problems are returned.
fn follow_inside(session: &mut Session, source: &str, root: StableId) -> Vec<String> {
    let mut problems = Vec::new();
    for nested in nested_copies(&session.scene, root) {
        if let Err(e) = refresh(session, nested, true, &mut vec![source.to_owned()]) {
            problems.push(e.to_string());
        }
    }
    if let Err(e) = read_variant_base(session) {
        problems.push(e.to_string());
    }
    problems
}

/// Reads the prefab open on its own (the innermost) again from its file, in place of what is
/// open; its undo steps go, and what it sculpted or plugins kept since it was saved. The problems
/// with files inside it are returned.
pub(crate) fn reload(session: &mut Session) -> Result<Vec<String>, CommandError> {
    let source = session.prefab_edits.last().map(|e| e.source.clone()).ok_or_else(|| CommandError::Said(crate::msg!("no prefab is open")))?;
    let (scene, root, disk) = prefab_scene(session, &source)?;
    if session.dirty
        && let Some(edit) = session.prefab_edits.last_mut()
    {
        let terrain = std::mem::take(&mut edit.terrain);
        let plugin_files = std::mem::take(&mut edit.plugin_files);
        crate::terrain_cmds::discard_kept(session, terrain);
        crate::plugins::held::discard_for_prefab(session, plugin_files);
    }
    session.scene = scene;
    if let Some(edit) = session.prefab_edits.last_mut() {
        edit.disk = disk;
    }
    session.dirty = false;
    session.forget(|s| matches!(s, crate::Snapshot::Scene(_)));
    #[cfg(feature = "terrain")]
    session.forget(|s| matches!(s, crate::Snapshot::Terrain(_)));
    let problems = follow_inside(session, &source, root);
    session.mark_saved(crate::Doc::Scene);
    Ok(problems)
}

/// Reads the base of the prefab open on its own again, when it is a variant, for what its changes
/// are while it is edited.
fn read_variant_base(session: &mut Session) -> Result<(), CommandError> {
    let Some(source) = session.prefab_edits.last().map(|e| e.source.clone()) else { return Ok(()) };
    let variant = match file_base(session, &source) {
        Some(base) => Some(OpenVariant { objects: base_view(session, &base)?, base }),
        None => None,
    };
    if let Some(edit) = session.prefab_edits.last_mut() {
        edit.variant = variant;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveParams {
    /// Writes over the prefab's file when another program changed it since it was opened or last
    /// saved.
    #[serde(default)]
    force: bool,
}

fn prefab_save(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SaveParams = parse(params)?;
    let source = session.prefab_edits.last().map(|e| e.source.clone()).ok_or_else(|| CommandError::Said(crate::msg!("no prefab is open")))?;
    let roots = session.scene.children(None).to_vec();
    let [root] = roots.as_slice() else {
        return Err(CommandError::Said(crate::msg!("a prefab has one root object, and this one has {roots}: put the others under one", roots = roots.len())));
    };
    refuse_self_copy(session, *root, &source)?;
    let objects = for_file(&session.scene, *root)?;
    let target = session.allowed(&session.script_dir().join(&source), Access::Write)?;
    if !p.force
        && let Some(edit) = session.prefab_edits.last_mut()
    {
        crate::disk_changes::refuse_changed(&mut edit.disk, &target)?;
    }
    if !p.force {
        crate::disk_changes::refuse_changed_with_scene(session, true)?;
    }
    let (path, disk) = write_objects(session, &target, objects, true)?;
    if let Some(edit) = session.prefab_edits.last_mut() {
        edit.disk = Some(disk);
    }
    // Its Terrains' height maps are files of their own.
    crate::terrain_cmds::save_kept(session)?;
    crate::plugins::held::save_for_prefab(session)?;
    session.dirty = false;
    session.mark_saved(crate::Doc::Scene);
    Ok(json!({ "path": path }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseParams {
    #[serde(default)]
    discard: bool,
}

fn prefab_close(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CloseParams = parse(params)?;
    if session.dirty && !p.discard {
        return Err(CommandError::Said(crate::msg!("the prefab has unsaved changes: save it (prefab.save), or go back with discard")));
    }
    let edit = session.prefab_edits.pop().ok_or_else(|| CommandError::Said(crate::msg!("no prefab is open")))?;
    // Sculpting since the last save goes too, as the prefab's undo steps do.
    if session.dirty {
        crate::terrain_cmds::discard_kept(session, edit.terrain);
        crate::plugins::held::discard_for_prefab(session, edit.plugin_files);
    }
    session.scene = edit.scene;
    session.dirty = edit.dirty;
    session.undo = edit.undo;
    session.redo = edit.redo;
    session.swap_scene_points(edit.points);
    session.give_back_hidden_in_scene_view(edit.hidden);
    // The copies underneath follow the file, keeping their own changes.
    let mut problems = refresh_all(session);
    // A variant underneath is edited against its base with the copies in it as they now are.
    if let Err(e) = read_variant_base(session) {
        problems.push(e.to_string());
    }
    for problem in &problems {
        session.log(crate::Level::Error, problem.clone());
    }
    Ok(json!({ "depth": session.prefab_edits.len(), "problems": problems }))
}

/// `path` as stored in a link: relative to the project folder when inside it, with `/`.
pub(crate) fn link_path(session: &Session, path: &Path) -> String {
    let base = session.script_dir();
    let base = std::fs::canonicalize(&base).unwrap_or(base);
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    match full.strip_prefix(&base) {
        Ok(relative) => relative.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"),
        Err(_) => path.to_string_lossy().replace('\\', "/"),
    }
}

/// The objects of prefab `source` (a path as links name it), root first; a variant's are its
/// base's with its changes made.
pub(crate) fn read_prefab(session: &Session, source: &str) -> Result<Vec<ObjectDoc>, CommandError> {
    read_chain(session, source, &mut Vec::new())
}

/// [`read_prefab`], `visited` holding the variants being read around it, so a variant made from
/// itself is refused.
fn read_chain(session: &Session, source: &str, visited: &mut Vec<String>) -> Result<Vec<ObjectDoc>, CommandError> {
    if crate::model_objects::is_model(source) {
        return crate::model_objects::objects(session, source, &mut Vec::new());
    }
    let (path, file) = read_file(session, source)?;
    let Some(base) = file.base else {
        return match file.objects.first() {
            Some(root) if root.parent.is_none() => Ok(file.objects),
            _ => Err(CommandError::Said(crate::msg!("{path} has no root object", path = path.display()))),
        };
    };
    if visited.iter().any(|v| *v == source) || visited.len() > MAX_NESTING {
        return Err(CommandError::Said(crate::msg!(
            "{source} is made from itself, or variants are made one from another more than {max_nesting} deep",
            source = source,
            max_nesting = MAX_NESTING
        )));
    }
    if crate::model_objects::is_model(&base) {
        return Err(CommandError::Said(crate::msg!("{path} is made from the model {base}: a variant's base is a prefab", path = path.display(), base = base)));
    }
    visited.push(source.to_owned());
    let objects = read_chain(session, &base, visited)?;
    visited.pop();
    Ok(crate::prefab_variants::resolve(&objects, &file.changes))
}

/// Prefab file `source` as written, its objects brought up to this engine's scene format.
fn read_file(session: &Session, source: &str) -> Result<(PathBuf, PrefabFile), CommandError> {
    let path = session.allowed(&session.script_dir().join(source), Access::Read)?;
    let text =
        bayleaf_core::files::read_to_string(&path).map_err(|e| CommandError::Said(crate::msg!("cannot read {path}: {e}", path = path.display(), e = e)))?;
    let read =
        bayleaf_scene::doc::read_text(&text).map_err(|e| CommandError::Said(crate::msg!("{path} is not a prefab: {e}", path = path.display(), e = e)))?;
    if !read.conflicts.is_empty() {
        let why = bayleaf_scene::merge::still_conflicted(read.conflicts.len());
        return Err(CommandError::Said(crate::msg!("{path}: {why}", path = path.display(), why = why)));
    }
    let file: PrefabFile =
        serde_json::from_value(read.value).map_err(|e| CommandError::Said(crate::msg!("{path} is not a prefab: {e}", path = path.display(), e = e)))?;
    if file.format != PREFAB_FORMAT || !(1..=bayleaf_scene::doc::VERSION).contains(&file.version) {
        return Err(CommandError::Said(crate::msg!("{path} is not a prefab this engine can read", path = path.display())));
    }
    if file.base.is_some() && !file.objects.is_empty() || file.base.is_none() && !file.changes.is_empty() {
        return Err(CommandError::Said(crate::msg!(
            "{path} is not a prefab: only a variant has changes, and it has no objects of its own",
            path = path.display()
        )));
    }
    file.changes.check().map_err(|e| CommandError::Said(crate::msg!("{path} is not a prefab: {e}", path = path.display(), e = e)))?;
    let mut file = file;
    bayleaf_scene::migrate_objects(file.version, &mut file.objects);
    bayleaf_scene::migrate_objects(file.version, &mut file.changes.added);
    Ok((path, file))
}

/// The base of prefab `source` when it is a variant whose file can be read.
fn file_base(session: &Session, source: &str) -> Option<String> {
    if crate::model_objects::is_model(source) {
        return None;
    }
    read_file(session, source).ok()?.1.base
}

/// The bases of prefab `source`: its base, that one's base and so on (empty for a prefab that is
/// not a variant).
pub(crate) fn bases(session: &Session, source: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut at = source.to_owned();
    while let Some(base) = file_base(session, &at) {
        if found.contains(&base) || base == source || found.len() > MAX_NESTING {
            break;
        }
        found.push(base.clone());
        at = base;
    }
    found
}

/// What a variant of `base` opens as with no changes of its own: the base's objects, the copies
/// inside updated from their files, the root at the origin. Objects inside copies keep the ids the
/// base's file gives them, so changes name them by those.
fn base_view(session: &mut Session, base: &str) -> Result<Vec<ObjectDoc>, CommandError> {
    let raw = read_prefab(session, base)?;
    let root = raw.first().map(|o| o.id).ok_or_else(|| CommandError::Said(crate::msg!("the prefab is empty")))?;
    let doc = bayleaf_scene::doc::SceneDoc {
        format: bayleaf_scene::doc::FORMAT.to_owned(),
        version: bayleaf_scene::doc::VERSION,
        settings: bayleaf_scene::lighting::SceneSettings::default(),
        objects: raw.clone(),
    };
    let mut scene = Scene::from_doc(&doc)?;
    at_origin(&mut scene, root)?;
    // Updated as `prefab.open` updates them, in a scene of its own.
    let held = std::mem::replace(&mut session.scene, scene);
    for nested in nested_copies(&session.scene, root) {
        // A copy whose file cannot be read keeps what the base's file holds, as when it opens.
        let _ = refresh(session, nested, true, &mut vec![base.to_owned()]);
    }
    let view = std::mem::replace(&mut session.scene, held).export(&[root]);
    let mut view = view?;
    crate::prefab_variants::match_copies(&mut view, &raw);
    Ok(view)
}

/// Puts `root`'s position at the origin, as a prefab opens.
fn at_origin(scene: &mut Scene, root: StableId) -> Result<(), CommandError> {
    if let Some(mut transform) = scene.get::<Transform>(root).cloned() {
        transform.position = [0.0; 3];
        scene.set(root, transform)?;
    }
    Ok(())
}

/// Object `id` and those below it, as a prefab file holds them: without the link to the file.
fn for_file(scene: &Scene, id: StableId) -> Result<Vec<ObjectDoc>, CommandError> {
    let mut objects = scene.export(&[id])?;
    // The file holds the object itself, not its link to the file.
    if let Some(root) = objects.first_mut() {
        root.components.remove("prefab");
    }
    Ok(objects)
}

/// Gives `objects` (a placed copy's) the ids the prefab's objects at the same places have, when
/// their names match, so the file keeps its ids and what names them (a variant's changes, a
/// keyframe animation's parts) stays valid.
fn keep_file_ids(objects: &mut [ObjectDoc], file: &[ObjectDoc]) {
    let name = |o: &ObjectDoc| o.components.get("name").cloned();
    let taken: std::collections::HashSet<StableId> = objects.iter().map(|o| o.id).collect();
    let mut renamed: std::collections::HashMap<StableId, StableId> = std::collections::HashMap::new();
    for (index, (ours, theirs)) in objects.iter().zip(file).enumerate() {
        if (index == 0 || name(ours) == name(theirs)) && (ours.id == theirs.id || !taken.contains(&theirs.id)) {
            renamed.insert(ours.id, theirs.id);
        }
    }
    for object in objects.iter_mut() {
        if let Some(id) = renamed.get(&object.id) {
            object.id = *id;
        }
        if let Some(parent) = object.parent.as_mut()
            && let Some(id) = renamed.get(parent)
        {
            *parent = *id;
        }
    }
}

/// Writes `objects` (root first) to the prefab file at `path`. With `keep_variant`, a variant's
/// file stays one and keeps only what they change on its base.
fn write_objects(session: &mut Session, path: &Path, objects: Vec<ObjectDoc>, keep_variant: bool) -> Result<(PathBuf, OnDisk), CommandError> {
    let path = session.allowed(path, Access::Write)?;
    let source = link_path(session, &path);
    let base = if keep_variant { file_base(session, &source) } else { None };
    let file = match base {
        Some(base) => {
            let view = base_view(session, &base)?;
            let mut objects = objects;
            // Where it is placed is the copy's own, not the variant's.
            if let Some(root) = objects.first_mut()
                && let (Some(ours), Some(theirs)) = (root.components.get_mut("transform"), view.first().and_then(|r| r.components.get("transform")))
            {
                ours["position"] = theirs["position"].clone();
            }
            let changes = crate::prefab_variants::diff(&objects, &view);
            PrefabFile { format: PREFAB_FORMAT.to_owned(), version: bayleaf_scene::doc::VERSION, base: Some(base), objects: Vec::new(), changes }
        }
        None => PrefabFile { format: PREFAB_FORMAT.to_owned(), version: bayleaf_scene::doc::VERSION, base: None, objects, changes: VariantChanges::default() },
    };
    write_file(&path, &file)
}

/// Writes `file` to `path`: the full path, and what it holds now.
fn write_file(path: &Path, file: &PrefabFile) -> Result<(PathBuf, OnDisk), CommandError> {
    let path = path.to_path_buf();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| CommandError::Said(crate::msg!("cannot make {parent}: {e}", parent = parent.display(), e = e)))?;
    }
    // Written as scenes are, so two people's changes to it merge (scene format 82).
    let value = serde_json::to_value(file).map_err(|e| CommandError::Failed(e.to_string()))?;
    let text = bayleaf_scene::doc::file_text(&value, &[]);
    std::fs::write(&path, &text).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))?;
    let disk = OnDisk::written(&path, text.as_bytes());
    Ok((path, disk))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateParams {
    id: StableId,
    path: PathBuf,
}

fn prefab_create(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CreateParams = parse(params)?;
    if p.path.extension().is_none_or(|e| e != PREFAB_EXTENSION) {
        return Err(CommandError::BadParams(format!("prefab files end in .{PREFAB_EXTENSION}")));
    }
    let path = session.script_dir().join(&p.path);
    let source = link_path(session, &path);
    refuse_self_copy(session, p.id, &source)?;
    let objects = for_file(&session.scene, p.id)?;
    let (written, _) = write_objects(session, &path, objects, false)?;
    let source = link_path(session, &written);
    session.scene.set(p.id, Prefab::new(source.clone()))?;
    Ok(json!({ "path": written, "source": source }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaceParams {
    path: PathBuf,
    #[serde(default)]
    parent: Option<StableId>,
    #[serde(default)]
    index: Option<usize>,
}

fn prefab_place(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PlaceParams = parse(params)?;
    let id = place(session, &p.path, p.parent, p.index)?;
    Ok(json!({ "id": id }))
}

/// Adds a linked copy of the `.bprefab` at `path` (relative to the project folder) under `parent`
/// at `index`; returns its root.
pub(crate) fn place(session: &mut Session, path: &Path, parent: Option<StableId>, index: Option<usize>) -> Result<StableId, CommandError> {
    let full = session.script_dir().join(path);
    let source = link_path(session, &full);
    let objects = read_prefab(session, &source)?;
    let id = *session.scene.import(&objects[..], parent, index)?.first().ok_or_else(|| CommandError::Said(crate::msg!("the prefab is empty")))?;
    session.scene.set(id, Prefab::new(source.clone()))?;
    // Copies of other prefabs inside it come from their own files.
    for nested in nested_copies(&session.scene, id) {
        refresh(session, nested, true, &mut vec![source.clone()])?;
    }
    Ok(id)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: StableId,
}

fn source_of(session: &Session, id: StableId) -> Result<String, CommandError> {
    session.scene.get::<Prefab>(id).map(|p| p.source.clone()).ok_or_else(|| CommandError::Said(crate::msg!("this object is not a placed prefab")))
}

fn prefab_apply(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    let source = source_of(session, p.id)?;
    refuse_model(&source)?;
    refuse_self_copy(session, p.id, &source)?;
    let path = session.script_dir().join(&source);
    let mut objects = for_file(&session.scene, p.id)?;
    if let Ok(file) = read_prefab(session, &source) {
        keep_file_ids(&mut objects, &file);
    }
    write_objects(session, &path, objects, true)?;
    // This copy now is the prefab: it has no changes of its own.
    session.scene.set(p.id, Prefab::new(source.clone()))?;
    let others: Vec<StableId> = session
        .scene
        .world_matrices()
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| *id != p.id && session.scene.get::<Prefab>(*id).is_some_and(|l| l.source == source))
        .collect();
    for other in &others {
        // An earlier update may have rebuilt the copy this one sat in.
        if session.scene.contains(*other) {
            refresh(session, *other, true, &mut Vec::new())?;
        }
    }
    Ok(json!({ "updated": others.len() }))
}

fn prefab_revert(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    let source = source_of(session, p.id)?;
    session.scene.set(p.id, Prefab::new(source))?;
    refresh(session, p.id, false, &mut Vec::new())?;
    Ok(json!({}))
}

/// A model placed as objects changes in the program it was made with, not here.
fn refuse_model(source: &str) -> Result<(), CommandError> {
    if crate::model_objects::is_model(source) {
        return Err(CommandError::Said(crate::msg!(
            "{source} is a model: change it in the program it was made with and export it again; its objects here update from it",
            source = source
        )));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateParams {
    #[serde(default)]
    sources: Option<Vec<String>>,
}

fn prefab_update(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: UpdateParams = parse(params)?;
    let wanted: Option<Vec<String>> = p.sources.map(|s| s.iter().map(|s| link_path(session, &session.script_dir().join(s))).collect());
    let copies: Vec<StableId> = session
        .scene
        .world_matrices()
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| {
            session.scene.get::<Prefab>(*id).is_some_and(|l| wanted.as_ref().is_none_or(|w| w.contains(&l.source)))
                && session.scene.parent(*id).is_none_or(|p| copy_of(&session.scene, p).is_none())
        })
        .collect();
    let mut problems = Vec::new();
    let mut updated = 0;
    for id in copies {
        // An earlier update may have rebuilt the copy this one sat in.
        if !session.scene.contains(id) {
            continue;
        }
        match refresh(session, id, true, &mut Vec::new()) {
            Ok(()) => updated += 1,
            Err(e) => problems.push(e.to_string()),
        }
    }
    Ok(json!({ "updated": updated, "problems": problems }))
}

/// A prefab may not hold a copy of itself, nor of a variant made from it.
fn refuse_self_copy(session: &Session, id: StableId, source: &str) -> Result<(), CommandError> {
    let holds_itself = |link: &Prefab| link.source == source || bases(session, &link.source).iter().any(|b| b == source);
    if order(&session.scene, id).iter().skip(1).any(|o| session.scene.get::<Prefab>(*o).is_some_and(holds_itself)) {
        return Err(CommandError::Said(crate::msg!("{source} would hold a copy of itself", source = source)));
    }
    Ok(())
}

/// Components a copy's own root keeps from the scene, not the file: its name, its place, its link
/// and whether it is switched on.
const KEPT: [&str; 4] = ["name", "transform", "prefab", "active"];

/// `root` and everything below it, in hierarchy order.
fn order(scene: &Scene, root: StableId) -> Vec<StableId> {
    scene.export(&[root]).map(|objects| objects.into_iter().map(|o| o.id).collect()).unwrap_or_default()
}

/// The nearest copy at or above `id`, and `id`'s index among that copy's objects.
fn copy_of(scene: &Scene, id: StableId) -> Option<(StableId, usize)> {
    let mut at = Some(id);
    while let Some(object) = at {
        if scene.get::<Prefab>(object).is_some() {
            return order(scene, object).iter().position(|o| *o == id).map(|index| (object, index));
        }
        at = scene.parent(object);
    }
    None
}

/// Copies inside `root` that are not inside another copy inside `root`.
fn nested_copies(scene: &Scene, root: StableId) -> Vec<StableId> {
    order(scene, root)
        .into_iter()
        .skip(1)
        .filter(|id| scene.get::<Prefab>(*id).is_some() && copy_of(scene, scene.parent(*id).unwrap_or(root)).is_some_and(|(c, _)| c == root))
        .collect()
}

/// Records that component `component` of object `id` was changed in the scene, so the copy it
/// belongs to keeps the change when it is updated from its file. A copy's own name and transform
/// are always its own; inside another copy they are that copy's change.
pub(crate) fn note_override(scene: &mut Scene, id: StableId, component: &str) {
    if let Some((root, index)) = override_owner(scene, id, component) {
        add_override(scene, root, index, component);
    }
}

/// The copy that keeps component `component` of `id` as its own change, and `id`'s index among
/// its objects: the nearest copy, or for a copy's own name and transform the copy around it.
fn override_owner(scene: &Scene, id: StableId, component: &str) -> Option<(StableId, usize)> {
    if component == "prefab" {
        return None;
    }
    let (root, index) = copy_of(scene, id)?;
    if index == 0 && KEPT.contains(&component) {
        let (outer, _) = copy_of(scene, scene.parent(root)?)?;
        let at = order(scene, outer).iter().position(|o| *o == root)?;
        return Some((outer, at));
    }
    Some((root, index))
}

/// What the prefab file gives component `component` of `id`: the file and the value, or `None`
/// when `id` is not part of a copy, the component is the copy's own (its name and transform), or
/// the file has no such component there (or cannot be read).
fn prefab_value(session: &Session, id: StableId, component: &str) -> Option<(String, Value)> {
    let (owner, index) = override_owner(&session.scene, id, component)?;
    let source = session.scene.get::<Prefab>(owner)?.source.clone();
    let objects = read_prefab(session, &source).ok()?;
    let value = objects.get(index)?.components.get(component)?.clone();
    Some((source, value))
}

/// Where Reset takes component `component` of `id` from: the prefab file it names, or `None` for
/// the component's defaults. With `script`, one script of the object's list: the prefab's values
/// only when the file has the same script at that place.
pub fn reset_source(session: &Session, id: StableId, component: &str, script: Option<usize>) -> Option<String> {
    reset_values(session, id, component, script).map(|(source, _)| source)
}

/// The prefab's value for a Reset (see [`reset_source`]): the whole component, or with `script`
/// that script's properties as a `Scripts` value holding the file's script.
pub(crate) fn reset_values(session: &Session, id: StableId, component: &str, script: Option<usize>) -> Option<(String, Value)> {
    let (source, value) = prefab_value(session, id, component)?;
    let Some(index) = script else { return Some((source, value)) };
    let file: bayleaf_scene::components::Scripts = serde_json::from_value(value).ok()?;
    let current = session.scene.get::<bayleaf_scene::components::Scripts>(id)?.0.get(index)?;
    let theirs = file.0.get(index).filter(|s| s.module == current.module)?;
    Some((source, serde_json::to_value(theirs).ok()?))
}

/// Drops the override of component `component` of `id` once it matches the prefab file again,
/// so changes to the file reach it.
pub(crate) fn forget_override(session: &mut Session, id: StableId, component: &str) {
    let Some((root, index)) = override_owner(&session.scene, id, component) else { return };
    let theirs = prefab_value(session, id, component).and_then(|(_, value)| stored(component, value));
    let same = theirs.is_some() && session.scene.component(id, component).ok() == theirs;
    let Some(mut link) = session.scene.get::<Prefab>(root).cloned() else { return };
    let key = format!("{index}/{component}");
    if same && link.overrides.contains(&key) {
        link.overrides.retain(|k| *k != key);
        let _ = session.scene.set(root, link);
    }
}

/// `value` of component `component` as the scene stores it, so fields a file leaves out compare
/// as their defaults.
fn stored(component: &str, value: Value) -> Option<Value> {
    let mut probe = Scene::new();
    let object = probe.create_object(None, "probe").ok()?;
    if probe.component(object, component).is_err() {
        probe.add_component(object, component).ok()?;
    }
    probe.set_component(object, component, value).ok()?;
    probe.component(object, component).ok()
}
fn add_override(scene: &mut Scene, root: StableId, index: usize, component: &str) {
    let Some(mut link) = scene.get::<Prefab>(root).cloned() else { return };
    let key = format!("{index}/{component}");
    if !link.overrides.contains(&key) && link.overrides.len() < bayleaf_scene::components::MAX_PREFAB_OVERRIDES {
        link.overrides.push(key);
        let _ = scene.set(root, link);
    }
}

/// One copy's overrides with their values (`None`: the component was removed).
struct Kept {
    /// The copy's index inside the copy being updated (0 for that copy itself), and its file.
    at: usize,
    source: String,
    /// Each override's object (by index, and for a model's objects by name path, which finds the
    /// node again when the file gains or loses nodes), component and value.
    values: Vec<(usize, Option<String>, String, Option<Value>)>,
}

/// Updates copy `root` from its file. With `keep`, the overrides of it and of the copies inside it
/// are put back afterwards; the copies inside it update from their own files first. `visited`
/// holds the files being updated around it, so a prefab that holds itself is refused.
fn refresh(session: &mut Session, root: StableId, keep: bool, visited: &mut Vec<String>) -> Result<(), CommandError> {
    let source = source_of(session, root)?;
    if visited.contains(&source) || visited.len() > MAX_NESTING {
        return Err(CommandError::Said(crate::msg!(
            "{source} holds a copy of itself, or prefabs nest more than {max_nesting} deep",
            source = source,
            max_nesting = MAX_NESTING
        )));
    }
    let objects = read_prefab(session, &source)?;
    let kept: Vec<Kept> = if keep { capture(&session.scene, root) } else { Vec::new() };
    replace_contents(&mut session.scene, root, &objects)?;
    visited.push(source);
    for nested in nested_copies(&session.scene, root) {
        refresh(session, nested, true, visited)?;
    }
    visited.pop();
    let scene = &mut session.scene;
    let now = order(scene, root);
    for copy in kept {
        let Some(&target) = now.get(copy.at) else { continue };
        let Some(mut link) = scene.get::<Prefab>(target).cloned().filter(|l| l.source == copy.source) else { continue };
        let objects = order(scene, target);
        for (index, named, component, value) in copy.values {
            let index = match named {
                Some(named) => match objects.iter().position(|o| crate::model_objects::name_path(scene, target, *o) == named) {
                    Some(found) => found,
                    None => continue,
                },
                None => index,
            };
            let Some(&object) = objects.get(index) else { continue };
            // Best effort: a change that no longer fits the file is dropped.
            let applied = match value {
                Some(value) => {
                    if scene.component(object, &component).is_err() {
                        let _ = scene.add_component(object, &component);
                    }
                    scene.set_component(object, &component, value).is_ok()
                }
                None => scene.component(object, &component).is_err() || scene.remove_component(object, &component).is_ok(),
            };
            let key = format!("{index}/{component}");
            if applied && !link.overrides.contains(&key) {
                link.overrides.push(key);
            }
        }
        let _ = scene.set(target, link);
    }
    Ok(())
}

/// Most prefabs inside one another.
const MAX_NESTING: usize = 16;

/// The overrides of copy `root` and of the copies inside it, with their current values.
fn capture(scene: &Scene, root: StableId) -> Vec<Kept> {
    let all = order(scene, root);
    all.iter()
        .enumerate()
        .filter_map(|(at, id)| {
            let link = scene.get::<Prefab>(*id)?;
            let objects = order(scene, *id);
            let by_name = crate::model_objects::is_model(&link.source);
            let values = link
                .parsed_overrides()
                .filter_map(|(index, component)| {
                    let object = *objects.get(index)?;
                    let named = by_name.then(|| crate::model_objects::name_path(scene, *id, object));
                    Some((index, named, component.to_owned(), scene.component(object, component).ok()))
                })
                .collect();
            Some(Kept { at, source: link.source.clone(), values })
        })
        .collect()
}

/// Updates every copy in the scene from its file, keeping overrides. Copies whose file cannot be
/// read keep what the scene holds; the problems are returned.
pub(crate) fn refresh_all(session: &mut Session) -> Vec<String> {
    let outermost: Vec<StableId> = session
        .scene
        .world_matrices()
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| session.scene.get::<Prefab>(*id).is_some() && session.scene.parent(*id).is_none_or(|p| copy_of(&session.scene, p).is_none()))
        .collect();
    let mut problems = Vec::new();
    for id in outermost {
        if let Err(e) = refresh(session, id, true, &mut Vec::new()) {
            problems.push(e.to_string());
        }
    }
    problems
}
/// Makes `id` and its children match the prefab `objects`, keeping `id`'s own name, transform,
/// link and place in the hierarchy, so the copy stays where it was and keeps its id.
fn replace_contents(scene: &mut Scene, id: StableId, objects: &[ObjectDoc]) -> Result<(), CommandError> {
    let Some((root, rest)) = objects.split_first() else { return Ok(()) };
    // The objects below `id` before, by their place and their names' path from `id`: an object
    // the file still has at the same place, or under the same unique path, keeps its id, so ids
    // stay the same when a scene is opened again (its copies update from their files then).
    let before: Vec<(StableId, String)> = order(scene, id).into_iter().skip(1).map(|o| (o, crate::model_objects::name_path(scene, id, o))).collect();
    for child in scene.children(Some(id)).to_vec() {
        scene.delete_object(child)?;
    }
    let keep = KEPT;
    let current: Vec<&'static str> = scene.components(id)?.into_iter().map(|(name, _)| name).collect();
    for name in current {
        if !keep.contains(&name) && !root.components.contains_key(name) {
            scene.remove_component(id, name)?;
        }
    }
    for (name, value) in root.components.iter().filter(|(name, _)| !keep.contains(&name.as_str())) {
        if scene.component(id, name).is_err() {
            scene.add_component(id, name)?;
        }
        scene.set_component(id, name, value.clone())?;
    }
    // The root's children become top-level objects of the import, under `id`.
    let children: Vec<ObjectDoc> = rest
        .iter()
        .cloned()
        .map(|mut o| {
            if o.parent == Some(root.id) {
                o.parent = None;
            }
            o
        })
        .collect();
    let ids = kept_ids(&children, &before, id);
    scene.import_as(&children, Some(id), None, &ids)?;
    Ok(())
}

/// The ids `children` (a copy's objects below its root, in the order a file lists them) take
/// again from `before` (the objects that were there, in hierarchy order, with their name paths):
/// the one at the same place in hierarchy order when its path matches, else the one with the same
/// path when only one had it. The others get new ids ([`Scene::import_as`] gives those).
fn kept_ids(children: &[ObjectDoc], before: &[(StableId, String)], root: StableId) -> Vec<StableId> {
    // Hierarchy order of `children` (as the import places them) and the name path of each.
    let mut below: std::collections::HashMap<Option<StableId>, Vec<usize>> = std::collections::HashMap::new();
    for (at, object) in children.iter().enumerate() {
        below.entry(object.parent).or_default().push(at);
    }
    let name = |o: &ObjectDoc| o.components.get("name").and_then(Value::as_str).unwrap_or("Object").to_owned();
    let mut paths: Vec<String> = vec![String::new(); children.len()];
    let mut placed: Vec<usize> = Vec::with_capacity(children.len());
    let mut stack: Vec<(usize, String)> = below.get(&None).into_iter().flatten().rev().map(|at| (*at, String::new())).collect();
    while let Some((at, above)) = stack.pop() {
        let path = if above.is_empty() { name(&children[at]) } else { format!("{above}/{}", name(&children[at])) };
        for child in below.get(&Some(children[at].id)).into_iter().flatten().rev() {
            stack.push((*child, path.clone()));
        }
        paths[at] = path;
        placed.push(at);
    }
    let mut ids: Vec<Option<StableId>> = vec![None; children.len()];
    let mut taken: std::collections::HashSet<StableId> = std::collections::HashSet::new();
    for (place, at) in placed.iter().enumerate() {
        if let Some((old, path)) = before.get(place)
            && *path == paths[*at]
        {
            ids[*at] = Some(*old);
            taken.insert(*old);
        }
    }
    for at in placed {
        if ids[at].is_some() {
            continue;
        }
        let mut same = before.iter().filter(|(_, path)| *path == paths[at]);
        if let (Some((old, _)), None) = (same.next(), same.next())
            && taken.insert(*old)
        {
            ids[at] = Some(*old);
        }
    }
    // An object with no id kept takes a new one: the import does not give an id already in the
    // scene, so the root's own stands in for "none".
    ids.into_iter().map(|id| id.unwrap_or(root)).collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VariantCreateParams {
    base: PathBuf,
    path: PathBuf,
}

fn variant_create(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: VariantCreateParams = parse(params)?;
    for path in [&p.base, &p.path] {
        if path.extension().is_none_or(|e| e != PREFAB_EXTENSION) {
            return Err(CommandError::BadParams(format!("a variant and its base are prefab files, ending in .{PREFAB_EXTENSION}")));
        }
    }
    let full = session.script_dir().join(&p.path);
    let base = link_path(session, &session.script_dir().join(&p.base));
    if link_path(session, &full) == base {
        return Err(CommandError::Said(crate::msg!("a prefab cannot be made from itself")));
    }
    let path = session.allowed(&full, Access::Write)?;
    let objects = read_prefab(session, &base)?;
    if path.exists() {
        return Err(CommandError::Said(crate::msg!("{path} is already there: choose another name", path = path.display())));
    }
    let root = objects.first().map(|o| o.id).ok_or_else(|| CommandError::Said(crate::msg!("the prefab is empty")))?;
    // Its root is named as its file, so its copies tell it from the base's.
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let changes = VariantChanges {
        values: vec![ValueChange { object: root, component: "name".to_owned(), value: Some(json!(name)), fields: None }],
        ..VariantChanges::default()
    };
    let file = PrefabFile { format: PREFAB_FORMAT.to_owned(), version: bayleaf_scene::doc::VERSION, base: Some(base.clone()), objects: Vec::new(), changes };
    let (written, _) = write_file(&path, &file)?;
    Ok(json!({ "path": written, "source": link_path(session, &written), "base": base }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VariantChangesParams {
    #[serde(default)]
    path: Option<PathBuf>,
}

fn variant_changes_cmd(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: VariantChangesParams = parse(params)?;
    let (source, base, changes) = match p.path {
        Some(path) => {
            let source = link_path(session, &session.script_dir().join(path));
            let (path, file) = read_file(session, &source)?;
            let base = file.base.ok_or_else(|| CommandError::Said(crate::msg!("{path} is not a variant", path = path.display())))?;
            (source, base, file.changes)
        }
        None => {
            let edit = session.prefab_edits.last().ok_or_else(|| CommandError::Said(crate::msg!("no prefab is open: name a variant's file")))?;
            let variant = edit.variant.as_ref().ok_or_else(|| CommandError::Said(crate::msg!("the open prefab is not a variant")))?;
            let current = open_objects(session)?;
            (edit.source.clone(), variant.base.clone(), crate::prefab_variants::diff(&current, &variant.objects))
        }
    };
    let mut chain = vec![base.clone()];
    chain.extend(bases(session, &base));
    Ok(json!({ "source": source, "base": base, "bases": chain, "changes": changes }))
}

/// The objects of the prefab open on its own: its root (the first object at the top) and those
/// below it.
fn open_objects(session: &Session) -> Result<Vec<ObjectDoc>, CommandError> {
    let root = *session.scene.children(None).first().ok_or_else(|| CommandError::Said(crate::msg!("the prefab is empty")))?;
    Ok(session.scene.export(&[root])?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VariantFieldParams {
    id: StableId,
    component: String,
    #[serde(default)]
    field: Option<String>,
}

/// The open variant's base, the base's objects as it opens, and the id in them of object `id`.
fn variant_target(session: &Session, id: StableId) -> Result<(String, Vec<ObjectDoc>, StableId), CommandError> {
    let variant =
        session.prefab_edits.last().and_then(|e| e.variant.as_ref()).ok_or_else(|| CommandError::Said(crate::msg!("the open prefab is not a variant")))?;
    if !session.scene.contains(id) {
        return Err(CommandError::Said(crate::msg!("there is no object {id}", id = id)));
    }
    let current = open_objects(session)?;
    let base_id = crate::prefab_variants::base_id(&current, &variant.objects, id);
    if !variant.objects.iter().any(|o| o.id == base_id) {
        return Err(CommandError::Said(crate::msg!("this object is the variant's own: its base has no such object")));
    }
    Ok((variant.base.clone(), variant.objects.clone(), base_id))
}

fn variant_revert(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: VariantFieldParams = parse(params)?;
    let (_, base, base_id) = variant_target(session, p.id)?;
    let theirs = base.iter().find(|o| o.id == base_id).and_then(|o| o.components.get(&p.component)).cloned();
    match (p.field, theirs) {
        (Some(field), Some(Value::Object(theirs))) => {
            let value = theirs
                .get(&field)
                .cloned()
                .ok_or_else(|| CommandError::Said(crate::msg!("the base's {component} has no field {field}", component = p.component, field = field)))?;
            let mut ours = session
                .scene
                .component(p.id, &p.component)
                .map_err(|_| CommandError::Said(crate::msg!("this object has no {component}: revert the whole component", component = p.component)))?;
            let fields = ours.as_object_mut().ok_or_else(|| CommandError::Said(crate::msg!("{component} has no fields", component = p.component)))?;
            fields.insert(field, value);
            session.scene.set_component(p.id, &p.component, ours)?;
        }
        (Some(field), _) => {
            return Err(CommandError::Said(crate::msg!("the base has no {component} with a field {field}", component = p.component, field = field)));
        }
        (None, Some(value)) => {
            if session.scene.component(p.id, &p.component).is_err() {
                session.scene.add_component(p.id, &p.component)?;
            }
            session.scene.set_component(p.id, &p.component, value)?;
        }
        (None, None) => {
            if session.scene.component(p.id, &p.component).is_err() {
                return Err(CommandError::Said(crate::msg!("neither this object nor its base has {component}", component = p.component)));
            }
            session.scene.remove_component(p.id, &p.component)?;
        }
    }
    Ok(json!({}))
}

fn variant_apply(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: VariantFieldParams = parse(params)?;
    let (base, view, base_id) = variant_target(session, p.id)?;
    if crate::prefab_variants::inside_copies(&view).contains(&base_id) {
        return Err(CommandError::Said(crate::msg!("this object is inside a copy of another prefab in the base: change it in that prefab")));
    }
    let ours = session.scene.component(p.id, &p.component).ok();
    // The base's own objects, with the change, written back to its file.
    let mut objects = read_prefab(session, &base)?;
    let target = objects.iter_mut().find(|o| o.id == base_id).ok_or_else(|| CommandError::Said(crate::msg!("the base's file has no such object")))?;
    match (p.field, ours) {
        (Some(field), Some(Value::Object(ours))) => {
            let value = ours
                .get(&field)
                .cloned()
                .ok_or_else(|| CommandError::Said(crate::msg!("{component} has no field {field}", component = p.component, field = field)))?;
            match target.components.get_mut(&p.component) {
                Some(Value::Object(theirs)) => {
                    theirs.insert(field, value);
                }
                _ => return Err(CommandError::Said(crate::msg!("the base has no {component}: apply the whole component", component = p.component))),
            }
        }
        (Some(field), _) => {
            return Err(CommandError::Said(crate::msg!("this object has no {component} with a field {field}", component = p.component, field = field)));
        }
        (None, Some(value)) => {
            target.components.insert(p.component.clone(), value);
        }
        (None, None) => {
            if target.components.remove(&p.component).is_none() {
                return Err(CommandError::Said(crate::msg!("neither this object nor its base has {component}", component = p.component)));
            }
        }
    }
    write_objects(session, &session.script_dir().join(&base), objects, true)?;
    read_variant_base(session)?;
    Ok(json!({ "base": base }))
}

/// The base of the prefab open on its own, when it is a variant.
pub fn open_variant_base(session: &Session) -> Option<&str> {
    session.prefab_edits.last().and_then(|e| e.variant.as_ref()).map(|v| v.base.as_str())
}

/// How object `id` of the variant open on its own differs from its base; `None` when no variant
/// is open or the object is as the base has it.
pub fn variant_changes(session: &Session, id: StableId) -> Option<ObjectChanges> {
    let variant = session.prefab_edits.last()?.variant.as_ref()?;
    let current = open_objects(session).ok()?;
    crate::prefab_variants::object_changes(&current, &variant.objects, id)
}
