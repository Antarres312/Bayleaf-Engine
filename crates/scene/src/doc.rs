//! Scene file format (`.bscene`): pretty JSON, objects listed parents first in hierarchy order.

use std::collections::BTreeMap;

use bayleaf_core::StableId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const FORMAT: &str = "bayleaf.scene";
/// Version 2 replaced the single `script` component with the `scripts` list; version 3 added
/// `mesh.material`; version 4 added point and spot lights, `directionalLight.shadows` and the
/// `prefab` link; version 5 added `mesh.model` and `sprite.image`; version 6 added the `environment`
/// component; version 7 added `environment.fogDistance`, `spotLight.shadows`, `pointLight.shadows` and prefab overrides; version 8
/// added `rigidBody` and `collider`; version 9 added
/// `characterBody`; version 10 added `playerControl`; version 11
/// added `gameRules` and `playerStart`; version 12 added `inputMap`; version 13 added `joint`; version 14 added
/// `audioSource`; version 15 added `streamedArea`; version 16 lets
/// script properties be true/false, three numbers or text; version 17 added the scene's `settings` (its lighting
/// asset), into which opening an older scene moves its Environment component; version 18 added the
/// post-processing asset a scene's settings and a camera may name; version 19 added `particleEmitter`;
/// version 20 added `interface`; version 21 interfaces in the world (`space`, `size`, `pointsPerUnit`,
/// `faceCamera`); version 22 particles from a mesh's surface and size and colour curves (`sizeKeys`,
/// `colorKeys`); version 23 the Model Animation component (`modelAnimation`); version 24 list and map script properties
/// (`{"list": [...]}`, `{"map": {...}}`); version 25 the Keyframe Animation component (`keyframeAnimation`); version 26
/// skeletal animation (`modelAnimation.states`, `rootMotion`, `rootJoint` and `events`, and `followJoint`); version 27 a
/// sprite's draw order (`sprite.layer`, `order`, `overlay`); version 28 a camera's pixels per unit
/// (`camera.pixelsPerUnit`); version 29 2D physics (`rigidBody2d`, `collider2d`) and where a collider's centre is
/// (`collider.offset`); version 30 the Effects Area (`effectsArea`); version 31 the Joint 2D
/// (`joint2d`); version 32 the Light 2D (`light2d`); version 33 the Tile Map (`tileMap`); version 34
/// the Sprite Animation (`spriteAnimation`); version 35 a mesh's shading (`mesh.shading`); version 36 where a
/// Particle Emitter's particles draw among sprites (`particleEmitter.layer`, `order`); version 37 an object's
/// layer (`layer`); version 38 colliders shaped by a model (`collider.shape` `mesh` and `convex`,
/// `collider.model`); version 39 the flat plane collider (`collider.shape` `plane`, `collider.plane`); version 40
/// the Character 2D (`characterBody2d`); version 41 the node of a model a mesh draws (`mesh.node`);
/// version 42 the node of its model a collider takes its shape from (`collider.node`); version 43
/// a mesh's own morph target weights (`mesh.morphs`); version 44 a sprite's normal map (`sprite.normal`); version 45 the Baked Light Area (`bakedLightArea`); version 46 the Decal (`decal`); version 47 particles on the GPU (`particleEmitter.onGpu`); version 48 still meshes (`mesh.still`); version 49 a character's gravity scale and fall speed limit (`characterBody.gravityScale`, `maxFallSpeed`, and the same on `characterBody2d`); version 50 the Behaviour Tree (`behaviourTree`); version 51 navigation (`navigationArea`, `navigationAgent`, `navigationLink`); version 52 the Terrain and the Scatter (`terrain`, `scatter`); version 53 the content packs a scene needs (`settings.packs`); version 54 a mesh draws only its model (`mesh.shape` and a Scatter layer's `shape` are gone: opening an older scene names the shape's file in the project's `shapes` folder as the model, `shapes/Cube.glb` and so on, where it had none); version 55 splines (`spline`, `followSpline`, `spreadAlongSpline`); version 56 tile map layers, grids and ruled tiles (`tileMap.tileLayers`, each with its own cells, and `tileMap.grid`: an older map's `cells` read as its one layer); version 57 2D drawing and physics, further: one-way 2D colliders (`collider2d.oneWay`, `oneWayAngle`), sprites cut in nine and showing a part of their image (`sprite.slices`, `region`) and shadows from 2D shapes (`light2d.shadows`, `shadowCaster2d`); version 58 a Terrain layer's normal map (`terrain.layers[].normal`) and a Scatter layer's wind, far cards and collision (`scatter.layers[].wind`, `cardDistance`, `cardImage`, `collisionRadius`); version 59 navigation further: the Navigation Obstacle (`navigationObstacle`), and a Navigation Area seen from the side (`sideView`, `jumpHeight`, `jumpDistance`); version 60 splines further and 2D materials: a spline point's handle mode and roll (`spline.points[].mode`, `roll`), the Bend Along Spline (`bendAlongSpline`), a sprite's material (`sprite.material`).
/// Version 61 not used; version 62 the way the surface faced under
/// a Scatter's things painted onto surfaces, which they lean with (`scatter.paintedUp`); version 63
/// 2D further: a Shadow Caster 2D's opacity (`shadowCaster2d.opacity`, also on Tile Maps, which cast
/// from their solid tiles), a Light 2D's size for soft shadows (`light2d.size`) and staggered
/// isometric Tile Maps (`tileMap.grid` `isometricStaggered`); version 64 save games: the Saved
/// Object (`savedObject`), which marks what a save keeps of an object; version 65 cutscenes: the
/// Cutscene Player (`cutscenePlayer`) and the Frame Target (`frameTarget`); version 66 animation,
/// further: clips shared from other models (`modelAnimation.clipsFrom`), the Inverse Kinematics
/// (`inverseKinematics`), and bodies for a model's skeleton (`skeletonBodies`, `boneBody`);
/// version 67 sound groups and areas: the group an Audio Source plays into (`audioSource.group`,
/// Effects in older scenes) and the Sound Area (`soundArea`); version 68 not used; version 69
/// prefab variants: a prefab file (`.bprefab`, written in this format) may name the `base` it is
/// made from and keep only its `changes` instead of `objects`; version 70 text in the world: the
/// Text Label (`textLabel`); versions 71 and 72 not used here; version 73 a tile layer's own draw
/// depth among sprites (`tileMap.tileLayers[].depth`, `{layer, order}`); version 74 a prefab variant's
/// own order of a parent's children (`changes.order`); version 75 light maps: a Baked Light Area's
/// light map detail (`bakedLightArea.lightMapDetail`, 0 in older scenes); version 76 not used
/// here; version 77 Scene view cameras kept under names (`settings.views`); versions 78 and 79 not used
/// here; version 80 the Reflection Volume (`reflectionVolume`); version 81 the Flat Mirror (`flatMirror`);
/// version 82 files that merge (see [`file_text`]): objects listed by id, each with its place among its
/// parent's children (`order`, left out when 0) and without `parent` when it has none, short lists of
/// numbers on one line, and the conflicts a merge left (`conflicts`, `crate::merge`); version 83 the
/// Camera Picture (`cameraPicture`), and sprites showing one (`sprite.image` naming a `.bpicture`);
/// version 84 a mesh's own values of its material's properties (`mesh.materialValues`); version 85
/// objects switched off (`active`: `false`; older files' objects are all on).
/// Older files still load.
pub const VERSION: u32 = 85;
/// The first version whose files list objects by id, each with its `order` among its siblings.
pub const BY_ID: u32 = 82;
pub const EXTENSION: &str = "bscene";

