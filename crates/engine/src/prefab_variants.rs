//! Prefab variants: a prefab made from another (its base), which keeps only its own changes.
//!
//! A variant's file names its base and lists what it changes: values of the base's components
//! (each changed field of a component, or the whole component when the base has none), components
//! and objects it removes, base objects it moves to another parent, and objects it adds. Reading
//! a variant reads its base (itself perhaps a variant) and makes these changes on it, so a change
//! to the base reaches every variant and every placed copy of one. Objects are matched by their
//! ids in the base's file, which opening, saving and applying keep. Objects inside a copy of
//! another prefab within the base are matched by their place in that copy, as that copy's file
//! decides what they are: a variant changes their values but not which objects there are.
//!
//! The order of the base's objects among their siblings follows the base, and objects the variant
//! adds come after the base's children of the same parent, unless the variant orders a parent's
//! children its own way (scene format 74): then the children it names keep its order among the
//! places they take, and a child the base adds later keeps the base's place among them. A change
//! that no longer fits the base (its object or component went) is left out, as a placed copy's
//! changes are.

use std::collections::{BTreeMap, HashMap, HashSet};

use bayleaf_core::StableId;
use bayleaf_scene::doc::ObjectDoc;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Most changes of each kind one variant keeps.
pub const MAX_CHANGES: usize = 100_000;

/// What a variant changes on its base.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct VariantChanges {
    /// Changed values: fields of a base component, or a whole component the base lacks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<ValueChange>,
    /// Components of base objects the variant does not have.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_components: Vec<ComponentRef>,
    /// Base objects the variant does not have (with everything below them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_objects: Vec<StableId>,
    /// Base objects under another parent in the variant.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moved: Vec<Moved>,
    /// The variant's own objects, parents before their children; each has a parent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<ObjectDoc>,
    /// Parents whose children the variant orders its own way (scene format 74).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<ChildOrder>,
}

impl VariantChanges {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Too many changes for one file.
    pub fn check(&self) -> Result<(), String> {
        let ordered: usize = self.order.iter().map(|o| o.children.len()).sum();
        let counts = [self.values.len(), self.removed_components.len(), self.removed_objects.len(), self.moved.len(), self.added.len(), ordered];
        if counts.iter().any(|n| *n > MAX_CHANGES) {
            return Err(format!("a variant keeps at most {MAX_CHANGES} changes of each kind"));
        }
        if self.values.iter().any(|v| v.value.is_some() == v.fields.is_some()) {
            return Err("each changed value has either a value or fields".to_owned());
        }
        Ok(())
    }
}

/// A changed value of an object's component.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueChange {
    pub object: StableId,
    pub component: String,
    /// The whole component (when the base has none, or its value is not a set of fields).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    /// The changed fields of the base's component.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Map<String, Value>>,
}

/// A component of an object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentRef {
    pub object: StableId,
    pub component: String,
}

/// A base object under another parent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Moved {
    pub object: StableId,
    pub parent: StableId,
}

/// The order a variant gives the children of `parent`: the base's and its own, first to last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChildOrder {
    pub parent: StableId,
    pub children: Vec<StableId>,
}

/// How a variant's object differs from its base, for the editor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectChanges {
    /// The object is the variant's own: the base has no such object.
    pub added: bool,
    /// Its parent differs from the base's.
    pub moved: bool,
    /// Its place among its siblings differs from the one the base gives it.
    pub reordered: bool,
    /// Its components that differ, by name.
    pub components: BTreeMap<String, ComponentChange>,
}

/// How one component differs from the base's.
#[derive(Clone, Debug, PartialEq)]
pub enum ComponentChange {
    /// The base's object has no such component.
    Added,
    /// The base's object has it and the variant's does not.
    Removed,
    /// These fields differ (empty: the value as a whole).
    Changed(Vec<String>),
}

