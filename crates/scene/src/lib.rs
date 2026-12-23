//! L2: object hierarchy with attached components, stored on top of the ECS.
//!
//! Every object is an ECS entity with a [`StableId`], a [`components::Name`] and a
//! [`components::Transform`]. The parent/child order lives in the scene, not in the ECS, so
//! reordering never moves component data. Prefabs come in a later milestone.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod baked;
pub mod changes;
pub mod components;
pub mod data;
pub mod doc;
pub mod enums;
pub mod inspector;
pub mod lighting;
pub mod merge;
pub mod plural;
pub mod post;
pub mod registry;
pub mod save_game;
pub mod spline;
pub mod terrain;
pub mod text;
pub mod tile_grid;
pub mod tiles;
pub mod timeline;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use bayleaf_core::StableId;
use bayleaf_core::hash::IdMap;
use bayleaf_core::math::DMat4;
use bayleaf_ecs::{Entity, World};
use serde_json::Value;

use components::{Name, Transform};
use doc::{ObjectDoc, SceneDoc};
use registry::{ComponentRegistry, PluginComponents, intern, is_plugin_key};

/// Most objects one paste may add.
pub const MAX_IMPORT: usize = 100_000;

/// Errors from scene operations. Messages are shown to the user.
#[derive(Debug, thiserror::Error)]
pub enum SceneError {
    #[error("no object with id {0}")]
    UnknownObject(StableId),
    #[error("unknown component \"{0}\"")]
    UnknownComponent(String),
    #[error("object {object} has no \"{component}\" component")]
    MissingComponent { object: StableId, component: String },
    #[error("object {object} already has a \"{component}\" component")]
    DuplicateComponent { object: StableId, component: String },
    #[error("the \"{0}\" component cannot be removed")]
    NotRemovable(String),
    #[error("invalid \"{component}\" value: {message}")]
    InvalidValue { component: String, message: String },
    #[error("an object cannot become a child of itself or of its own descendant")]
    Cycle,
    #[error("scene file: {0}")]
    Format(String),
    #[error("{0}")]
    Io(String),
    #[error("{0}")]
    Internal(String),
}

/// Where the log of object changes stood ([`Scene::change_mark`]): in which scene, and how far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChangeMark {
    scene: u64,
    at: u64,
}

/// Where an object is kept in its scene ([`Scene::key`]), to reach it without a lookup by id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectKey {
    id: StableId,
    entity: Entity,
}

/// The objects of one scene and their hierarchy.
pub struct Scene {
    world: World,
    registry: ComponentRegistry,
    entities: IdMap<StableId, Entity>,
    parents: IdMap<StableId, Option<StableId>>,
    children: IdMap<Option<StableId>, Vec<StableId>>,
    /// The scene's own settings (its lighting asset).
    settings: lighting::SceneSettings,
    /// Counts changes to anything but transforms: objects, their names and components, the
    /// hierarchy. Each scene starts at a number no other scene of the process starts at, so what is
    /// cached against it (the scripts' view of the world) never mixes two scenes.
    structure: u64,
    /// The objects whose transforms were written, in order, for following changes from step to step
    /// ([`Scene::transforms_written_since`]); the first one's place in every write so far.
    transform_log: Vec<StableId>,
    transform_log_start: u64,
    /// The objects whose names, components other than transforms or places in the hierarchy
    /// changed, in order ([`Scene::changed_since`]); the first one's place in every change so far.
    /// `origin` tells this scene's marks from another's.
    change_log: Vec<StableId>,
    change_log_start: u64,
    origin: u64,
    /// Counts the times objects came, went or changed places in the hierarchy ([`Scene::order`]).
    order: u64,
    /// The camera a cutscene cut to, shown in place of the first one; never saved.
    live_camera: Option<LiveCamera>,
    /// Objects a cutscene turned off: they and everything under them are not drawn; never saved.
    off: std::collections::BTreeSet<StableId>,
    /// What a cutscene's post-processing tracks set over the picture's; never saved.
    post_keys: post::PostKeys,
    /// Counts the times the Reflection Volumes were asked to draw the scene around them again (the
    /// scene edited, or `render.reflections.capture`). Starts, like `structure`, at a number no other
    /// scene starts at, so a scene opened or put back by undo is drawn again too; never saved.
    reflection_captures: u64,
    /// The same, for each volume asked on its own.
    reflection_captures_of: std::collections::BTreeMap<StableId, u64>,
    /// Counts the times the Camera Pictures were asked to draw again (the scene edited, or
    /// `picture.refresh`), and the same for each camera asked on its own; never saved.
    picture_refreshes: u64,
    picture_refreshes_of: std::collections::BTreeMap<StableId, u64>,
    /// What edits changed while recording ([`Scene::record_changes`]), for undo; never saved.
    changes: Option<changes::Changes>,
}

/// The camera a cutscene shows: `camera`, or while a blend runs, the view `blend` (0 to 1) of
/// the way from `from` to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveCamera {
    pub camera: StableId,
    pub from: Option<StableId>,
    pub blend: f32,
}

/// Where the next scene's structure count starts: far apart, so no two scenes' counts meet.
static NEXT_STRUCTURE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn first_structure() -> u64 {
    NEXT_STRUCTURE.fetch_add(1 << 40, std::sync::atomic::Ordering::Relaxed)
}