/// Whole scene as plain data. Also used for undo snapshots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneDoc {
    pub format: String,
    pub version: u32,
    /// The scene's own settings (version 17).
    #[serde(default, skip_serializing_if = "crate::lighting::SceneSettings::is_default")]
    pub settings: crate::lighting::SceneSettings,
    pub objects: Vec<ObjectDoc>,
}

/// One object. Its position among its siblings is its order in [`SceneDoc::objects`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectDoc {
    pub id: StableId,
    #[serde(default)]
    pub parent: Option<StableId>,
    pub components: BTreeMap<String, Value>,
}

impl SceneDoc {
    /// The scene as its file holds it ([`file_text`]).
    pub fn to_text(&self) -> String {
        file_text(&serde_json::to_value(self).unwrap_or(Value::Null), &[])
    }
}

/// A scene or prefab file read: its JSON with the objects listed parents first, in hierarchy order
/// and without `order` (as [`SceneDoc::objects`] keeps them), and the conflicts a merge left in it.
#[derive(Clone, Debug, PartialEq)]
pub struct FileValue {
    pub value: Value,
    pub conflicts: Vec<crate::merge::Conflict>,
}

/// Reads a scene or prefab file. Files of version [`BY_ID`] and later list their objects by id and
/// are put back in hierarchy order here; older files keep the order they were written in, parents
/// first, which loading checks. Text with a version control tool's conflict markers is refused
/// ([`crate::merge::has_markers`] finds them; `crate::merge::read_conflicted` reads such a file).
pub fn read_text(text: &str) -> Result<FileValue, String> {
    let mut value: Value = serde_json::from_str(text).map_err(|e| {
        if crate::merge::has_markers(text) { "the file holds a merge's conflict markers; mend its conflicts first".to_owned() } else { e.to_string() }
    })?;
    let conflicts = match value.as_object_mut().and_then(|map| map.remove("conflicts")) {
        Some(list) => serde_json::from_value(list).map_err(|e| format!("conflicts: {e}"))?,
        None => Vec::new(),
    };
    let version = value.get("version").and_then(Value::as_u64).unwrap_or(0);
    if version >= u64::from(BY_ID)
        && let Some(Value::Array(objects)) = value.get_mut("objects")
    {
        *objects = in_hierarchy_order(std::mem::take(objects))?;
    }
    Ok(FileValue { value, conflicts })
}