/// The objects of a variant: `base` (the base's objects, root first, as a prefab file holds them)
/// with `changes` made on it, in hierarchy order.
pub fn resolve(base: &[ObjectDoc], changes: &VariantChanges) -> Vec<ObjectDoc> {
    let Some(root) = base.first().map(|o| o.id) else { return Vec::new() };
    let mut objects: Vec<ObjectDoc> = base.to_vec();
    // Removed objects, and everything below them (parents come before their children).
    let removed: HashSet<StableId> = changes.removed_objects.iter().copied().filter(|id| *id != root).collect();
    let mut gone: HashSet<StableId> = HashSet::new();
    for object in &objects {
        if removed.contains(&object.id) || object.parent.is_some_and(|p| gone.contains(&p)) {
            gone.insert(object.id);
        }
    }
    objects.retain(|o| !gone.contains(&o.id));
    let mut at: HashMap<StableId, usize> = objects.iter().enumerate().map(|(i, o)| (o.id, i)).collect();
    for removed in &changes.removed_components {
        if let Some(&i) = at.get(&removed.object) {
            objects[i].components.remove(&removed.component);
        }
    }
    for change in &changes.values {
        let Some(&i) = at.get(&change.object) else { continue };
        let components = &mut objects[i].components;
        match (&change.value, &change.fields) {
            (Some(value), _) => {
                components.insert(change.component.clone(), value.clone());
            }
            (None, Some(fields)) => {
                if let Some(Value::Object(current)) = components.get_mut(&change.component) {
                    for (field, value) in fields {
                        current.insert(field.clone(), value.clone());
                    }
                }
            }
            (None, None) => {}
        }
    }
    for moved in &changes.moved {
        if moved.object == root || !at.contains_key(&moved.parent) || !at.contains_key(&moved.object) {
            continue;
        }
        // Not under itself.
        if is_inside(&objects, &at, moved.parent, moved.object) {
            continue;
        }
        if let Some(&i) = at.get(&moved.object) {
            objects[i].parent = Some(moved.parent);
        }
    }
    for added in &changes.added {
        let fits = added.parent.is_some_and(|p| at.contains_key(&p)) && !at.contains_key(&added.id);
        if fits {
            at.insert(added.id, objects.len());
            objects.push(added.clone());
        }
    }
    hierarchy_order(ordered(objects, &changes.order))
}

/// `objects` with the children of each parent `order` names in its order: those it names take
/// the places they had among their siblings, in its order; the others (such as children the base
/// added since) keep theirs. Siblings are in the order of `objects`, as [`hierarchy_order`] takes them.
fn ordered(objects: Vec<ObjectDoc>, order: &[ChildOrder]) -> Vec<ObjectDoc> {
    if order.is_empty() {
        return objects;
    }
    // Which object goes at each place.
    let mut from: Vec<usize> = (0..objects.len()).collect();
    for wanted in order {
        let rank: HashMap<StableId, usize> = wanted.children.iter().enumerate().rev().map(|(i, id)| (*id, i)).collect();
        let places: Vec<usize> = (0..objects.len()).filter(|&i| objects[i].parent == Some(wanted.parent) && rank.contains_key(&objects[i].id)).collect();
        let mut by_rank = places.clone();
        by_rank.sort_by_key(|&i| rank.get(&objects[i].id).copied().unwrap_or(usize::MAX));
        for (place, object) in places.into_iter().zip(by_rank) {
            from[place] = object;
        }
    }
    let mut slots: Vec<Option<ObjectDoc>> = objects.into_iter().map(Some).collect();
    from.into_iter().filter_map(|i| slots.get_mut(i).and_then(Option::take)).collect()
}

/// The children of each parent in `objects` (hierarchy order), in their order.
fn children_of(objects: &[ObjectDoc]) -> HashMap<StableId, Vec<StableId>> {
    let mut children: HashMap<StableId, Vec<StableId>> = HashMap::new();
    for object in objects {
        if let Some(parent) = object.parent {
            children.entry(parent).or_default().push(object.id);
        }
    }
    children
}

/// Whether `id` is `ancestor` or below it.
fn is_inside(objects: &[ObjectDoc], at: &HashMap<StableId, usize>, id: StableId, ancestor: StableId) -> bool {
    let mut current = Some(id);
    let mut steps = 0;
    while let Some(object) = current {
        if object == ancestor {
            return true;
        }
        steps += 1;
        if steps > objects.len() {
            return true;
        }
        current = at.get(&object).and_then(|&i| objects[i].parent);
    }
    false
}

