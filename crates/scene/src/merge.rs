//! Three-way merge of scene and prefab files, by object, component and field, and mending the
//! conflicts a merge leaves.
//!
//! Two versions of a file (ours and theirs) are merged against the version they both started from
//! (the base). Objects are matched by id; an object's parent and each field of its components (a
//! set of fields field by field, a list of the same length in all three item by item) are merged on
//! their own, so changes to different objects, components or fields never meet. A value changed on
//! one side takes that side's; changed alike on both, it is kept; changed differently on both, it is
//! a [`Conflict`]. An object deleted on one side and changed on the other (or given new objects
//! inside it) is a conflict about the whole object. The order of a parent's children follows the
//! side that reordered them, with what the other side added placed after the object it follows
//! there.
//!
//! A merged file holds our side of each conflict and lists every conflict under `conflicts`, with
//! the base's, our and their value, so it stays a file this engine reads: [`read_conflicted`] lists
//! them and [`resolve`] chooses a side for some or all of them. A file with a version control
//! tool's own conflict markers is read too: its two sides (and its base, when the markers carry one)
//! are merged here first; without a base, every difference is a conflict.

use std::collections::{BTreeMap, HashMap, HashSet};

use bayleaf_core::StableId;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};

use crate::doc::{self, ObjectDoc, SceneDoc};

/// `format` of prefab files, which list their objects as scenes do.
pub const PREFAB_FORMAT: &str = "bayleaf.prefab";

/// One side of a merge: ours is the version merged into (the branch checked out), theirs the one
/// merged in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Ours,
    Theirs,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::Ours => Side::Theirs,
            Side::Theirs => Side::Ours,
        }
    }

    /// As commands spell it.
    pub fn key(self) -> &'static str {
        match self {
            Side::Ours => "ours",
            Side::Theirs => "theirs",
        }
    }
}

/// A difference a merge could not decide. The file holds our side of it until a side is chosen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Conflict {
    /// The object it is about; none for the scene's settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<StableId>,
    /// Where: `parent`, or `components` then a component and its fields (list items by number), or
    /// a field of the settings. Empty for a whole object kept on one side and deleted on the other:
    /// then each side's value is the list of objects it keeps (that object first, then those inside
    /// it, parents first), and a side that deleted it has none.
    #[serde(default)]
    pub path: Vec<String>,
    /// The versions had no base (a file with conflict markers but no base): every difference is a
    /// conflict, and `base` is left out.
    #[serde(default, skip_serializing_if = "is_false")]
    pub base_unknown: bool,
    /// Each side's value; left out where that side has none (a deleted component or object).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub base: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub ours: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub theirs: Option<Value>,
    /// For a whole object: its place among its parent's children when kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// A value that is there, `null` included.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

impl Conflict {
    /// Whether it is about a whole object, kept on one side and deleted on the other.
    pub fn is_object(&self) -> bool {
        self.object.is_some() && self.path.is_empty()
    }

    /// The value of `side`.
    pub fn side(&self, side: Side) -> Option<&Value> {
        match side {
            Side::Ours => self.ours.as_ref(),
            Side::Theirs => self.theirs.as_ref(),
        }
    }
}

/// What a value was in the base.
#[derive(Clone, Copy)]
enum Base<'a> {
    /// The versions have no base.
    Unknown,
    /// The base had none.
    Absent,
    Is(&'a Value),
}

impl<'a> Base<'a> {
    fn of(value: Option<&'a Value>) -> Self {
        value.map_or(Base::Absent, Base::Is)
    }

    fn value(self) -> Option<Value> {
        match self {
            Base::Is(value) => Some(value.clone()),
            Base::Unknown | Base::Absent => None,
        }
    }

    /// Its field `key`, as a base.
    fn field(self, key: &str) -> Base<'a> {
        match self {
            Base::Unknown => Base::Unknown,
            Base::Is(Value::Object(map)) => Base::of(map.get(key)),
            Base::Is(_) | Base::Absent => Base::Absent,
        }
    }

    fn item(self, index: usize) -> Base<'a> {
        match self {
            Base::Unknown => Base::Unknown,
            Base::Is(Value::Array(items)) => Base::of(items.get(index)),
            Base::Is(_) | Base::Absent => Base::Absent,
        }
    }
}