impl Default for Scene {
    fn default() -> Self {
        let structure = first_structure();
        Self {
            world: World::new(),
            registry: ComponentRegistry::builtin(),
            entities: IdMap::default(),
            parents: IdMap::default(),
            children: IdMap::default(),
            settings: lighting::SceneSettings::default(),
            structure,
            transform_log: Vec::new(),
            transform_log_start: 0,
            change_log: Vec::new(),
            change_log_start: 0,
            origin: structure,
            order: 0,
            live_camera: None,
            off: std::collections::BTreeSet::new(),
            post_keys: post::PostKeys::default(),
            reflection_captures: first_structure(),
            reflection_captures_of: std::collections::BTreeMap::new(),
            picture_refreshes: 0,
            picture_refreshes_of: std::collections::BTreeMap::new(),
            changes: None,
        }
    }
}

impl Scene {
    /// The camera a cutscene shows in place of the scene's first, if one does.
    pub fn live_camera(&self) -> Option<LiveCamera> {
        self.live_camera.filter(|live| self.contains(live.camera))
    }

    /// Shows `camera` in place of the scene's first camera (a cutscene's cut), or (`None`) the
    /// scene's own again. Kept while the scene is open, never saved.
    pub fn set_live_camera(&mut self, camera: Option<LiveCamera>) {
        self.live_camera = camera;
    }

    /// What a cutscene's post-processing tracks set over the picture's own post-processing now.
    pub fn post_keys(&self) -> post::PostKeys {
        self.post_keys
    }

    /// Sets what a cutscene's post-processing tracks set over the picture's (empty: none). Kept
    /// while the scene is open, never saved.
    pub fn set_post_keys(&mut self, keys: post::PostKeys) {
        self.post_keys = keys;
    }

    /// Which drawing of the scene the Reflection Volume on `id` should show, if its update is Once:
    /// when this changes, it draws the scene around it again. Never saved.
    pub fn reflection_captures(&self, id: StableId) -> (u64, u64) {
        (self.reflection_captures, self.reflection_captures_of.get(&id).copied().unwrap_or(0))
    }

    /// Asks the Reflection Volume on `id`, or (`None`) every one, to draw the scene around it again
    /// at the next frame drawn.
    pub fn capture_reflections(&mut self, id: Option<StableId>) {
        match id {
            Some(id) => *self.reflection_captures_of.entry(id).or_insert(0) += 1,
            None => self.reflection_captures += 1,
        }
    }

    /// Which drawing the Camera Picture of the camera on `id` should show, when it is drawn only when
    /// asked: when this changes, it is drawn again. Never saved.
    pub fn picture_refreshes(&self, id: StableId) -> (u64, u64) {
        (self.picture_refreshes, self.picture_refreshes_of.get(&id).copied().unwrap_or(0))
    }

    /// Asks the Camera Picture of the camera on `id`, or (`None`) every one, to draw again at the
    /// next frame drawn.
    pub fn refresh_pictures(&mut self, id: Option<StableId>) {
        match id {
            Some(id) => *self.picture_refreshes_of.entry(id).or_insert(0) += 1,
            None => self.picture_refreshes += 1,
        }
    }

    /// Turns object `id` off (it and everything under it are not drawn) or on again. Kept while
    /// the scene is open, never saved. Returns whether it changed.
    pub fn set_off(&mut self, id: StableId, off: bool) -> bool {
        let changed = if off { self.contains(id) && self.off.insert(id) } else { self.off.remove(&id) };
        if changed {
            self.structure += 1;
            self.changed(id);
        }
        changed
    }

    /// Whether `id` itself was turned off.
    pub fn is_off(&self, id: StableId) -> bool {
        self.off.contains(&id)
    }

    /// Whether `id` is drawn: it is on in the world ([`Scene::is_active`]) and neither it nor any
    /// object above it was turned off by a cutscene.
    pub fn is_shown(&self, id: StableId) -> bool {
        if self.off.is_empty() {
            return self.is_active(id);
        }
        let mut at = Some(id);
        while let Some(object) = at {
            if self.off.contains(&object) || !self.is_active_self(object) {
                return false;
            }
            at = self.parent(object);
        }
        true
    }

    /// Whether `id` itself is switched on (its Active component), whatever the objects above it
    /// are. An object without the component is on; so is one not in the scene.
    pub fn is_active_self(&self, id: StableId) -> bool {
        self.get::<components::Active>(id).is_none_or(|a| a.0)
    }

    /// Whether `id` is on in the world: it and every object above it are switched on. An object
    /// switched off leaves out of the game everything under it too.
    pub fn is_active(&self, id: StableId) -> bool {
        let mut at = Some(id);
        while let Some(object) = at {
            if !self.is_active_self(object) {
                return false;
            }
            at = self.parent(object);
        }
        true
    }

    /// Switches `id` on or off. Off gives it an Active component of `false`; on takes the component
    /// away, so a scene file keeps it only on objects switched off. Returns whether the object's own
    /// switch changed.
    pub fn set_active(&mut self, id: StableId, active: bool) -> Result<bool, SceneError> {
        self.entity(id)?;
        let was = self.is_active_self(id);
        if active {
            if self.get::<components::Active>(id).is_some() {
                self.remove_component(id, <components::Active as components::SceneComponent>::NAME)?;
            }
        } else if was {
            self.set(id, components::Active(false))?;
        }
        Ok(was != active)
    }

