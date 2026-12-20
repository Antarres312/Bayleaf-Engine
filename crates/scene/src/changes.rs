//! What edits changed in a scene, kept so they can be taken back: for each object an edit touched,
//! how it was before (or that it was not there yet), and the scene's settings if they changed.
//!
//! A scene records while [`Scene::record_changes`] is on. Each object is recorded the first time an
//! edit touches it, before the edit, so what is kept follows the edit and not the scene's size.
//! Its place among its parent's children is the place it had when recording began: objects the
//! recording has not touched keep their order among themselves whatever the edits do around them,
//! so putting the touched ones back at those places gives back the exact order.

use std::collections::BTreeMap;

use bayleaf_core::StableId;
use bayleaf_core::hash::{IdMap, IdSet};
use serde_json::Value;

use crate::lighting::SceneSettings;
use crate::{Scene, SceneError};

/// Bytes counted for each object a recording holds, besides its components.
const OBJECT_COST: usize = 96;

/// How the objects and settings that edits touched were before them (see the module).
#[derive(Clone, Debug, Default)]
pub struct Changes {
    /// Each touched object, in the order first touched: `None` when it was not in the scene.
    objects: Vec<(StableId, Option<Before>)>,
    /// Where each touched object is in `objects`.
    index: IdMap<StableId, usize>,
    /// The places the touched objects had among each parent's children, in order.
    places: IdMap<Option<StableId>, Vec<usize>>,
    /// The settings as they were, when they changed.
    settings: Option<Box<SceneSettings>>,
    /// Bytes the components and settings take.
    bytes: usize,
}

/// One object as it was.
#[derive(Clone, Debug, PartialEq)]
struct Before {
    parent: Option<StableId>,
    /// Its place among its parent's children.
    at: usize,
    /// Its components by name, as compact JSON.
    components: Vec<u8>,
}

impl Changes {
    /// Nothing was touched.
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty() && self.settings.is_none()
    }

    /// How many objects were touched.
    pub fn objects(&self) -> usize {
        self.objects.len()
    }

    /// About how many bytes of memory these changes keep.
    pub fn bytes(&self) -> usize {
        self.bytes + self.objects.len() * OBJECT_COST
    }

    /// Whether every object and setting these changes touched, `other` touched too. Then `other`
    /// alone takes the scene back past both, so these need not be kept.
    pub fn within(&self, other: &Self) -> bool {
        (self.settings.is_none() || other.settings.is_some()) && self.objects.iter().all(|(id, _)| other.index.contains_key(id))
    }

    /// Changes the settings as they were with `change` (a pack renamed everywhere).
    pub fn change_settings(&mut self, change: &mut dyn FnMut(&mut SceneSettings)) {
        if let Some(settings) = self.settings.as_deref_mut() {
            change(settings);
        }
    }

    fn touched(&self, id: StableId) -> bool {
        self.index.contains_key(&id)
    }

    fn push(&mut self, id: StableId, before: Option<Before>) {
        if let Some(before) = &before {
            self.bytes += before.components.len();
            let places = self.places.entry(before.parent).or_default();
            let at = places.partition_point(|p| *p < before.at);
            places.insert(at, before.at);
        }
        self.index.insert(id, self.objects.len());
        self.objects.push((id, before));
    }
}

/// Walks a parent's children in order, giving each one the recording has not touched the place it
/// had when recording began: its place among the untouched ones, moved past each touched object
/// that stood at or before it.
struct Places<'a> {
    /// Places the touched objects had among these children, in order.
    taken: &'a [usize],
    untouched: usize,
    passed: usize,
}

impl<'a> Places<'a> {
    fn new(changes: &'a Changes, parent: Option<StableId>) -> Self {
        Self { taken: changes.places.get(&parent).map_or(&[], Vec::as_slice), untouched: 0, passed: 0 }
    }