/// Merges one value, recording what cannot be decided in `conflicts` (keeping ours for it).
fn merge_value(
    base: Base,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    object: Option<StableId>,
    path: &mut Vec<String>,
    conflicts: &mut Vec<Conflict>,
) -> Option<Value> {
    if ours == theirs {
        return ours.cloned();
    }
    match base {
        Base::Is(base) if ours == Some(base) => return theirs.cloned(),
        Base::Is(base) if theirs == Some(base) => return ours.cloned(),
        Base::Absent if ours.is_none() => return theirs.cloned(),
        Base::Absent if theirs.is_none() => return ours.cloned(),
        _ => {}
    }
    match (ours, theirs) {
        (Some(Value::Object(o)), Some(Value::Object(t))) => {
            let mut merged = Map::new();
            let keys: std::collections::BTreeSet<&String> = o.keys().chain(t.keys()).collect();
            for key in keys {
                path.push(key.clone());
                if let Some(value) = merge_value(base.field(key), o.get(key), t.get(key), object, path, conflicts) {
                    merged.insert(key.clone(), value);
                }
                path.pop();
            }
            return Some(Value::Object(merged));
        }
        // Lists of things item by item; a list of numbers (a position, a colour) is one value.
        (Some(Value::Array(o)), Some(Value::Array(t)))
            if o.len() == t.len()
                && o.iter().chain(t).all(|item| matches!(item, Value::Object(_) | Value::Array(_)))
                && (matches!(base, Base::Unknown) || matches!(base, Base::Is(Value::Array(b)) if b.len() == o.len())) =>
        {
            let mut merged = Vec::with_capacity(o.len());
            for (index, (o, t)) in o.iter().zip(t).enumerate() {
                path.push(index.to_string());
                merged.push(merge_value(base.item(index), Some(o), Some(t), object, path, conflicts).unwrap_or(Value::Null));
                path.pop();
            }
            return Some(Value::Array(merged));
        }
        _ => {}
    }
    conflicts.push(Conflict {
        object,
        path: path.clone(),
        base_unknown: matches!(base, Base::Unknown),
        base: base.value(),
        ours: ours.cloned(),
        theirs: theirs.cloned(),
        index: None,
    });
    ours.cloned()
}

/// One version's objects, by id and by parent.
struct Tree<'a> {
    objects: HashMap<StableId, &'a ObjectDoc>,
    children: HashMap<Option<StableId>, Vec<StableId>>,
}

impl<'a> Tree<'a> {
    fn new(objects: &'a [ObjectDoc]) -> Self {
        let mut tree = Tree { objects: HashMap::new(), children: HashMap::new() };
        for object in objects {
            tree.objects.insert(object.id, object);
            tree.children.entry(object.parent).or_default().push(object.id);
        }
        tree
    }

    fn has(&self, id: StableId) -> bool {
        self.objects.contains_key(&id)
    }

    fn record(&self, id: StableId) -> Option<Value> {
        self.objects.get(&id).map(|o| record(o))
    }

    fn parent(&self, id: StableId) -> Option<Option<StableId>> {
        self.objects.get(&id).map(|o| o.parent)
    }

    fn children(&self, parent: Option<StableId>) -> &[StableId] {
        self.children.get(&parent).map_or(&[], Vec::as_slice)
    }
}

/// An object's own part of a file, as merged: its parent and its components.
fn record(object: &ObjectDoc) -> Value {
    json!({ "parent": object.parent, "components": object.components })
}

fn record_parent(record: &Value) -> Option<StableId> {
    record.get("parent").and_then(|p| serde_json::from_value(p.clone()).ok())
}

fn object_of(id: StableId, record: &Value) -> ObjectDoc {
    let components = record.get("components").and_then(|c| serde_json::from_value(c.clone()).ok()).unwrap_or_default();
    ObjectDoc { id, parent: record_parent(record), components }
}

/// What becomes of an object in a merge.
enum State {
    /// In the result; `deleted` names the side that deleted it, when the other changed it.
    Kept {
        record: Value,
        deleted: Option<Side>,
    },
    /// Deleted on one side and not changed on the other: gone, unless something kept is inside it.
    Unchanged {
        record: Value,
        deleted: Side,
    },
    Gone,
}

/// Merges the objects of three versions (each parents first, in hierarchy order; `base` is `None`
/// when there is none). Returns the merged objects with our side of each conflict, and the
/// conflicts.
pub fn merge_objects(base: Option<&[ObjectDoc]>, ours: &[ObjectDoc], theirs: &[ObjectDoc]) -> (Vec<ObjectDoc>, Vec<Conflict>) {
    let mut merging = Merging {
        base: base.map(Tree::new),
        ours: Tree::new(ours),
        theirs: Tree::new(theirs),
        conflicts: Vec::new(),
        kept: Vec::new(),
        parents: HashMap::new(),
        deleted_by: HashMap::new(),
        records: HashMap::new(),
        ordered: HashMap::new(),
    };
    // Every id, ours in their order, then theirs, then the base's.
    let mut ids: Vec<StableId> = Vec::new();
    let mut seen = HashSet::new();
    for object in ours.iter().chain(theirs).chain(base.unwrap_or_default()) {
        if seen.insert(object.id) {
            ids.push(object.id);
        }
    }
    let mut states: HashMap<StableId, State> = ids.iter().map(|&id| (id, merging.state(id))).collect();
    promote(&mut states);
    merging.keep(&ids, states);
    merging.move_out_of_deleted();
    merging.break_cycles();
    merging.order_children();
    merging.finish()
}