    /// Local-to-world matrix of every object that is on in the world ([`Scene::is_active`]),
    /// parents before children in hierarchy order: [`Scene::world_matrices`] without the objects
    /// switched off and everything under them. What runs the game goes through these.
    pub fn active_world_matrices(&self) -> Vec<(StableId, DMat4)> {
        self.world_matrices_where(|id| self.is_active_self(id))
    }

    /// The same for the objects drawn ([`Scene::is_shown`]): also without what a cutscene turned
    /// off.
    pub fn shown_world_matrices(&self) -> Vec<(StableId, DMat4)> {
        self.world_matrices_where(|id| self.is_active_self(id) && !self.off.contains(&id))
    }

    /// World matrices of the objects `keep` keeps, leaving out with each object it does not keep
    /// everything under it.
    fn world_matrices_where(&self, keep: impl Fn(StableId) -> bool) -> Vec<(StableId, DMat4)> {
        let mut out = Vec::with_capacity(self.entities.len());
        let on = |id: &&StableId| keep(**id);
        let mut stack: Vec<(StableId, DMat4)> = self.children(None).iter().rev().filter(on).map(|id| (*id, DMat4::IDENTITY)).collect();
        while let Some((id, parent_matrix)) = stack.pop() {
            let local = self.get::<Transform>(id).map_or(DMat4::IDENTITY, Transform::matrix);
            let world = parent_matrix * local;
            out.push((id, world));
            stack.extend(self.children(Some(id)).iter().rev().filter(on).map(|child| (*child, world)));
        }
        out
    }
}

impl Scene {
    /// The scene's own settings.
    pub fn settings(&self) -> &lighting::SceneSettings {
        &self.settings
    }

    /// Changes the scene's own settings, after checking them.
    pub fn set_settings(&mut self, settings: lighting::SceneSettings) -> Result<(), SceneError> {
        settings.validate().map_err(|message| SceneError::InvalidValue { component: "settings".to_owned(), message })?;
        self.touch_settings();
        self.settings = settings;
        Ok(())
    }
}

impl Scene {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn registry(&self) -> &ComponentRegistry {
        &self.registry
    }

    /// The ECS world, for systems that read component data directly.
    pub fn world(&self) -> &World {
        &self.world
    }

    /// The ECS world to change component data in place: the systems of plugins built into the
    /// program, which reach it without copies (`docs/plugins.md`). The caller says which objects'
    /// transforms it wrote ([`Scene::transforms_moved`]) and whether anything else changed
    /// ([`Scene::note_changed`]); it does not add or remove objects or components.
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// Records that the transforms of `ids` were written in place, through [`Scene::world_mut`].
    pub fn transforms_moved(&mut self, ids: impl IntoIterator<Item = StableId>) {
        for id in ids {
            self.touch(id);
            self.transform_written(id);
        }
    }

    /// Records that components other than transforms were changed in place, through
    /// [`Scene::world_mut`].
    pub fn note_changed(&mut self) {
        self.structure += 1;
        self.changed_everything();
    }

    /// A number that changes whenever anything but a transform does: an object comes or goes, is
    /// renamed or moved in the hierarchy, or a component is added, removed or changed. Equal numbers
    /// mean the same scene with the same structure.
    pub fn structure(&self) -> u64 {
        self.structure
    }

    /// Where the log of transform writes stands now; give it to [`Scene::transforms_written_since`]
    /// later to learn what moved in between.
    pub fn transform_mark(&self) -> u64 {
        self.transform_log_start + self.transform_log.len() as u64
    }

    /// The objects whose transforms were written since `mark`, in the order written (an object once
    /// per write); `None` when the log no longer reaches back that far, so the caller looks at every
    /// object.
    pub fn transforms_written_since(&self, mark: u64) -> Option<&[StableId]> {
        let from = usize::try_from(mark.checked_sub(self.transform_log_start)?).ok()?;
        self.transform_log.get(from..)
    }

    fn transform_written(&mut self, id: StableId) {
        // Past twice the objects (and a margin), looking at every object is cheaper than the log: it
        // starts again, and marks from before say so.
        if self.transform_log.len() >= 2 * self.entities.len() + 1024 {
            self.transform_log_start += self.transform_log.len() as u64;
            self.transform_log.clear();
        }
        self.transform_log.push(id);
    }

    /// Where the log of object changes stands now; give it to [`Scene::changed_since`] later to
    /// learn which objects changed in between.
    pub fn change_mark(&self) -> ChangeMark {
        ChangeMark { scene: self.origin, at: self.change_log_start + self.change_log.len() as u64 }
    }

    /// The objects whose names, components other than transforms, or places in the hierarchy
    /// changed since `mark`, in the order changed (an object once per change; deleted objects are
    /// not listed, nor is what changed under an object that moved in the hierarchy). `None` when
    /// the mark is another scene's, the log no longer reaches back that far, or something changed
    /// in place without saying which objects ([`Scene::note_changed`]), so the caller looks at
    /// every object. With [`Scene::order`], what was kept about the objects then can be brought up
    /// to date by looking at these alone.
    pub fn changed_since(&self, mark: ChangeMark) -> Option<&[StableId]> {
        if mark.scene != self.origin {
            return None;
        }
        let from = usize::try_from(mark.at.checked_sub(self.change_log_start)?).ok()?;
        self.change_log.get(from..)
    }