/// A scene's or prefab's JSON (objects parents first, in hierarchy order) as its file holds it:
/// the objects listed by id, so objects two people add land in different places of the file; each
/// with its place among its parent's children (`order`, left out when 0) and without `parent` when it
/// has none; then the `conflicts` a merge left, when there are any. Keys come in a fixed order and
/// short lists of numbers (positions, colours) on one line, so saving an unchanged scene writes the
/// same bytes and a change touches the lines of what changed.
pub fn file_text(value: &Value, conflicts: &[crate::merge::Conflict]) -> String {
    let mut value = value.clone();
    if let Some(map) = value.as_object_mut() {
        if let Some(Value::Array(objects)) = map.get_mut("objects") {
            *objects = by_id(objects);
        }
        if !conflicts.is_empty() {
            map.insert("conflicts".to_owned(), serde_json::to_value(conflicts).unwrap_or(Value::Null));
        }
    }
    let mut out = String::new();
    write_value(&mut out, &value, 0, Keys::Top);
    out.push('\n');
    out
}

/// `objects` (parents first, in hierarchy order) as a file lists them: by id, each with its
/// `order` among its siblings.
fn by_id(objects: &[Value]) -> Vec<Value> {
    let mut counts: std::collections::HashMap<Option<String>, u64> = std::collections::HashMap::new();
    let mut listed: Vec<Value> = objects
        .iter()
        .map(|object| {
            let mut object = object.clone();
            if let Some(map) = object.as_object_mut() {
                let parent = map.get("parent").and_then(Value::as_str).map(str::to_owned);
                let count = counts.entry(parent.clone()).or_insert(0);
                if *count > 0 {
                    map.insert("order".to_owned(), Value::from(*count));
                }
                *count += 1;
                if parent.is_none() {
                    map.remove("parent");
                }
            }
            object
        })
        .collect();
    listed.sort_by(|a, b| a.get("id").and_then(Value::as_str).cmp(&b.get("id").and_then(Value::as_str)));
    listed
}

/// Objects listed by id with their `order` (a file of version [`BY_ID`] or later) back in
/// hierarchy order, parents first, without `order`. Siblings of the same `order` (two added at the
/// same place on two branches) follow the file's order, which is by id.
fn in_hierarchy_order(objects: Vec<Value>) -> Result<Vec<Value>, String> {
    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    let mut places: Vec<(Option<String>, u64)> = Vec::with_capacity(objects.len());
    let mut objects = objects;
    for (index, object) in objects.iter_mut().enumerate() {
        let Some(map) = object.as_object_mut() else { return Err(format!("object {index} is not a set of fields")) };
        let id = map.get("id").and_then(Value::as_str).ok_or_else(|| format!("object {index} has no id"))?.to_owned();
        let parent = match map.get("parent") {
            None | Some(Value::Null) => None,
            Some(Value::String(parent)) => Some(parent.clone()),
            Some(_) => return Err(format!("object {id}'s parent is not an id")),
        };
        if !map.contains_key("parent") {
            map.insert("parent".to_owned(), Value::Null);
        }
        let order = match map.remove("order") {
            None => 0,
            Some(order) => order.as_u64().ok_or_else(|| format!("object {id}'s order is not a whole number"))?,
        };
        if ids.insert(id.clone(), index).is_some() {
            return Err(format!("object {id} appears twice"));
        }
        places.push((parent, order));
    }
    let mut children: BTreeMap<Option<&str>, Vec<(u64, usize)>> = BTreeMap::new();
    for (index, (parent, order)) in places.iter().enumerate() {
        if let Some(parent) = parent
            && !ids.contains_key(parent)
        {
            let id = objects[index].get("id").and_then(Value::as_str).unwrap_or_default();
            return Err(format!("object {id}'s parent {parent} is not in the file"));
        }
        children.entry(parent.as_deref()).or_default().push((*order, index));
    }
    for list in children.values_mut() {
        list.sort_unstable();
    }
    let mut ordered = Vec::with_capacity(objects.len());
    let mut stack: Vec<usize> = children.get(&None).map(|list| list.iter().rev().map(|(_, index)| *index).collect()).unwrap_or_default();
    let mut taken = vec![false; objects.len()];
    while let Some(index) = stack.pop() {
        if std::mem::replace(&mut taken[index], true) {
            continue;
        }
        ordered.push(index);
        let id = objects[index].get("id").and_then(Value::as_str).unwrap_or_default();
        if let Some(list) = children.get(&Some(id)) {
            stack.extend(list.iter().rev().map(|(_, index)| *index));
        }
    }
    if let Some(index) = taken.iter().position(|taken| !taken) {
        let id = objects[index].get("id").and_then(Value::as_str).unwrap_or_default();
        return Err(format!("object {id} is inside itself"));
    }
    let mut slots: Vec<Option<Value>> = objects.into_iter().map(Some).collect();
    Ok(ordered.into_iter().filter_map(|index| slots[index].take()).collect())
}