/// A merge of objects under way.
struct Merging<'a> {
    base: Option<Tree<'a>>,
    ours: Tree<'a>,
    theirs: Tree<'a>,
    conflicts: Vec<Conflict>,
    /// The objects in the result, our side of whole-object conflicts or not, in first-seen order.
    kept: Vec<StableId>,
    parents: HashMap<StableId, Option<StableId>>,
    /// The kept objects one side deleted (the other changed them, or added or kept things inside).
    deleted_by: HashMap<StableId, Side>,
    records: HashMap<StableId, Value>,
    /// Each parent's kept children, in order.
    ordered: HashMap<Option<StableId>, Vec<StableId>>,
}

impl Merging<'_> {
    fn tree(&self, side: Side) -> &Tree<'_> {
        if side == Side::Ours { &self.ours } else { &self.theirs }
    }

    /// What becomes of object `id`, from its record on each side.
    fn state(&mut self, id: StableId) -> State {
        let base_record = self.base.as_ref().map(|b| b.record(id));
        let (o, t) = (self.ours.record(id), self.theirs.record(id));
        match (&o, &t) {
            (Some(o), Some(t)) => {
                let base = match &base_record {
                    None => Base::Unknown,
                    Some(b) => Base::of(b.as_ref()),
                };
                let record = merge_value(base, Some(o), Some(t), Some(id), &mut Vec::new(), &mut self.conflicts).unwrap_or(Value::Null);
                State::Kept { record, deleted: None }
            }
            (Some(kept), None) | (None, Some(kept)) => {
                let deleted = if o.is_none() { Side::Ours } else { Side::Theirs };
                match &base_record {
                    None => State::Kept { record: kept.clone(), deleted: Some(deleted) },
                    Some(None) => State::Kept { record: kept.clone(), deleted: None },
                    Some(Some(b)) if b == kept => State::Unchanged { record: kept.clone(), deleted },
                    Some(Some(_)) => State::Kept { record: kept.clone(), deleted: Some(deleted) },
                }
            }
            (None, None) => State::Gone,
        }
    }

    /// Takes in the kept objects.
    fn keep(&mut self, ids: &[StableId], mut states: HashMap<StableId, State>) {
        for &id in ids {
            if let Some(State::Kept { record, deleted }) = states.remove(&id) {
                self.kept.push(id);
                self.parents.insert(id, record_parent(&record));
                if let Some(side) = deleted {
                    self.deleted_by.insert(id, side);
                }
                self.records.insert(id, record);
            }
        }
        for id in &self.kept {
            if let Some(Some(parent)) = self.parents.get(id).copied()
                && !self.records.contains_key(&parent)
            {
                self.parents.insert(*id, None);
            }
        }
    }

    fn parent(&self, id: StableId) -> Option<StableId> {
        self.parents.get(&id).copied().flatten()
    }

    /// Records that where `id` goes is a conflict, unless that is recorded already.
    fn parent_conflict(&mut self, id: StableId) {
        if self.conflicts.iter().any(|c| c.object == Some(id) && c.path == ["parent"]) {
            return;
        }
        let side = |tree: &Tree, id| tree.parent(id).map(|p| json!(p));
        self.conflicts.push(Conflict {
            object: Some(id),
            path: vec!["parent".to_owned()],
            base_unknown: self.base.is_none(),
            base: self.base.as_ref().and_then(|b| side(b, id)),
            ours: side(&self.ours, id),
            theirs: side(&self.theirs, id),
            index: None,
        });
    }

    /// Whether `id` lies in what `side` deleted: missing there, and deleted there or inside an
    /// object that is.
    fn member(&self, mut id: StableId, side: Side) -> bool {
        for _ in 0..=self.parents.len() {
            if self.tree(side).has(id) {
                return false;
            }
            if self.deleted_by.get(&id) == Some(&side) {
                return true;
            }
            match self.parent(id) {
                Some(parent) => id = parent,
                None => return false,
            }
        }
        false
    }

    /// An object both sides have, moved by one into what the other deleted, stays where ours has
    /// it, and where it goes is a conflict.
    fn move_out_of_deleted(&mut self) {
        for id in self.kept.clone() {
            if !(self.ours.has(id) && self.theirs.has(id)) {
                continue;
            }
            let Some(parent) = self.parent(id) else { continue };
            if self.member(parent, Side::Ours) || self.member(parent, Side::Theirs) {
                self.parent_conflict(id);
                let ours = self.ours.parent(id).flatten();
                self.parents.insert(id, ours);
            }
        }
    }

    /// Moves on both sides that put objects inside each other: ours stands, and is a conflict.
    fn break_cycles(&mut self) {
        for _ in 0..=self.kept.len() {
            let Some(id) = self.kept.iter().copied().find(|&id| in_cycle(&self.parents, id)) else { break };
            let mut cycle = vec![id];
            let mut at = self.parent(id);
            while let Some(next) = at.filter(|n| *n != id) {
                cycle.push(next);
                at = self.parent(next);
            }
            for member in cycle {
                let ours = self.ours.parent(member);
                if ours.is_some_and(|parent| self.parent(member) != parent) {
                    self.parent_conflict(member);
                }
                self.parents.insert(member, ours.flatten());
            }
        }
    }

    /// Children in order: the side that reordered a parent's children, the other side's added
    /// ones after the object they follow there.
    fn order_children(&mut self) {
        let mut by_parent: HashMap<Option<StableId>, Vec<StableId>> = HashMap::new();
        for &id in &self.kept {
            by_parent.entry(self.parent(id)).or_default().push(id);
        }
        for (parent, members) in by_parent {
            let set: HashSet<StableId> = members.iter().copied().collect();
            let base_children = self.base.as_ref().map(|b| b.children(parent));
            let primary = if base_children.is_some_and(|b| b == self.ours.children(parent)) { Side::Theirs } else { Side::Ours };
            let mut list: Vec<StableId> = self.tree(primary).children(parent).iter().copied().filter(|id| set.contains(id)).collect();
            let secondary = self.tree(primary.other()).children(parent);
            for (at, id) in secondary.iter().enumerate() {
                if !set.contains(id) || list.contains(id) {
                    continue;
                }
                // After the object it follows there, and after what this side added there.
                let after = secondary[..at].iter().rev().find_map(|before| list.iter().position(|l| l == before));
                let mut place = after.map_or(0, |p| p + 1);
                while list.get(place).is_some_and(|next| !secondary.contains(next)) {
                    place += 1;
                }
                list.insert(place, *id);
            }
            for id in &members {
                if !list.contains(id) {
                    list.push(*id);
                }
            }
            self.ordered.insert(parent, list);
        }
    }

    /// Object `id` as merged.
    fn object(&self, id: StableId) -> ObjectDoc {
        let mut object = self.records.get(&id).map(|r| object_of(id, r)).unwrap_or(ObjectDoc { id, parent: None, components: BTreeMap::new() });
        object.parent = self.parent(id);
        object
    }

    /// `top` and what lies inside it of what `side` deleted, parents first.
    fn subtree(&self, top: StableId, side: Side) -> Vec<ObjectDoc> {
        let mut found = Vec::new();
        let mut stack = vec![top];
        while let Some(id) = stack.pop() {
            if id != top && !self.member(id, side) {
                continue;
            }
            found.push(self.object(id));
            if let Some(children) = self.ordered.get(&Some(id)) {
                stack.extend(children.iter().rev());
            }
        }
        found
    }

    /// A whole object kept on one side and deleted on the other (with what is inside it).
    fn object_conflict(&self, id: StableId, side: Side) -> Conflict {
        let parent = self.parent(id);
        let list = serde_json::to_value(self.subtree(id, side)).ok();
        Conflict {
            object: Some(id),
            path: Vec::new(),
            base_unknown: self.base.is_none(),
            base: self.base.as_ref().and_then(|b| b.objects.get(&id)).map(|o| json!([o])),
            ours: if side == Side::Ours { None } else { list.clone() },
            theirs: if side == Side::Theirs { None } else { list },
            index: self.ordered.get(&parent).and_then(|l| l.iter().position(|c| *c == id)),
        }
    }

    /// The merged objects, parents first, with our side of each conflict, and the conflicts:
    /// those of the objects' own values in the order of the objects, then those of whole objects.
    fn finish(self) -> (Vec<ObjectDoc>, Vec<Conflict>) {
        let mut result: Vec<ObjectDoc> = Vec::new();
        let mut object_conflicts: Vec<Conflict> = Vec::new();
        let mut stack: Vec<StableId> = self.ordered.get(&None).map(|l| l.iter().rev().copied().collect()).unwrap_or_default();
        let mut skipped: HashSet<StableId> = HashSet::new();
        while let Some(id) = stack.pop() {
            let parent = self.parent(id);
            if parent.is_some_and(|p| skipped.contains(&p)) && !self.ours.has(id) {
                skipped.insert(id);
                continue;
            }
            // One conflict for the topmost object of what a side deleted.
            if let Some(&side) = self.deleted_by.get(&id)
                && !parent.is_some_and(|p| self.member(p, side))
            {
                object_conflicts.push(self.object_conflict(id, side));
                if side == Side::Ours {
                    skipped.insert(id);
                    continue;
                }
            }
            result.push(self.object(id));
            if let Some(children) = self.ordered.get(&Some(id)) {
                stack.extend(children.iter().rev());
            }
        }
        let place: HashMap<StableId, usize> = result.iter().enumerate().map(|(n, o)| (o.id, n)).collect();
        let mut conflicts = self.conflicts;
        conflicts.sort_by_key(|c| c.object.and_then(|id| place.get(&id).copied()).unwrap_or(usize::MAX));
        conflicts.extend(object_conflicts);
        (result, conflicts)
    }
}