    /// A number that changes whenever objects come, go or change places in the hierarchy: while it
    /// stays the same, the scene has the same objects in the same order.
    pub fn order(&self) -> u64 {
        self.order
    }

    fn changed(&mut self, id: StableId) {
        // As for the transform log: past twice the objects, looking at every object is cheaper.
        if self.change_log.len() >= 2 * self.entities.len() + 1024 {
            self.change_log_start += self.change_log.len() as u64;
            self.change_log.clear();
        }
        self.change_log.push(id);
    }

    /// Starts the change log again so that no mark from before reaches back: something changed
    /// without saying which objects.
    pub(crate) fn changed_everything(&mut self) {
        self.change_log_start += self.change_log.len() as u64 + 1;
        self.change_log.clear();
        self.order += 1;
    }

    /// Every object's id, parents before children in hierarchy order: the order of
    /// [`Scene::world_matrices`], without working out the matrices.
    pub fn ids_in_order(&self) -> Vec<StableId> {
        let mut out = Vec::with_capacity(self.entities.len());
        let mut stack: Vec<StableId> = self.children(None).iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            out.push(id);
            stack.extend(self.children(Some(id)).iter().rev());
        }
        out
    }

    pub fn object_count(&self) -> usize {
        self.entities.len()
    }

    pub fn contains(&self, id: StableId) -> bool {
        self.entities.contains_key(&id)
    }

    /// Children of `parent` in order; `None` lists the root objects.
    pub fn children(&self, parent: Option<StableId>) -> &[StableId] {
        self.children.get(&parent).map_or(&[], Vec::as_slice)
    }

    /// Parent of `id`, or `None` for a root object or an unknown id.
    pub fn parent(&self, id: StableId) -> Option<StableId> {
        self.parents.get(&id).copied().flatten()
    }

    pub fn name(&self, id: StableId) -> Option<&str> {
        let entity = *self.entities.get(&id)?;
        self.world.get::<Name>(entity).map(|n| n.0.as_str())
    }

    /// Whether any object has a `T`: a system that looks through the objects for those with one can
    /// stop at once when none has, without walking the scene.
    pub fn any_has<T: bayleaf_ecs::Component>(&self) -> bool {
        self.world.query::<T>().next().is_some()
    }

    /// Typed read access to one component of an object.
    pub fn get<T: bayleaf_ecs::Component>(&self, id: StableId) -> Option<&T> {
        let entity = *self.entities.get(&id)?;
        self.world.get::<T>(entity)
    }

    /// Typed write of one component, checked like a value from a file or command.
    pub fn set<T: components::SceneComponent>(&mut self, id: StableId, value: T) -> Result<(), SceneError> {
        value.validate().map_err(|message| SceneError::InvalidValue { component: T::NAME.to_owned(), message })?;
        let transform = T::NAME == <Transform as components::SceneComponent>::NAME;
        if !transform {
            self.structure += 1;
        }
        let entity = self.entity(id)?;
        if !transform {
            self.changed(id);
        }
        self.touch(id);
        self.world.insert(entity, value).map_err(|e| SceneError::Internal(e.to_string()))?;
        if T::NAME == <Transform as components::SceneComponent>::NAME {
            self.transform_written(id);
        }
        Ok(())
    }

    /// Where `id` is kept, to set its transform again and again without looking it up
    /// ([`Scene::set_transform`]). It stays valid while the object is in the scene.
    pub fn key(&self, id: StableId) -> Option<ObjectKey> {
        self.entities.get(&id).map(|entity| ObjectKey { id, entity: *entity })
    }

    /// Sets an object's transform as [`Scene::set`] does, the fast way for many in a row (play mode
    /// writes back what scripts moved). False when the object is no longer in the scene or the
    /// transform is not finite.
    pub fn set_transform(&mut self, key: ObjectKey, value: Transform) -> bool {
        if components::SceneComponent::validate(&value).is_err() {
            return false;
        }
        let ObjectKey { id, entity } = key;
        self.touch(id);
        if let Some(slot) = self.world.get_mut::<Transform>(entity) {
            *slot = value;
        } else if self.world.insert(entity, value).is_err() {
            return false;
        }
        self.transform_written(id);
        true
    }

    /// Local-to-world matrix of every object, parents before children in hierarchy order.
    pub fn world_matrices(&self) -> Vec<(StableId, DMat4)> {
        let mut out = Vec::with_capacity(self.entities.len());
        let mut stack: Vec<(StableId, DMat4)> = self.children(None).iter().rev().map(|id| (*id, DMat4::IDENTITY)).collect();
        while let Some((id, parent_matrix)) = stack.pop() {
            let local = self.get::<Transform>(id).map_or(DMat4::IDENTITY, Transform::matrix);
            let world = parent_matrix * local;
            out.push((id, world));
            stack.extend(self.children(Some(id)).iter().rev().map(|child| (*child, world)));
        }
        out
    }

    /// Local-to-world matrix of one object.
    pub fn world_matrix(&self, id: StableId) -> Option<DMat4> {
        if !self.contains(id) {
            return None;
        }
        let mut matrix = DMat4::IDENTITY;
        let mut current = Some(id);
        while let Some(object) = current {
            matrix = self.get::<Transform>(object).map_or(DMat4::IDENTITY, Transform::matrix) * matrix;
            current = self.parent(object);
        }
        Some(matrix)
    }

    /// Creates an object with default components, appended to `parent`'s children.
    pub fn create_object(&mut self, parent: Option<StableId>, name: &str) -> Result<StableId, SceneError> {
        let id = StableId::random().map_err(|e| SceneError::Internal(e.to_string()))?;
        self.create_object_as(id, parent, name)?;
        Ok(id)
    }

    /// Creates an object with default components and the id `id`, appended to `parent`'s
    /// children; refused when the scene has an object with that id already.
    pub fn create_object_as(&mut self, id: StableId, parent: Option<StableId>, name: &str) -> Result<StableId, SceneError> {
        if self.contains(id) {
            return Err(SceneError::Internal(format!("the scene has an object {id} already")));
        }
        let entity = self.insert_object(id, parent)?;
        for kind in self.registry.kinds().iter().filter(|k| !k.removable) {
            self.structure += 1;
            kind.add_default(&mut self.world, entity).map_err(SceneError::Internal)?;
        }
        self.world.insert(entity, Name(name.to_owned())).map_err(|e| SceneError::Internal(e.to_string()))?;
        Ok(id)
    }

    /// Deletes `id` and all its descendants. Returns how many objects were deleted.
    pub fn delete_object(&mut self, id: StableId) -> Result<usize, SceneError> {
        if !self.contains(id) {
            return Err(SceneError::UnknownObject(id));
        }
        self.touch_tree(id);
        let parent = self.parent(id);
        self.structure += 1;
        self.order += 1;
        if let Some(siblings) = self.children.get_mut(&parent) {
            siblings.retain(|c| *c != id);
        }
        let subtree = self.subtree(id);
        for object in &subtree {
            if let Some(entity) = self.entities.remove(object) {
                self.world.despawn(entity).map_err(|e| SceneError::Internal(e.to_string()))?;
            }
            self.parents.remove(object);
            self.children.remove(&Some(*object));
        }
        Ok(subtree.len())
    }

    /// Moves `id` under `new_parent` at `index` among its new siblings (appended when `None` or too large).
    pub fn reparent(&mut self, id: StableId, new_parent: Option<StableId>, index: Option<usize>) -> Result<(), SceneError> {
        if !self.contains(id) {
            return Err(SceneError::UnknownObject(id));
        }
        if let Some(parent) = new_parent {
            if !self.contains(parent) {
                return Err(SceneError::UnknownObject(parent));
            }
            if self.subtree(id).contains(&parent) {
                return Err(SceneError::Cycle);
            }
        }
        self.touch(id);
        self.structure += 1;
        self.order += 1;
        self.changed(id);
        let old_parent = self.parent(id);
        if let Some(siblings) = self.children.get_mut(&old_parent) {
            siblings.retain(|c| *c != id);
        }
        let siblings = self.children.entry(new_parent).or_default();
        let at = index.unwrap_or(siblings.len()).min(siblings.len());
        siblings.insert(at, id);
        self.parents.insert(id, new_parent);
        Ok(())
    }

    /// Like [`Self::reparent`], but rewrites the object's transform so it stays where it is in
    /// the world. Under a parent with rotation and uneven scale the result is the closest
    /// position, rotation and scale; a shear cannot be represented. Under a parent with zero
    /// scale the transform is left as it was.
    pub fn reparent_keeping_world(&mut self, id: StableId, new_parent: Option<StableId>, index: Option<usize>) -> Result<(), SceneError> {
        let world = self.world_matrix(id).ok_or(SceneError::UnknownObject(id))?;
        self.reparent(id, new_parent, index)?;
        let parent_world = new_parent.and_then(|p| self.world_matrix(p)).unwrap_or(DMat4::IDENTITY);
        if parent_world.determinant().abs() < 1e-12 {
            return Ok(());
        }
        // Round away float noise such as 0.49999997 or -0.0 left by the matrix maths.
        let mut transform = Transform::from_matrix(parent_world.inverse() * world);
        transform.position = transform.position.map(|v| (v * 1e6).round() / 1e6 + 0.0);
        transform.rotation = transform.rotation.map(|v| (v * 1e4).round() / 1e4 + 0.0);
        transform.scale = transform.scale.map(|v| (v * 1e4).round() / 1e4 + 0.0);
        let entity = self.entity(id)?;
        if transform.is_finite() {
            self.world.insert(entity, transform).map_err(|e| SceneError::Internal(e.to_string()))?;
            self.transform_written(id);
        }
        Ok(())
    }

    /// The components `id` carries, as `(name, label)` in inspector order, without reading their values.
    pub fn component_kinds(&self, id: StableId) -> Vec<(&'static str, &'static str)> {
        let Ok(entity) = self.entity(id) else { return Vec::new() };
        let mut kinds: Vec<(&'static str, &'static str)> =
            self.registry.kinds().iter().filter(|k| k.has(&self.world, entity)).map(|k| (k.name, k.label)).collect();
        // A plugin's component kept as written is named by its key until the plugin says more.
        kinds.extend(self.plugin_components(entity).map(|kept| kept.0.keys().map(|key| (intern(key), intern(key))).collect::<Vec<_>>()).unwrap_or_default());
        kinds
    }

    /// Components of `id` as `(name, value)` in inspector order.
    pub fn components(&self, id: StableId) -> Result<Vec<(&'static str, Value)>, SceneError> {
        let entity = self.entity(id)?;
        let mut values: Vec<(&'static str, Value)> = self.registry.kinds().iter().filter_map(|k| k.get(&self.world, entity).map(|v| (k.name, v))).collect();
        if let Some(kept) = self.plugin_components(entity) {
            values.extend(kept.0.iter().map(|(key, value)| (intern(key), value.clone())));
        }
        Ok(values)
    }

    pub fn component(&self, id: StableId, component: &str) -> Result<Value, SceneError> {
        let entity = self.entity(id)?;
        let missing = || SceneError::MissingComponent { object: id, component: component.to_owned() };
        match self.registry.find(component) {
            Some(kind) => kind.get(&self.world, entity).ok_or_else(missing),
            None if is_plugin_key(component) => self.plugin_components(entity).and_then(|kept| kept.0.get(component)).cloned().ok_or_else(missing),
            None => Err(SceneError::UnknownComponent(component.to_owned())),
        }
    }

    /// Whether `id` has the component `component`, the engine's or a plugin's.
    pub fn has_component(&self, id: StableId, component: &str) -> bool {
        self.component(id, component).is_ok()
    }

    /// Adds a plugin's component that no registered type stands for, with `value`, kept as
    /// written (the engine checks it against the plugin's description first).
    pub fn add_plugin_component(&mut self, id: StableId, key: &str, value: Value) -> Result<(), SceneError> {
        if self.registry.find(key).is_some() || !is_plugin_key(key) {
            return Err(SceneError::UnknownComponent(key.to_owned()));
        }
        if self.has_component(id, key) {
            return Err(SceneError::DuplicateComponent { object: id, component: key.to_owned() });
        }
        self.write_component(id, key, value)
    }

    fn plugin_components(&self, entity: Entity) -> Option<&PluginComponents> {
        self.world.get::<PluginComponents>(entity).filter(|kept| !kept.0.is_empty())
    }

    /// Replaces the value of a component the object already has.
    pub fn set_component(&mut self, id: StableId, component: &str, value: Value) -> Result<(), SceneError> {
        self.component(id, component)?;
        self.write_component(id, component, value)
    }

    /// Adds a component with its default value.
    pub fn add_component(&mut self, id: StableId, component: &str) -> Result<(), SceneError> {
        let entity = self.entity(id)?;
        let kind = *self.registry.find(component).ok_or_else(|| SceneError::UnknownComponent(component.to_owned()))?;
        if kind.get(&self.world, entity).is_some() {
            return Err(SceneError::DuplicateComponent { object: id, component: component.to_owned() });
        }
        self.touch(id);
        self.structure += 1;
        self.changed(id);
        kind.add_default(&mut self.world, entity).map_err(SceneError::Internal)
    }

    pub fn remove_component(&mut self, id: StableId, component: &str) -> Result<(), SceneError> {
        let entity = self.entity(id)?;
        if self.registry.find(component).is_none() && is_plugin_key(component) {
            if !self.has_component(id, component) {
                return Err(SceneError::MissingComponent { object: id, component: component.to_owned() });
            }
            self.touch(id);
            self.structure += 1;
            self.changed(id);
            if let Some(kept) = self.world.get_mut::<PluginComponents>(entity) {
                kept.0.remove(component);
            }
            return Ok(());
        }
        let kind = *self.registry.find(component).ok_or_else(|| SceneError::UnknownComponent(component.to_owned()))?;
        if !kind.removable {
            return Err(SceneError::NotRemovable(component.to_owned()));
        }
        self.touch(id);
        self.structure += 1;
        self.changed(id);
        if kind.remove(&mut self.world, entity) { Ok(()) } else { Err(SceneError::MissingComponent { object: id, component: component.to_owned() }) }
    }

    /// The scene as plain data, objects in depth-first hierarchy order.
    pub fn to_doc(&self) -> SceneDoc {
        let mut objects = Vec::with_capacity(self.entities.len());
        let mut stack: Vec<StableId> = self.children(None).iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let components: BTreeMap<String, Value> = self.components(id).unwrap_or_default().into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
            objects.push(ObjectDoc { id, parent: self.parent(id), components });
            stack.extend(self.children(Some(id)).iter().rev());
        }
        SceneDoc { format: doc::FORMAT.to_owned(), version: doc::VERSION, settings: self.settings.clone(), objects }
    }

    /// Builds a scene from plain data. Parents must come before their children.
    pub fn from_doc(scene_doc: &SceneDoc) -> Result<Self, SceneError> {
        if scene_doc.format != doc::FORMAT {
            return Err(SceneError::Format(format!("not a Bayleaf scene (format \"{}\")", scene_doc.format)));
        }
        if !(1..=doc::VERSION).contains(&scene_doc.version) {
            return Err(SceneError::Format(format!("unsupported version {}", scene_doc.version)));
        }
        let migrated;
        let scene_doc = if scene_doc.version < doc::VERSION {
            let mut older = if scene_doc.version == 1 { migrate_v1(scene_doc) } else { scene_doc.clone() };
            migrate_objects(scene_doc.version, &mut older.objects);
            older.version = doc::VERSION;
            migrated = older;
            &migrated
        } else {
            scene_doc
        };
        let mut scene = Self::new();
        scene.set_settings(scene_doc.settings.clone())?;
        for object in &scene_doc.objects {
            if scene.contains(object.id) {
                return Err(SceneError::Format(format!("object {} appears twice", object.id)));
            }
            if let Some(parent) = object.parent
                && !scene.contains(parent)
            {
                return Err(SceneError::Format(format!("object {} is listed before its parent {parent}", object.id)));
            }
            let entity = scene.insert_object(object.id, object.parent)?;
            for (name, value) in &object.components {
                scene.write_component(object.id, name, value.clone())?;
            }
            for kind in scene.registry.kinds().iter().filter(|k| !k.removable) {
                if kind.get(&scene.world, entity).is_none() {
                    kind.add_default(&mut scene.world, entity).map_err(SceneError::Internal)?;
                }
            }
        }
        Ok(scene)
    }

    /// `roots` and all their descendants as plain data, parents first, for copying. The roots are
    /// listed without a parent; a root inside another root is copied once, with that root.
    pub fn export(&self, roots: &[StableId]) -> Result<Vec<ObjectDoc>, SceneError> {
        let mut objects = Vec::new();
        for &root in roots {
            if !self.contains(root) {
                return Err(SceneError::UnknownObject(root));
            }
            if roots.iter().any(|&other| other != root && self.is_inside(root, other)) || objects.iter().any(|o: &ObjectDoc| o.id == root) {
                continue;
            }
            let mut stack = vec![root];
            while let Some(id) = stack.pop() {
                let components: BTreeMap<String, Value> = self.components(id)?.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
                objects.push(ObjectDoc { id, parent: if id == root { None } else { self.parent(id) }, components });
                stack.extend(self.children(Some(id)).iter().rev());
            }
        }
        Ok(objects)
    }

    /// Adds copies of `objects` (as [`Scene::export`] gives them) with new ids. Objects without a
    /// parent go under `parent`, starting at `index` among its children (appended when `None`).
    /// Returns the new ids of those top objects. Components are checked as when loading a file.
    pub fn import(&mut self, objects: &[ObjectDoc], parent: Option<StableId>, index: Option<usize>) -> Result<Vec<StableId>, SceneError> {
        self.import_as(objects, parent, index, &[])
    }

    /// [`Scene::import`], the objects taking the ids in `ids` in their order (a save game placing
    /// again what it kept); an object past the list, or whose id is in the scene, takes a new one.
    pub fn import_as(&mut self, objects: &[ObjectDoc], parent: Option<StableId>, index: Option<usize>, ids: &[StableId]) -> Result<Vec<StableId>, SceneError> {
        if let Some(parent) = parent
            && !self.contains(parent)
        {
            return Err(SceneError::UnknownObject(parent));
        }
        if objects.len() > MAX_IMPORT {
            return Err(SceneError::Format(format!("at most {MAX_IMPORT} objects can be pasted at once")));
        }
        let mut new_ids: HashMap<StableId, StableId> = HashMap::new();
        let mut tops = Vec::new();
        for (at, object) in objects.iter().enumerate() {
            if new_ids.contains_key(&object.id) {
                return Err(SceneError::Format(format!("object {} appears twice", object.id)));
            }
            let new_parent = match object.parent {
                None => parent,
                Some(old) => Some(*new_ids.get(&old).ok_or_else(|| SceneError::Format(format!("object {} is listed before its parent {old}", object.id)))?),
            };
            let id = match ids.get(at).filter(|id| !self.contains(**id)) {
                Some(id) => *id,
                None => StableId::random().map_err(|e| SceneError::Internal(e.to_string()))?,
            };
            let entity = self.insert_object(id, new_parent)?;
            for (name, value) in &object.components {
                self.write_component(id, name, value.clone())?;
            }
            for kind in self.registry.kinds().iter().filter(|k| !k.removable) {
                if kind.get(&self.world, entity).is_none() {
                    kind.add_default(&mut self.world, entity).map_err(SceneError::Internal)?;
                }
            }
            new_ids.insert(object.id, id);
            if object.parent.is_none() {
                tops.push(id);
            }
        }
        if let Some(index) = index {
            for (offset, id) in tops.iter().enumerate() {
                self.reparent(*id, parent, Some(index + offset))?;
            }
        }
        Ok(tops)
    }

    /// True when `id` lies somewhere below `ancestor`.
    pub fn is_inside(&self, id: StableId, ancestor: StableId) -> bool {
        let mut current = self.parent(id);
        while let Some(parent) = current {
            if parent == ancestor {
                return true;
            }
            current = self.parent(parent);
        }
        false
    }

    pub fn load(path: &Path) -> Result<Self, SceneError> {
        let text = bayleaf_core::files::read_to_string(path).map_err(|e| SceneError::Io(format!("cannot read {}: {e}", path.display())))?;
        Self::from_text(&text)
    }

    /// Reads a scene file's text. A file with conflicts a merge left is refused: they are mended
    /// first ([`merge`]).
    pub fn from_text(text: &str) -> Result<Self, SceneError> {
        let file = doc::read_text(text).map_err(SceneError::Format)?;
        if !file.conflicts.is_empty() {
            return Err(SceneError::Format(merge::still_conflicted(file.conflicts.len())));
        }
        let scene_doc: SceneDoc = serde_json::from_value(file.value).map_err(|e| SceneError::Format(e.to_string()))?;
        Self::from_doc(&scene_doc)
    }

    /// The scene as its file holds it ([`doc::file_text`]).
    pub fn to_text(&self) -> String {
        self.to_doc().to_text()
    }

    /// Writes the scene to `path` through a temporary file, so a failed write keeps the old file.
    pub fn save(&self, path: &Path) -> Result<(), SceneError> {
        let text = self.to_text();
        let tmp = path.with_extension("bscene.tmp");
        std::fs::write(&tmp, text).map_err(|e| SceneError::Io(format!("cannot write {}: {e}", tmp.display())))?;
        std::fs::rename(&tmp, path).map_err(|e| SceneError::Io(format!("cannot replace {}: {e}", path.display())))
    }

    fn entity(&self, id: StableId) -> Result<Entity, SceneError> {
        self.entities.get(&id).copied().ok_or(SceneError::UnknownObject(id))
    }

    fn insert_object(&mut self, id: StableId, parent: Option<StableId>) -> Result<Entity, SceneError> {
        if let Some(parent) = parent
            && !self.contains(parent)
        {
            return Err(SceneError::UnknownObject(parent));
        }
        self.touch(id);
        self.structure += 1;
        self.order += 1;
        self.changed(id);
        let entity = self.world.spawn().map_err(|e| SceneError::Internal(e.to_string()))?;
        self.world.insert(entity, id).map_err(|e| SceneError::Internal(e.to_string()))?;
        self.entities.insert(id, entity);
        self.parents.insert(id, parent);
        self.children.entry(parent).or_default().push(id);
        Ok(entity)
    }

    fn write_component(&mut self, id: StableId, component: &str, value: Value) -> Result<(), SceneError> {
        let entity = self.entity(id)?;
        if self.registry.find(component).is_none() && is_plugin_key(component) {
            // A plugin's component no registered type stands for: kept as written.
            self.touch(id);
            self.structure += 1;
            self.changed(id);
            let mut kept = self.world.get::<PluginComponents>(entity).cloned().unwrap_or_default();
            kept.0.insert(component.to_owned(), value);
            return self.world.insert(entity, kept).map_err(|e| SceneError::Internal(e.to_string()));
        }
        let kind = *self.registry.find(component).ok_or_else(|| SceneError::UnknownComponent(component.to_owned()))?;
        self.touch(id);
        if kind.name != <Transform as components::SceneComponent>::NAME {
            self.structure += 1;
            self.changed(id);
        }
        kind.set(&mut self.world, entity, value).map_err(|message| SceneError::InvalidValue { component: component.to_owned(), message })?;
        if kind.name == <Transform as components::SceneComponent>::NAME {
            self.transform_written(id);
        }
        Ok(())
    }

    /// `id` and all its descendants.
    fn subtree(&self, id: StableId) -> HashSet<StableId> {
        let mut found = HashSet::new();
        let mut stack = vec![id];
        while let Some(next) = stack.pop() {
            if found.insert(next) {
                stack.extend(self.children(Some(next)));
            }
        }
        found
    }
}