/// `objects` root first, each followed by its children in their order: the order a scene exports
/// them in. Objects not reached from the first root are left out.
pub fn hierarchy_order(objects: Vec<ObjectDoc>) -> Vec<ObjectDoc> {
    let Some(root) = objects.iter().find(|o| o.parent.is_none()).map(|o| o.id) else { return Vec::new() };
    let mut children: HashMap<StableId, Vec<usize>> = HashMap::new();
    let mut root_at = None;
    for (i, object) in objects.iter().enumerate() {
        match object.parent {
            Some(parent) => children.entry(parent).or_default().push(i),
            None if object.id == root && root_at.is_none() => root_at = Some(i),
            None => {}
        }
    }
    let Some(root_at) = root_at else { return Vec::new() };
    let mut order = Vec::with_capacity(objects.len());
    let mut seen = HashSet::new();
    let mut stack = vec![root_at];
    while let Some(i) = stack.pop() {
        if !seen.insert(objects[i].id) {
            continue;
        }
        order.push(i);
        if let Some(kids) = children.get(&objects[i].id) {
            stack.extend(kids.iter().rev());
        }
    }
    let mut slots: Vec<Option<ObjectDoc>> = objects.into_iter().map(Some).collect();
    order.into_iter().filter_map(|i| slots[i].take()).collect()
}

/// The ids of `id` and the objects below it in `objects` (hierarchy order), in their order.
fn subtree(objects: &[ObjectDoc], start: usize) -> Vec<usize> {
    let mut inside: HashSet<StableId> = HashSet::from([objects[start].id]);
    let mut found = vec![start];
    for (i, object) in objects.iter().enumerate().skip(start + 1) {
        if object.parent.is_some_and(|p| inside.contains(&p)) {
            inside.insert(object.id);
            found.push(i);
        } else {
            break;
        }
    }
    found
}

/// Objects inside copies of other prefabs (below a `prefab` link, not counting the copy's own
/// object), which the copy's file decides.
pub fn inside_copies(objects: &[ObjectDoc]) -> HashSet<StableId> {
    let mut inside = HashSet::new();
    for (i, object) in objects.iter().enumerate() {
        if object.components.contains_key("prefab") && i > 0 {
            inside.extend(subtree(objects, i).into_iter().skip(1).map(|j| objects[j].id));
        }
    }
    inside
}

/// Gives the objects inside copies of other prefabs in `objects` the ids of the objects at the
/// same place in the same copy in `base`: a copy's objects get new ids each time it is read from
/// its file. Returns the ids changed (new id to old).
pub fn match_copies(objects: &mut [ObjectDoc], base: &[ObjectDoc]) -> HashMap<StableId, StableId> {
    let base_at: HashMap<StableId, usize> = base.iter().enumerate().map(|(i, o)| (o.id, i)).collect();
    let mut renamed: HashMap<StableId, StableId> = HashMap::new();
    let taken: HashSet<StableId> = objects.iter().map(|o| o.id).collect();
    let mut done: HashSet<StableId> = HashSet::new();
    for i in 1..objects.len() {
        let object = &objects[i];
        if !object.components.contains_key("prefab") || done.contains(&object.id) {
            continue;
        }
        let Some(&j) = base_at.get(&object.id) else { continue };
        if !base[j].components.contains_key("prefab") {
            continue;
        }
        let ours = subtree(objects, i);
        let theirs = subtree(base, j);
        for (a, b) in ours.iter().zip(theirs.iter()).skip(1) {
            let (new, old) = (objects[*a].id, base[*b].id);
            done.insert(new);
            if new != old && !taken.contains(&old) {
                renamed.insert(new, old);
            }
        }
    }
    if !renamed.is_empty() {
        for object in objects.iter_mut() {
            if let Some(old) = renamed.get(&object.id) {
                object.id = *old;
            }
            if let Some(parent) = object.parent.as_mut()
                && let Some(old) = renamed.get(parent)
            {
                *parent = *old;
            }
        }
    }
    renamed.into_iter().map(|(new, old)| (old, new)).collect()
}