/// What is kept keeps what it is inside, and an object deleted on one side, unchanged on the
/// other, stays inside a kept object the first side deleted.
fn promote(states: &mut HashMap<StableId, State>) {
    loop {
        let mut promote: Vec<StableId> = Vec::new();
        for (&id, state) in states.iter() {
            match state {
                State::Kept { record, .. } => {
                    if let Some(parent) = record_parent(record)
                        && matches!(states.get(&parent), Some(State::Unchanged { .. }))
                    {
                        promote.push(parent);
                    }
                }
                State::Unchanged { record, deleted } => {
                    if let Some(parent) = record_parent(record)
                        && matches!(states.get(&parent), Some(State::Kept { deleted: Some(d), .. }) if d == deleted)
                    {
                        promote.push(id);
                    }
                }
                State::Gone => {}
            }
        }
        if promote.is_empty() {
            return;
        }
        for id in promote {
            if let Some(state) = states.get_mut(&id)
                && let State::Unchanged { record, deleted } = state
            {
                *state = State::Kept { record: std::mem::take(record), deleted: Some(*deleted) };
            }
        }
    }
}

fn in_cycle(parents: &HashMap<StableId, Option<StableId>>, id: StableId) -> bool {
    let mut at = parents.get(&id).copied().flatten();
    for _ in 0..=parents.len() {
        match at {
            Some(next) if next == id => return true,
            Some(next) => at = parents.get(&next).copied().flatten(),
            None => return false,
        }
    }
    // It leads into a cycle it is not on.
    false
}