/// Brings the components of objects written in scene format `version` (a scene's or a prefab's)
/// up to this one's, where their fields changed rather than only grew: before version 54 a Mesh
/// and a Scatter layer drew a built-in `shape` unless they named a model; now the shape's file in
/// the project's `shapes` folder is their model (a cube's when no shape was given). A shape name
/// that is not one is left for reading to refuse.
pub fn migrate_objects(version: u32, objects: &mut [ObjectDoc]) {
    if version >= 54 {
        return;
    }
    // The model a mesh or layer gets from its old shape, which goes; `None` keeps a shape that
    // names none.
    fn shape_to_model(fields: &mut serde_json::Map<String, Value>) {
        let shape = match fields.get("shape") {
            None => Some(components::Shape::Cube),
            Some(Value::String(name)) => components::Shape::named(name),
            Some(_) => None,
        };
        let Some(shape) = shape else { return };
        fields.remove("shape");
        if fields.get("model").and_then(Value::as_str).is_none_or(str::is_empty) {
            fields.insert("model".to_owned(), Value::String(shape.model()));
        }
    }
    for object in objects {
        if let Some(Value::Object(mesh)) = object.components.get_mut("mesh") {
            shape_to_model(mesh);
        }
        if let Some(Value::Array(layers)) = object.components.get_mut("scatter").and_then(|s| s.get_mut("layers")) {
            for layer in layers.iter_mut().filter_map(Value::as_object_mut) {
                shape_to_model(layer);
            }
        }
    }
}

/// Version 1 had one `script` component per object; version 2 has a `scripts` list.
fn migrate_v1(old: &SceneDoc) -> SceneDoc {
    let mut new = old.clone();
    new.version = doc::VERSION;
    for object in &mut new.objects {
        if let Some(script) = object.components.remove("script") {
            object.components.insert("scripts".to_owned(), Value::Array(vec![script]));
        }
    }
    new
}

#[cfg(test)]
mod tests;