/// What `current` (a variant's objects, hierarchy order) changes on `base` (its base's objects,
/// hierarchy order, as the variant opens with no changes). Objects inside copies of other
/// prefabs are matched by [`match_copies`] first.
pub fn diff(current: &[ObjectDoc], base: &[ObjectDoc]) -> VariantChanges {
    let mut current = current.to_vec();
    match_copies(&mut current, base);
    // The root is the base's root, whatever its id here.
    if let (Some(ours), Some(theirs)) = (current.first().map(|o| o.id), base.first().map(|o| o.id))
        && ours != theirs
    {
        for object in &mut current {
            if object.id == ours {
                object.id = theirs;
            }
            if object.parent == Some(ours) {
                object.parent = Some(theirs);
            }
        }
    }
    let base_by: HashMap<StableId, &ObjectDoc> = base.iter().map(|o| (o.id, o)).collect();
    let ours_by: HashMap<StableId, &ObjectDoc> = current.iter().map(|o| (o.id, o)).collect();
    let ours_copied = inside_copies(&current);
    let theirs_copied = inside_copies(base);
    let mut changes = VariantChanges::default();
    for object in base {
        if ours_by.contains_key(&object.id) || theirs_copied.contains(&object.id) {
            continue;
        }
        // Only the topmost: the objects below go with it.
        if object.parent.is_none_or(|p| ours_by.contains_key(&p)) {
            changes.removed_objects.push(object.id);
        }
    }
    for object in &current {
        match base_by.get(&object.id) {
            None => {
                if !ours_copied.contains(&object.id) {
                    changes.added.push(object.clone());
                }
            }
            Some(theirs) => {
                if object.parent != theirs.parent
                    && let Some(parent) = object.parent
                {
                    changes.moved.push(Moved { object: object.id, parent });
                }
                for (name, value) in &theirs.components {
                    match object.components.get(name) {
                        None => changes.removed_components.push(ComponentRef { object: object.id, component: name.clone() }),
                        Some(ours) if ours != value => changes.values.push(value_change(object.id, name, ours, value)),
                        Some(_) => {}
                    }
                }
                for (name, value) in object.components.iter().filter(|(n, _)| !theirs.components.contains_key(*n)) {
                    changes.values.push(ValueChange { object: object.id, component: name.clone(), value: Some(value.clone()), fields: None });
                }
            }
        }
    }
    changes.order = orders(&current, base, &changes);
    changes
}

/// The parents of `current` whose children are in another order than `base` with `changes` (but
/// no order of their own) gives them. The order inside a copy of another prefab is its file's.
fn orders(current: &[ObjectDoc], base: &[ObjectDoc], changes: &VariantChanges) -> Vec<ChildOrder> {
    let default = children_of(&resolve(base, changes));
    let copied = inside_copies(current);
    let copies: HashSet<StableId> = current.iter().skip(1).filter(|o| o.components.contains_key("prefab")).map(|o| o.id).collect();
    let ours = children_of(current);
    let mut found = Vec::new();
    // In hierarchy order, so the file reads the same each time.
    for object in current {
        let Some(children) = ours.get(&object.id) else { continue };
        if copied.contains(&object.id) || copies.contains(&object.id) {
            continue;
        }
        if default.get(&object.id).is_some_and(|theirs| theirs != children) {
            found.push(ChildOrder { parent: object.id, children: children.clone() });
        }
    }
    found
}

/// The change from `theirs` to `ours` of one component: its changed fields, or the whole value
/// when either is not a set of fields or a field went.
fn value_change(object: StableId, component: &str, ours: &Value, theirs: &Value) -> ValueChange {
    if let (Value::Object(ours), Value::Object(theirs)) = (ours, theirs)
        && theirs.keys().all(|k| ours.contains_key(k))
    {
        let fields: Map<String, Value> = ours.iter().filter(|(k, v)| theirs.get(*k) != Some(*v)).map(|(k, v)| (k.clone(), v.clone())).collect();
        return ValueChange { object, component: component.to_owned(), value: None, fields: Some(fields) };
    }
    ValueChange { object, component: component.to_owned(), value: Some(ours.clone()), fields: None }
}