/// One version of a scene or prefab file, brought to this engine's format.
struct Version {
    format: String,
    settings: Option<Value>,
    objects: Vec<ObjectDoc>,
}

/// Reads a version of a file for merging; empty text is an empty file (one side added it).
fn version_of(text: &str, what: &str) -> Result<Option<Version>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let file = doc::read_text(text).map_err(|e| format!("{what}: {e}"))?;
    if !file.conflicts.is_empty() {
        return Err(format!("{what} still has conflicts from a merge"));
    }
    canonical(file.value).map(Some).map_err(|e| format!("{what}: {e}"))
}

/// A file's JSON as this engine writes it: read through a scene, so values written by an older
/// version or by hand compare with those written now.
fn canonical(value: Value) -> Result<Version, String> {
    let format = value.get("format").and_then(Value::as_str).unwrap_or_default().to_owned();
    match format.as_str() {
        doc::FORMAT => {
            let scene_doc: SceneDoc = serde_json::from_value(value).map_err(|e| e.to_string())?;
            let scene = crate::Scene::from_doc(&scene_doc).map_err(|e| e.to_string())?;
            let written = scene.to_doc();
            let settings = serde_json::to_value(&written.settings).map_err(|e| e.to_string())?;
            Ok(Version { format, settings: Some(settings), objects: written.objects })
        }
        PREFAB_FORMAT => {
            if value.get("base").is_some_and(|b| !b.is_null()) || value.get("changes").is_some() {
                return Err("a prefab variant keeps changes, not objects, and is not merged by object".to_owned());
            }
            let version = value.get("version").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
            let objects: Vec<ObjectDoc> = serde_json::from_value(value.get("objects").cloned().unwrap_or(json!([]))).map_err(|e| e.to_string())?;
            let scene_doc = SceneDoc { format: doc::FORMAT.to_owned(), version, settings: Default::default(), objects };
            let scene = crate::Scene::from_doc(&scene_doc).map_err(|e| e.to_string())?;
            Ok(Version { format, settings: None, objects: scene.to_doc().objects })
        }
        other => Err(format!("not a scene or prefab file (format \"{other}\")")),
    }
}

/// The JSON a merged file holds (objects parents first).
fn file_value(format: &str, settings: Option<&Value>, objects: &[ObjectDoc]) -> Value {
    let mut map = Map::new();
    map.insert("format".to_owned(), json!(format));
    map.insert("version".to_owned(), json!(doc::VERSION));
    if let Some(settings) = settings.filter(|s| s.as_object().is_some_and(|m| !m.is_empty())) {
        map.insert("settings".to_owned(), settings.clone());
    }
    map.insert("objects".to_owned(), serde_json::to_value(objects).unwrap_or(json!([])));
    Value::Object(map)
}

/// A merged or mended file.
#[derive(Clone, Debug, PartialEq)]
pub struct Merged {
    /// Its JSON, objects parents first, holding our side of each conflict.
    pub value: Value,
    pub conflicts: Vec<Conflict>,
}