    /// The place of the next untouched child.
    fn next(&mut self) -> usize {
        while self.taken.get(self.passed).is_some_and(|p| *p <= self.untouched + self.passed) {
            self.passed += 1;
        }
        let at = self.untouched + self.passed;
        self.untouched += 1;
        at
    }
}

impl Scene {
    /// Starts recording what edits change ([`Changes`]); recording that is on goes on.
    pub fn record_changes(&mut self) {
        if self.changes.is_none() {
            self.changes = Some(Changes::default());
        }
    }

    /// Stops recording and returns what was recorded, `None` when nothing was recording.
    pub fn take_changes(&mut self) -> Option<Changes> {
        self.changes.take()
    }

    /// Changes the settings the running recording holds as they were, with `change`.
    pub fn change_recorded_settings(&mut self, change: &mut dyn FnMut(&mut SceneSettings)) {
        if let Some(changes) = self.changes.as_mut() {
            changes.change_settings(change);
        }
    }

    /// Records `id` as it is, before an edit touches it, unless it was recorded already.
    pub(crate) fn touch(&mut self, id: StableId) {
        let Some(changes) = self.changes.as_ref() else { return };
        if changes.touched(id) {
            return;
        }
        let before = self.contains(id).then(|| {
            let parent = self.parent(id);
            let mut places = Places::new(changes, parent);
            let mut at = 0;
            for child in self.children(parent) {
                if *child == id {
                    at = places.next();
                    break;
                }
                if !changes.touched(*child) {
                    places.next();
                }
            }
            Before { parent, at, components: self.components_json(id) }
        });
        if let Some(changes) = self.changes.as_mut() {
            changes.push(id, before);
        }
    }

    /// Records `id` and everything under it, before they are deleted.
    pub(crate) fn touch_tree(&mut self, id: StableId) {
        if self.changes.is_none() {
            return;
        }
        self.touch(id);
        let mut parents = vec![id];
        while let Some(parent) = parents.pop() {
            let Some(changes) = self.changes.as_ref() else { return };
            let mut places = Places::new(changes, Some(parent));
            let mut found = Vec::new();
            for child in self.children(Some(parent)) {
                if !changes.touched(*child) {
                    found.push((*child, places.next()));
                }
            }
            for (child, at) in found {
                let before = Before { parent: Some(parent), at, components: self.components_json(child) };
                if let Some(changes) = self.changes.as_mut() {
                    changes.push(child, Some(before));
                }
            }
            parents.extend(self.children(Some(parent)));
        }
    }

    /// Records the settings as they are, before an edit changes them.
    pub(crate) fn touch_settings(&mut self) {
        let settings = &self.settings;
        if let Some(changes) = self.changes.as_mut()
            && changes.settings.is_none()
        {
            changes.bytes += serde_json::to_vec(settings).map_or(0, |b| b.len());
            changes.settings = Some(Box::new(settings.clone()));
        }
    }

    fn components_json(&self, id: StableId) -> Vec<u8> {
        let components: BTreeMap<&str, Value> = self.components(id).unwrap_or_default().into_iter().collect();
        serde_json::to_vec(&components).unwrap_or_default()
    }

    /// The objects `changes` touched as they are now, each at its place among its parent's children.
    fn now(&self, changes: &Changes) -> Vec<Option<Before>> {
        let mut places: IdMap<Option<StableId>, IdMap<StableId, usize>> = IdMap::default();
        changes
            .objects
            .iter()
            .map(|(id, _)| {
                self.contains(*id).then(|| {
                    let parent = self.parent(*id);
                    let at = places
                        .entry(parent)
                        .or_insert_with(|| self.children(parent).iter().enumerate().map(|(at, child)| (*child, at)).collect())
                        .get(id)
                        .copied()
                        .unwrap_or(0);
                    Before { parent, at, components: self.components_json(*id) }
                })
            })
            .collect()
    }