/// How object `id` of `current` differs from `base` (both as for [`diff`]); `None` when it is the
/// same.
pub fn object_changes(current: &[ObjectDoc], base: &[ObjectDoc], id: StableId) -> Option<ObjectChanges> {
    let mut matched = current.to_vec();
    let renamed = match_copies(&mut matched, base);
    // Asked by its id in the scene; matched by the base's.
    let id = renamed.iter().find(|(_, new)| **new == id).map_or(id, |(old, _)| *old);
    let ours = matched.iter().find(|o| o.id == id)?;
    let Some(theirs) = base.iter().find(|o| o.id == id) else {
        return (!inside_copies(&matched).contains(&id)).then(|| ObjectChanges { added: true, ..ObjectChanges::default() });
    };
    let mut changes =
        ObjectChanges { moved: ours.parent != theirs.parent && ours.parent.is_some(), reordered: reordered(current, base, id), ..ObjectChanges::default() };
    for (name, value) in &theirs.components {
        match ours.components.get(name) {
            None => {
                changes.components.insert(name.clone(), ComponentChange::Removed);
            }
            Some(mine) if mine != value => {
                let change = value_change(id, name, mine, value);
                let fields = change.fields.map(|f| f.keys().cloned().collect()).unwrap_or_default();
                changes.components.insert(name.clone(), ComponentChange::Changed(fields));
            }
            Some(_) => {}
        }
    }
    for name in ours.components.keys().filter(|n| !theirs.components.contains_key(*n)) {
        changes.components.insert(name.clone(), ComponentChange::Added);
    }
    (changes != ObjectChanges::default()).then_some(changes)
}

/// Whether object `id` (by its id in `base`) has another place among its siblings in `current`
/// than `base` gives it (both as for [`diff`]).
fn reordered(current: &[ObjectDoc], base: &[ObjectDoc], id: StableId) -> bool {
    let changes = diff(current, base);
    if changes.order.is_empty() {
        return false;
    }
    let unordered = VariantChanges { order: Vec::new(), ..changes.clone() };
    let resolved = resolve(base, &unordered);
    let Some(parent) = resolved.iter().find(|o| o.id == id).and_then(|o| o.parent) else { return false };
    let Some(order) = changes.order.iter().find(|o| o.parent == parent) else { return false };
    let theirs = children_of(&resolved).get(&parent).and_then(|c| c.iter().position(|c| *c == id));
    order.children.iter().position(|c| *c == id) != theirs
}