/// Which keys of a set of fields come first in a file, in this order; the rest follow by name.
#[derive(Clone, Copy)]
enum Keys {
    Top,
    Object,
    Changes,
    Conflict,
    Plain,
}

impl Keys {
    fn first(self) -> &'static [&'static str] {
        match self {
            Keys::Top => &["format", "version", "base", "settings", "objects", "changes", "conflicts"],
            Keys::Object => &["id", "parent", "order", "components"],
            Keys::Conflict => &["object", "path", "baseUnknown", "base", "ours", "theirs", "index"],
            Keys::Changes | Keys::Plain => &[],
        }
    }

    /// The keys of the value under `key`, and of the items when it is a list.
    fn under(self, key: &str) -> Keys {
        match (self, key) {
            (Keys::Top, "objects") | (Keys::Changes, "added") => Keys::Object,
            (Keys::Top, "changes") => Keys::Changes,
            (Keys::Top, "conflicts") => Keys::Conflict,
            (Keys::Conflict, "base" | "ours" | "theirs") => Keys::Object,
            _ => Keys::Plain,
        }
    }
}

/// Lists this short of numbers, true/false or nothing are written on one line.
const ONE_LINE: usize = 4;

fn write_value(out: &mut String, value: &Value, indent: usize, keys: Keys) {
    let pad = |out: &mut String, depth: usize| out.extend(std::iter::repeat_n("  ", depth));
    match value {
        Value::Array(items) if items.is_empty() => out.push_str("[]"),
        Value::Array(items) if items.len() <= ONE_LINE && items.iter().all(|i| matches!(i, Value::Number(_) | Value::Bool(_) | Value::Null)) => {
            out.push('[');
            for (n, item) in items.iter().enumerate() {
                if n > 0 {
                    out.push_str(", ");
                }
                write_value(out, item, indent, keys);
            }
            out.push(']');
        }
        Value::Array(items) => {
            out.push_str("[\n");
            for (n, item) in items.iter().enumerate() {
                pad(out, indent + 1);
                write_value(out, item, indent + 1, keys);
                out.push_str(if n + 1 < items.len() { ",\n" } else { "\n" });
            }
            pad(out, indent);
            out.push(']');
        }
        Value::Object(map) if map.is_empty() => out.push_str("{}"),
        Value::Object(map) => {
            let first = keys.first();
            let mut ordered: Vec<(&String, &Value)> = first.iter().filter_map(|k| map.get_key_value(*k)).collect();
            ordered.extend(map.iter().filter(|(k, _)| !first.contains(&k.as_str())));
            out.push_str("{\n");
            for (n, (key, item)) in ordered.iter().enumerate() {
                pad(out, indent + 1);
                out.push_str(&Value::String((*key).clone()).to_string());
                out.push_str(": ");
                write_value(out, item, indent + 1, keys.under(key));
                out.push_str(if n + 1 < ordered.len() { ",\n" } else { "\n" });
            }
            pad(out, indent);
            out.push('}');
        }
        Value::Number(number) => out.push_str(&number_text(number)),
        other => out.push_str(&other.to_string()),
    }
}

/// `number` as a file writes it. Components keep most numbers as `f32`, which reach JSON as the
/// `f64` of the same value (`1.8` as `1.7999999523162842`); such a number is written as the
/// shortest text that reads back to the same `f32`, when that is shorter. A number no `f32` holds
/// exactly is written as it is.
fn number_text(number: &serde_json::Number) -> String {
    let text = number.to_string();
    let Some(wide) = number.as_f64().filter(|_| number.is_f64()) else { return text };
    // Narrowed only to check: a value an f32 does not hold exactly is written as it is.
    let narrow = wide as f32;
    if f64::from(narrow) != wide {
        return text;
    }
    // Debug gives the shortest text that reads back to the same f32, with `.0` or an exponent.
    let short = format!("{narrow:?}");
    if short.len() < text.len() && short.parse::<f32>().is_ok_and(|read| read == narrow) { short } else { text }
}