impl Merged {
    /// The file's text ([`doc::file_text`]).
    pub fn text(&self) -> String {
        doc::file_text(&self.value, &self.conflicts)
    }

    /// The name of object `id` in the file, if it has one there.
    pub fn name_of(&self, id: StableId) -> Option<String> {
        let hex = id.to_string();
        let objects = self.value.get("objects")?.as_array()?;
        let object = objects.iter().find(|o| o.get("id").and_then(Value::as_str) == Some(hex.as_str()))?;
        object.get("components")?.get("name")?.as_str().map(str::to_owned)
    }
}

/// Merges three versions of a scene or prefab file (`base` is `None` when there is no base; empty
/// text is a version without the file).
pub fn merge(base: Option<&str>, ours: &str, theirs: &str) -> Result<Merged, String> {
    let ours = version_of(ours, "ours")?;
    let theirs = version_of(theirs, "theirs")?;
    let base = match base {
        Some(text) => Some(version_of(text, "base")?),
        None => None,
    };
    let format = [&ours, &theirs].into_iter().flatten().map(|v| v.format.clone()).next().ok_or("neither side has the file")?;
    if [&ours, &theirs].into_iter().flatten().chain(base.iter().flatten()).any(|v| v.format != format) {
        return Err("the versions are not all of one kind of file".to_owned());
    }
    let empty = |v: &Option<Version>| v.as_ref().map(|v| v.objects.as_slice()).unwrap_or_default().to_vec();
    let base_objects = base.as_ref().map(&empty);
    let (objects, mut conflicts) = merge_objects(base_objects.as_deref(), &empty(&ours), &empty(&theirs));
    let settings = if format == doc::FORMAT {
        let of = |v: &Option<Version>| v.as_ref().and_then(|v| v.settings.clone()).unwrap_or_else(|| json!({}));
        let base_settings = base.as_ref().map(&of);
        let base = base_settings.as_ref().map_or(Base::Unknown, Base::Is);
        let mut found = Vec::new();
        let merged = merge_value(base, Some(&of(&ours)), Some(&of(&theirs)), None, &mut Vec::new(), &mut found);
        // The settings' conflicts come first, as the settings do in the file.
        found.append(&mut conflicts);
        conflicts = found;
        merged
    } else {
        None
    };
    let merged = Merged { value: file_value(&format, settings.as_ref(), &objects), conflicts };
    check(&merged.value)?;
    Ok(merged)
}

/// Why a file with `count` conflicts from a merge is not opened.
pub fn still_conflicted(count: usize) -> String {
    if count == 1 {
        "the file has 1 conflict from a merge; mend it first (merge.conflicts, merge.resolve)".to_owned()
    } else {
        format!("the file has {count} conflicts from a merge; mend them first (merge.conflicts, merge.resolve)")
    }
}

/// A quick look at a scene or prefab file's text: whether it may hold conflicts from a merge,
/// listed (as [`crate::doc::file_text`] writes them) or as conflict markers. [`read_conflicted`]
/// tells for sure.
pub fn may_be_conflicted(text: &str) -> bool {
    has_markers(text) || text.contains("\n  \"conflicts\": [")
}

/// Whether `text` holds a version control tool's conflict markers.
pub fn has_markers(text: &str) -> bool {
    let mut start = false;
    let mut middle = false;
    for line in text.lines() {
        if line.starts_with("<<<<<<<") {
            start = true;
        } else if start && line.trim_end() == "=======" {
            middle = true;
        } else if middle && line.starts_with(">>>>>>>") {
            return true;
        }
    }
    false
}

/// The versions in text with conflict markers: ours, the base (when the markers carry it) and
/// theirs. `None` when the markers do not pair up.
pub fn split_markers(text: &str) -> Option<(String, Option<String>, String)> {
    #[derive(PartialEq)]
    enum At {
        Both,
        Ours,
        Base,
        Theirs,
    }
    let (mut ours, mut base, mut theirs) = (String::new(), String::new(), String::new());
    let mut has_base = false;
    let mut at = At::Both;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\r', '\n']);
        match at {
            At::Both if bare.starts_with("<<<<<<<") => at = At::Ours,
            At::Ours if bare.starts_with("|||||||") => {
                at = At::Base;
                has_base = true;
            }
            At::Ours | At::Base if bare == "=======" => at = At::Theirs,
            At::Theirs if bare.starts_with(">>>>>>>") => at = At::Both,
            At::Both => {
                ours.push_str(line);
                base.push_str(line);
                theirs.push_str(line);
            }
            At::Ours => ours.push_str(line),
            At::Base => base.push_str(line),
            At::Theirs => theirs.push_str(line),
        }
    }
    (at == At::Both).then_some((ours, has_base.then_some(base), theirs))
}