/// The id in `base` of object `id` of `current` (as for [`diff`]): itself, or for an object inside
/// a copy of another prefab the object at its place in the base.
pub fn base_id(current: &[ObjectDoc], base: &[ObjectDoc], id: StableId) -> StableId {
    let mut matched = current.to_vec();
    let renamed = match_copies(&mut matched, base);
    renamed.iter().find(|(_, new)| **new == id).map_or(id, |(old, _)| *old)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn id(n: u128) -> StableId {
        StableId::parse_hex(&format!("{n:032x}")).unwrap()
    }

    fn object(n: u128, parent: Option<u128>, components: Value) -> ObjectDoc {
        ObjectDoc { id: id(n), parent: parent.map(id), components: serde_json::from_value(components).unwrap() }
    }

    fn base() -> Vec<ObjectDoc> {
        vec![
            object(1, None, json!({"name": "Goblin", "light": {"color": [1, 1, 1], "intensity": 1}})),
            object(2, Some(1), json!({"name": "Sword", "mesh": {"model": "sword.glb"}})),
            object(3, Some(1), json!({"name": "Shield"})),
            object(4, Some(3), json!({"name": "Strap"})),
        ]
    }

    #[test]
    fn a_diff_made_on_the_base_gives_back_the_variant() {
        let mut variant = base();
        variant[0].components.insert("light".into(), json!({"color": [1, 1, 1], "intensity": 3}));
        variant[1].components.remove("mesh");
        variant.retain(|o| o.id != id(3) && o.id != id(4));
        variant.push(object(9, Some(2), json!({"name": "Gem"})));
        let changes = diff(&variant, &base());
        assert_eq!(changes.removed_objects, [id(3)], "only the topmost removed object");
        assert_eq!(
            changes.values[0].fields.as_ref().map(|f| f.keys().cloned().collect::<Vec<_>>()),
            Some(vec!["intensity".to_owned()]),
            "only the changed field"
        );
        assert_eq!(resolve(&base(), &changes), variant);
    }

    #[test]
    fn a_change_to_another_field_of_the_base_reaches_the_variant() {
        let mut variant = base();
        variant[0].components.insert("light".into(), json!({"color": [1, 1, 1], "intensity": 3}));
        let changes = diff(&variant, &base());
        let mut changed_base = base();
        changed_base[0].components.insert("light".into(), json!({"color": [1, 0, 0], "intensity": 1}));
        let resolved = resolve(&changed_base, &changes);
        assert_eq!(resolved[0].components["light"], json!({"color": [1, 0, 0], "intensity": 3}), "the base's colour, the variant's intensity");
    }

    #[test]
    fn changes_that_no_longer_fit_the_base_are_left_out() {
        let mut variant = base();
        variant.push(object(9, Some(4), json!({"name": "Buckle"})));
        variant[3].components.insert("light".into(), json!({"intensity": 2}));
        let changes = diff(&variant, &base());
        let smaller: Vec<ObjectDoc> = base().into_iter().filter(|o| o.id != id(3) && o.id != id(4)).collect();
        let resolved = resolve(&smaller, &changes);
        assert_eq!(resolved.len(), 2, "the buckle's parent went with the base's shield");
    }

    #[test]
    fn a_move_under_itself_is_refused() {
        let changes = VariantChanges { moved: vec![Moved { object: id(3), parent: id(4) }], ..VariantChanges::default() };
        let resolved = resolve(&base(), &changes);
        assert_eq!(resolved.len(), 4);
        assert_eq!(resolved.iter().find(|o| o.id == id(3)).unwrap().parent, Some(id(1)));
    }

    #[test]
    fn objects_inside_a_copy_are_matched_by_place_not_id() {
        let mut theirs = base();
        theirs[2].components.insert("prefab".into(), json!({"source": "shield.bprefab"}));
        let mut ours = theirs.clone();
        // Read again from its file: the strap got a new id.
        ours[3].id = id(40);
        ours[3].components.insert("name".into(), json!("Red Strap"));
        let changes = diff(&ours, &theirs);
        assert!(changes.added.is_empty() && changes.removed_objects.is_empty(), "{changes:?}");
        assert_eq!(changes.values.len(), 1);
        assert_eq!(changes.values[0].object, id(4), "the strap by its id in the base");
        let shown = object_changes(&ours, &theirs, id(40)).unwrap();
        assert!(!shown.added && shown.components.contains_key("name"));
    }

    fn names_under(objects: &[ObjectDoc], parent: u128) -> Vec<String> {
        objects.iter().filter(|o| o.parent == Some(id(parent))).map(|o| o.components["name"].as_str().unwrap_or_default().to_owned()).collect()
    }

    #[test]
    fn a_variant_orders_the_bases_children_its_own_way_and_keeps_that_order() {
        // The shield first, the sword after it, and the variant's own gem between them.
        let mut variant = base();
        variant.push(object(9, Some(1), json!({"name": "Gem"})));
        let shield = variant.remove(2);
        variant.insert(1, shield);
        let gem = variant.pop().unwrap();
        variant.insert(2, gem);
        let variant = hierarchy_order(variant);
        assert_eq!(names_under(&variant, 1), ["Shield", "Gem", "Sword"]);
        let changes = diff(&variant, &base());
        assert_eq!(changes.order.len(), 1, "one parent's children are in an order of the variant's own: {changes:?}");
        assert_eq!(resolve(&base(), &changes), variant);
        assert!(object_changes(&variant, &base(), id(3)).unwrap().reordered, "the shield is marked as moved among its siblings");
        assert!(!object_changes(&variant, &base(), id(4)).is_some_and(|c| c.reordered), "the strap's place is the base's");
        // As the base has them, no order is kept.
        assert!(diff(&base(), &base()).order.is_empty());
    }

    #[test]
    fn a_variants_order_follows_the_base_when_it_adds_and_removes_children() {
        let mut variant = base();
        let shield = variant.remove(2);
        variant.insert(1, shield);
        let changes = diff(&hierarchy_order(variant), &base());
        // The base adds a helmet after the shield and loses the sword.
        let mut changed_base: Vec<ObjectDoc> = base().into_iter().filter(|o| o.id != id(2)).collect();
        changed_base.push(object(5, Some(1), json!({"name": "Helmet"})));
        changed_base.insert(0, object(6, Some(1), json!({"name": "Hat"})));
        let changed_base = hierarchy_order(changed_base);
        let resolved = resolve(&changed_base, &changes);
        assert_eq!(names_under(&resolved, 1), ["Hat", "Shield", "Helmet"], "the base's new children keep their places, the gone sword leaves none");
        let mut both = base();
        both.push(object(5, Some(1), json!({"name": "Helmet"})));
        let resolved = resolve(&hierarchy_order(both), &changes);
        assert_eq!(names_under(&resolved, 1), ["Shield", "Sword", "Helmet"], "the variant's order among the children it named");
    }
}