    /// Whether the scene is as it was before `changes`: the edits since came to nothing.
    pub fn unchanged_since(&self, changes: &Changes) -> bool {
        changes.settings.as_deref().is_none_or(|before| *before == self.settings)
            && self.now(changes).iter().zip(&changes.objects).all(|(now, (_, before))| now == before)
    }

    /// Puts the objects and settings `changes` touched back as they were, and returns the changes
    /// that would do the edits again. Nothing is recorded. A scene that no longer fits them (an
    /// object they put back would hang under one that is gone, or lose its own children) is left
    /// as it is and the error says so.
    pub fn undo_changes(&mut self, changes: &Changes) -> Result<Changes, SceneError> {
        self.check_fits(changes)?;
        let now = self.now(changes);
        let mut redo = Changes::default();
        for ((id, _), now) in changes.objects.iter().zip(now) {
            redo.push(*id, now);
        }
        if changes.settings.is_some() {
            redo.bytes += serde_json::to_vec(&self.settings).map_or(0, |b| b.len());
            redo.settings = Some(Box::new(self.settings.clone()));
        }
        // Out of their parents' children first, so the rest keep their order.
        let touched: IdSet<StableId> = changes.objects.iter().map(|(id, _)| *id).collect();
        let parents: IdSet<Option<StableId>> = changes.objects.iter().filter(|(id, _)| self.contains(*id)).map(|(id, _)| self.parent(*id)).collect();
        for parent in parents {
            if let Some(children) = self.children.get_mut(&parent) {
                children.retain(|child| !touched.contains(child));
            }
        }
        for (id, before) in &changes.objects {
            match before {
                None => {
                    if let Some(entity) = self.entities.remove(id) {
                        self.world.despawn(entity).map_err(|e| SceneError::Internal(e.to_string()))?;
                    }
                    self.parents.remove(id);
                    self.children.remove(&Some(*id));
                }
                Some(before) => {
                    let entity = match self.entities.get(id) {
                        Some(entity) => *entity,
                        None => {
                            let entity = self.world.spawn().map_err(|e| SceneError::Internal(e.to_string()))?;
                            self.world.insert(entity, *id).map_err(|e| SceneError::Internal(e.to_string()))?;
                            self.entities.insert(*id, entity);
                            entity
                        }
                    };
                    let mut components: BTreeMap<String, Value> =
                        serde_json::from_slice(&before.components).map_err(|e| SceneError::Internal(format!("an undo step cannot be read: {e}")))?;
                    for kind in self.registry.kinds() {
                        match components.remove(kind.name) {
                            Some(value) => kind
                                .set(&mut self.world, entity, value)
                                .map_err(|message| SceneError::InvalidValue { component: kind.name.to_owned(), message })?,
                            None => {
                                kind.remove(&mut self.world, entity);
                            }
                        }
                    }
                    // What is left are plugins' components kept as written.
                    components.retain(|key, _| crate::registry::is_plugin_key(key));
                    let kept = crate::registry::PluginComponents(components);
                    self.world.insert(entity, kept).map_err(|e| SceneError::Internal(e.to_string()))?;
                    self.parents.insert(*id, before.parent);
                    self.transform_written(*id);
                }
            }
        }
        // Back in their places, the first places first, so each lands where it stood.
        let mut placed: Vec<(Option<StableId>, usize, StableId)> =
            changes.objects.iter().filter_map(|(id, before)| before.as_ref().map(|b| (b.parent, b.at, *id))).collect();
        placed.sort_by_key(|(_, at, _)| *at);
        for (parent, at, id) in placed {
            let children = self.children.entry(parent).or_default();
            children.insert(at.min(children.len()), id);
        }
        if let Some(settings) = changes.settings.as_deref() {
            self.settings = settings.clone();
        }
        self.structure += 1;
        self.changed_everything();
        // Put back as if opened again: Reflection Volumes draw it again.
        self.reflection_captures += 1;
        self.picture_refreshes += 1;
        Ok(redo)
    }