/// A scene or prefab file with the conflicts a merge left: those it lists, or, for text with
/// conflict markers, those of merging its sides here.
pub fn read_conflicted(text: &str) -> Result<Merged, String> {
    if has_markers(text) {
        let (ours, base, theirs) = split_markers(text).ok_or("the file's conflict markers do not pair up")?;
        return merge(base.as_deref(), &ours, &theirs);
    }
    let file = doc::read_text(text)?;
    let format = file.value.get("format").and_then(Value::as_str).unwrap_or_default();
    if format != doc::FORMAT && format != PREFAB_FORMAT {
        return Err(format!("not a scene or prefab file (format \"{format}\")"));
    }
    Ok(Merged { value: file.value, conflicts: file.conflicts })
}

/// Chooses `side` for the conflicts at `which` (indexes into [`Merged::conflicts`]; all when
/// `None`), and drops them from the list. A choice that would leave the file unreadable (an object
/// inside one deleted, a parent inside its own child) is refused and nothing changes.
pub fn resolve(merged: &Merged, which: Option<&[usize]>, side: Side) -> Result<Merged, String> {
    let count = merged.conflicts.len();
    let chosen: Vec<usize> = match which {
        None => (0..count).collect(),
        Some(list) => {
            if let Some(bad) = list.iter().find(|n| **n >= count) {
                return Err(format!("there is no conflict {bad}: the file has {count}"));
            }
            let mut list = list.to_vec();
            list.sort_unstable();
            list.dedup();
            list
        }
    };
    let mut value = merged.value.clone();
    let mut objects: Vec<ObjectDoc> = serde_json::from_value(value.get("objects").cloned().unwrap_or(json!([]))).map_err(|e| e.to_string())?;
    let mut settings = value.get("settings").cloned().unwrap_or_else(|| json!({}));
    // Values and parents first, so an object moved out of one deleted with them leaves in time.
    let mut order = chosen.clone();
    order.sort_by_key(|n| merged.conflicts[*n].is_object());
    for n in order {
        let conflict = &merged.conflicts[n];
        if side == Side::Ours {
            continue;
        }
        apply(&mut objects, &mut settings, conflict).map_err(|e| format!("conflict {n}: {e}"))?;
    }
    objects = reorder(objects)?;
    if let Some(map) = value.as_object_mut() {
        map.insert("objects".to_owned(), serde_json::to_value(&objects).map_err(|e| e.to_string())?);
        if settings.as_object().is_some_and(|m| !m.is_empty()) {
            map.insert("settings".to_owned(), settings);
        } else {
            map.remove("settings");
        }
        map.insert("version".to_owned(), json!(doc::VERSION));
    }
    check(&value)?;
    let conflicts = merged.conflicts.iter().enumerate().filter(|(n, _)| !chosen.contains(n)).map(|(_, c)| c.clone()).collect();
    Ok(Merged { value, conflicts })
}

/// Makes `conflict` take its other side (theirs) in `objects` and `settings`.
fn apply(objects: &mut Vec<ObjectDoc>, settings: &mut Value, conflict: &Conflict) -> Result<(), String> {
    let Some(id) = conflict.object else {
        return set_at(settings, &conflict.path, conflict.theirs.clone());
    };
    if conflict.is_object() {
        return match (&conflict.ours, &conflict.theirs) {
            // Theirs deleted it: what ours keeps goes.
            (Some(kept), None) => {
                let going: HashSet<StableId> = listed(kept)?.into_iter().map(|o| o.id).collect();
                if let Some(left) = objects.iter().find(|o| !going.contains(&o.id) && o.parent.is_some_and(|p| going.contains(&p))) {
                    return Err(format!("object {} is inside what this deletes; choose where it goes first", left.id));
                }
                objects.retain(|o| !going.contains(&o.id));
                Ok(())
            }
            // Ours deleted it: what theirs keeps comes back.
            (None, Some(kept)) => {
                let coming = listed(kept)?;
                if let Some(here) = coming.iter().find(|o| objects.iter().any(|h| h.id == o.id)) {
                    return Err(format!("object {} is in the file already", here.id));
                }
                let Some(top) = coming.first() else { return Ok(()) };
                if let Some(parent) = top.parent
                    && !objects.iter().any(|o| o.id == parent)
                {
                    return Err(format!("its parent {parent} is not in the file; keep that first"));
                }
                // At its place among its parent's children: before the sibling now there.
                let siblings: Vec<usize> = objects.iter().enumerate().filter(|(_, o)| o.parent == top.parent).map(|(n, _)| n).collect();
                let at = conflict.index.and_then(|i| siblings.get(i).copied()).unwrap_or(objects.len());
                for (offset, object) in coming.into_iter().enumerate() {
                    objects.insert(at + offset, object);
                }
                Ok(())
            }
            _ => Ok(()),
        };
    }
    let at = objects.iter().position(|o| o.id == id).ok_or_else(|| format!("object {id} is no longer in the file"))?;
    match conflict.path.split_first() {
        Some((first, [])) if first == "parent" => {
            let parent: Option<StableId> = match &conflict.theirs {
                None | Some(Value::Null) => None,
                Some(value) => Some(serde_json::from_value(value.clone()).map_err(|e| e.to_string())?),
            };
            if let Some(parent) = parent
                && !objects.iter().any(|o| o.id == parent)
            {
                return Err(format!("its parent there, {parent}, is not in the file"));
            }
            // Last among its new parent's children.
            let mut object = objects.remove(at);
            object.parent = parent;
            objects.push(object);
            Ok(())
        }
        Some((first, [component, rest @ ..])) if first == "components" => {
            let components = &mut objects[at].components;
            if rest.is_empty() {
                match conflict.theirs.clone() {
                    Some(value) => components.insert(component.clone(), value),
                    None => components.remove(component),
                };
                return Ok(());
            }
            let held = components.get_mut(component).ok_or_else(|| format!("object {id} has no \"{component}\" component now"))?;
            set_at(held, rest, conflict.theirs.clone())
        }
        _ => Err(format!("a conflict at \"{}\" is not one this engine makes", conflict.path.join("."))),
    }
}

fn listed(value: &Value) -> Result<Vec<ObjectDoc>, String> {
    serde_json::from_value(value.clone()).map_err(|e| format!("the objects it keeps cannot be read: {e}"))
}

/// Sets (or with `None` removes) the value at `path` inside `value`.
fn set_at(value: &mut Value, path: &[String], to: Option<Value>) -> Result<(), String> {
    let Some((last, steps)) = path.split_last() else {
        *value = to.unwrap_or(Value::Null);
        return Ok(());
    };
    let mut at = value;
    for step in steps {
        at = match at {
            Value::Object(map) => map.entry(step.clone()).or_insert_with(|| json!({})),
            Value::Array(items) => {
                step.parse::<usize>().ok().and_then(|n| items.get_mut(n)).ok_or_else(|| format!("no item {step} at \"{}\"", path.join(".")))?
            }
            _ => return Err(format!("nothing at \"{}\" now", path.join("."))),
        };
    }
    match at {
        Value::Object(map) => {
            match to {
                Some(to) => map.insert(last.clone(), to),
                None => map.remove(last),
            };
            Ok(())
        }
        Value::Array(items) => {
            let slot = last.parse::<usize>().ok().and_then(|n| items.get_mut(n)).ok_or_else(|| format!("no item {last} at \"{}\"", path.join(".")))?;
            *slot = to.unwrap_or(Value::Null);
            Ok(())
        }
        _ => Err(format!("nothing at \"{}\" now", path.join("."))),
    }
}

/// `objects` parents first, siblings in the order they are listed; an object whose parent is not
/// there, or that is inside itself, is refused.
fn reorder(objects: Vec<ObjectDoc>) -> Result<Vec<ObjectDoc>, String> {
    let ids: HashSet<StableId> = objects.iter().map(|o| o.id).collect();
    if ids.len() != objects.len() {
        return Err("an object is listed twice".to_owned());
    }
    let mut children: HashMap<Option<StableId>, Vec<usize>> = HashMap::new();
    for (n, object) in objects.iter().enumerate() {
        if let Some(parent) = object.parent
            && !ids.contains(&parent)
        {
            return Err(format!("object {}'s parent {parent} is not in the file", object.id));
        }
        children.entry(object.parent).or_default().push(n);
    }
    let mut order = Vec::with_capacity(objects.len());
    let mut stack: Vec<usize> = children.get(&None).map(|l| l.iter().rev().copied().collect()).unwrap_or_default();
    while let Some(n) = stack.pop() {
        order.push(n);
        if let Some(list) = children.get(&Some(objects[n].id)) {
            stack.extend(list.iter().rev());
        }
    }
    if order.len() != objects.len() {
        return Err("an object would be inside itself".to_owned());
    }
    let mut slots: Vec<Option<ObjectDoc>> = objects.into_iter().map(Some).collect();
    Ok(order.into_iter().filter_map(|n| slots[n].take()).collect())
}

/// Whether a merged or mended file's JSON opens: as a scene, or a prefab's objects as one.
fn check(value: &Value) -> Result<(), String> {
    let mut scene = value.clone();
    if let Some(map) = scene.as_object_mut() {
        map.insert("format".to_owned(), json!(doc::FORMAT));
    }
    let scene_doc: SceneDoc = serde_json::from_value(scene).map_err(|e| format!("the result cannot be read: {e}"))?;
    crate::Scene::from_doc(&scene_doc).map(|_| ()).map_err(|e| format!("the result does not open: {e}"))
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