    /// Refuses `changes` when putting them back would leave an object under one that is not there,
    /// orphan an object they do not touch, or make an object its own ancestor.
    fn check_fits(&self, changes: &Changes) -> Result<(), SceneError> {
        let stale = || SceneError::Internal("this undo step no longer fits the scene".to_owned());
        // The parent `id` will have, or `None` when it will not be in the scene.
        let parent_after = |id: StableId| -> Option<Option<StableId>> {
            match changes.index.get(&id).and_then(|at| changes.objects.get(*at)) {
                Some((_, before)) => before.as_ref().map(|b| b.parent),
                None => self.contains(id).then(|| self.parent(id)),
            }
        };
        for (id, before) in &changes.objects {
            match before {
                None => {
                    if self.children(Some(*id)).iter().any(|child| !changes.touched(*child)) {
                        return Err(stale());
                    }
                }
                Some(before) => {
                    // Up the parents as they will be, never meeting the object again.
                    let mut at = before.parent;
                    let mut steps = 0;
                    while let Some(parent) = at {
                        steps += 1;
                        if parent == *id || steps > self.entities.len() + changes.objects.len() {
                            return Err(stale());
                        }
                        at = parent_after(parent).ok_or_else(stale)?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use bayleaf_core::StableId;

    use crate::Scene;
    use crate::components::{Tags, Transform};
    use crate::lighting::SceneSettings;

    /// Numbers that look random and come out the same each run.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, below: usize) -> usize {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) as usize) % below.max(1)
        }
    }

    fn json(scene: &Scene) -> String {
        serde_json::to_string(&scene.to_doc()).unwrap()
    }

    /// A tree of objects, some deep, some side by side.
    fn forest(dice: &mut Dice) -> Scene {
        let mut scene = Scene::new();
        let mut ids: Vec<StableId> = Vec::new();
        for n in 0..24 {
            let parent = if ids.is_empty() || dice.roll(3) == 0 { None } else { Some(ids[dice.roll(ids.len())]) };
            ids.push(scene.create_object(parent, &format!("Object {n}")).unwrap());
        }
        scene
    }

    fn some_object(scene: &Scene, dice: &mut Dice) -> Option<StableId> {
        let all: Vec<StableId> = scene.to_doc().objects.iter().map(|o| o.id).collect();
        (!all.is_empty()).then(|| all[dice.roll(all.len())])
    }

    /// One edit of every kind a command makes, chosen by the dice; refused ones change nothing.
    fn edit(scene: &mut Scene, dice: &mut Dice, n: usize) {
        let Some(id) = some_object(scene, dice) else {
            scene.create_object(None, "Fresh").unwrap();
            return;
        };
        let other = some_object(scene, dice);
        match dice.roll(9) {
            0 => {
                scene.create_object(if dice.roll(2) == 0 { None } else { Some(id) }, &format!("New {n}")).unwrap();
            }
            1 => {
                scene.delete_object(id).unwrap();
            }
            2 => {
                let _ = scene.reparent(id, other, Some(dice.roll(4)));
            }
            3 => {
                let _ = scene.reparent_keeping_world(id, if dice.roll(2) == 0 { None } else { other }, None);
            }
            4 => {
                scene.set(id, Transform { position: [n as f64, 1.0, 2.0], ..Transform::default() }).unwrap();
            }
            5 => {
                if scene.add_component(id, "tags").is_err() {
                    scene.remove_component(id, "tags").unwrap();
                }
                let _ = scene.set(id, Tags(vec![format!("tag {n}")]));
            }
            6 => {
                let copied = scene.export(&[id]).unwrap();
                scene.import(&copied, other, Some(dice.roll(3))).unwrap();
            }
            7 => {
                let settings = SceneSettings { packs: vec![format!("pack{n}")], ..scene.settings().clone() };
                scene.set_settings(settings).unwrap();
            }
            _ => {
                let key = scene.key(id).unwrap();
                scene.set_transform(key, Transform { scale: [2.0, 2.0, 2.0], ..Transform::default() });
            }
        }
    }

    #[test]
    fn undoing_recorded_edits_gives_back_the_exact_scene_and_redoing_them_the_edited_one() {
        for seed in 0..40 {
            let mut dice = Dice(seed);
            let mut scene = forest(&mut dice);
            let before = json(&scene);
            scene.record_changes();
            for n in 0..1 + dice.roll(30) {
                edit(&mut scene, &mut dice, n);
            }
            let changes = scene.take_changes().unwrap();
            let after = json(&scene);
            assert!(changes.objects() < scene.object_count() + 64, "seed {seed}: only what the edits touched is kept");
            let redo = scene.undo_changes(&changes).unwrap();
            assert_eq!(json(&scene), before, "seed {seed}: undo");
            let undo = scene.undo_changes(&redo).unwrap();
            assert_eq!(json(&scene), after, "seed {seed}: redo");
            scene.undo_changes(&undo).unwrap();
            assert_eq!(json(&scene), before, "seed {seed}: undo again");
        }
    }

    #[test]
    fn edits_recorded_in_turns_undo_in_reverse_order() {
        for seed in 100..120 {
            let mut dice = Dice(seed);
            let mut scene = forest(&mut dice);
            let mut states = vec![json(&scene)];
            let mut turns = Vec::new();
            for turn in 0..4 {
                scene.record_changes();
                for n in 0..1 + dice.roll(6) {
                    edit(&mut scene, &mut dice, turn * 10 + n);
                }
                turns.push(scene.take_changes().unwrap());
                states.push(json(&scene));
            }
            states.pop();
            while let Some(changes) = turns.pop() {
                scene.undo_changes(&changes).unwrap();
                assert_eq!(Some(json(&scene)), states.pop(), "seed {seed}");
            }
        }
    }

    #[test]
    fn a_small_edit_keeps_only_the_object_it_touched() {
        let mut dice = Dice(7);
        let mut scene = forest(&mut dice);
        let ids: Vec<StableId> = scene.to_doc().objects.iter().map(|o| o.id).collect();
        scene.record_changes();
        scene.set(ids[3], Transform { position: [9.0, 0.0, 0.0], ..Transform::default() }).unwrap();
        let changes = scene.take_changes().unwrap();
        assert_eq!(changes.objects(), 1);
        assert!(changes.bytes() < json(&scene).len() / 4, "{} of {}", changes.bytes(), json(&scene).len());
    }

    #[test]
    fn edits_that_cancel_out_leave_the_scene_unchanged_since() {
        let mut dice = Dice(3);
        let mut scene = forest(&mut dice);
        let roots = scene.children(None).to_vec();
        let shown = scene.component(roots[0], "transform").unwrap();
        scene.record_changes();
        scene.set(roots[0], Transform { position: [4.0, 0.0, 0.0], ..Transform::default() }).unwrap();
        scene.reparent(roots[0], None, None).unwrap();
        assert!(!scene.unchanged_since(scene.changes.as_ref().unwrap()));
        scene.set_component(roots[0], "transform", shown).unwrap();
        scene.reparent(roots[0], None, Some(0)).unwrap();
        assert!(scene.unchanged_since(scene.changes.as_ref().unwrap()));
    }

    #[test]
    fn changes_that_no_longer_fit_are_refused_and_change_nothing() {
        let mut scene = Scene::new();
        let parent = scene.create_object(None, "Parent").unwrap();
        scene.record_changes();
        let child = scene.create_object(Some(parent), "Child").unwrap();
        let changes = scene.take_changes().unwrap();
        // Outside the recording, something is put under the new child: taking the child away
        // would leave it hanging.
        scene.create_object(Some(child), "Grandchild").unwrap();
        let before = json(&scene);
        assert!(scene.undo_changes(&changes).is_err());
        assert_eq!(json(&scene), before);
    }
}
