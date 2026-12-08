//! A model placed as objects: one object for each node of a glTF file, with its name, its place
//! in the hierarchy and its transform, a node with triangles drawing them through its Mesh. The
//! objects are a copy linked to the model file as to a prefab (`prefab.source` names the model),
//! so exporting the file again updates them and keeps what was changed in the editor; changes are
//! matched to the nodes by name, so nodes added or removed in the file do not move them.
//!
//! A node's custom properties (glTF `extras`, which Blender writes from an object's custom
//! properties) set it up, by the convention in `docs/automation.md`: a collider, a rigid body,
//! tags, a prefab copy placed there and a script with its property values. A node named with
//! `_collider` at the end is a collider only, drawn nowhere.

use std::collections::BTreeMap;
use std::path::Path;

use bayleaf_core::StableId;
use bayleaf_core::math::{EulerRot, Quat};
use bayleaf_render::assets::{ModelCamera, ModelLight, ModelLightKind, ModelNode};
use bayleaf_scene::components::SceneComponent;
use bayleaf_scene::components::{BodyKind, Collider, ColliderShape, PropertyValue, RigidBody, ScriptRef, Scripts, Tags};
use bayleaf_scene::doc::ObjectDoc;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, Session};

/// Whether a copy's source is a model file (placed as objects) rather than a `.bprefab` file.
pub(crate) fn is_model(source: &str) -> bool {
    Path::new(source).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("glb") || e.eq_ignore_ascii_case("gltf"))
}

/// The objects model `source` (as scenes name it) is placed as: a root named after the file, and
/// under it each node, as a prefab file holds its objects. What of the nodes' custom properties
/// could not be used is said in `notes`.
pub(crate) fn objects(session: &Session, source: &str, notes: &mut Vec<String>) -> Result<Vec<ObjectDoc>, CommandError> {
    let path = session.allowed(&session.script_dir().join(source), Access::Read)?;
    let nodes = bayleaf_render::assets::model_nodes(&path).map_err(|e| CommandError::Said(crate::msg!("{e}", e = e)))?;
    let id = |index: usize| StableId::from_u128(index as u128 + 1);
    let root_name = path.file_stem().map_or_else(|| "Model".to_owned(), |s| s.to_string_lossy().into_owned());
    let mut prefabs = Vec::new();
    let mut docs = vec![ObjectDoc {
        id: id(0),
        parent: None,
        components: BTreeMap::from([
            ("name".to_owned(), json!(root_name)),
            ("transform".to_owned(), json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]})),
        ]),
    }];
    for (index, node) in nodes.iter().enumerate() {
        let (rx, ry, rz) = Quat::from_array(node.rotation).to_euler(EulerRot::XYZ);
        let zero = |v: f32| if v == 0.0 { 0.0 } else { v };
        let rotation = [rx, ry, rz].map(|a| zero(a.to_degrees()));
        let mut components = BTreeMap::from([
            ("name".to_owned(), json!(node.name)),
            (
                "transform".to_owned(),
                json!({
                    "position": node.translation.map(zero),
                    "rotation": rotation,
                    "scale": node.scale.map(zero),
                }),
            ),
        ]);
        if node.mesh {
            // White and plain: the model's own material colours and finishes it.
            components
                .insert("mesh".to_owned(), json!({"shape": "cube", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": source, "node": node.name}));
        }
        if let Some(light) = &node.light {
            let (name, value) = light_component(light);
            components.insert(name.to_owned(), value);
        }
        if let Some(camera) = node.camera {
            components.insert("camera".to_owned(), camera_component(camera));
        }
        if let Some(prefab) = properties(&path, source, node, &mut components, notes) {
            prefabs.push((id(index + 1), prefab));
        }
        docs.push(ObjectDoc { id: id(index + 1), parent: Some(node.parent.map_or(id(0), |p| id(p + 1))), components });
    }
    // Prefab copies the properties place, each under its node, with ids after the nodes'.
    for (parent, prefab) in prefabs {
        let objects = match crate::prefab_cmds::read_prefab(session, &prefab) {
            Ok(objects) => objects,
            Err(e) => {
                notes.push(format!(
                    "{}: prefab {prefab}: {e}",
                    docs.iter().find(|d| d.id == parent).map_or("", |d| d.components["name"].as_str().unwrap_or_default())
                ));
                continue;
            }
        };
        let first = docs.len();
        let ids: std::collections::HashMap<StableId, StableId> = objects.iter().enumerate().map(|(i, o)| (o.id, id(first + i))).collect();
        for (i, mut object) in objects.into_iter().enumerate() {
            object.id = id(first + i);
            object.parent = Some(object.parent.and_then(|p| ids.get(&p).copied()).unwrap_or(parent));
            if i == 0 {
                object.components.insert("prefab".to_owned(), json!({"source": prefab}));
            }
            docs.push(object);
        }
    }
    Ok(docs)
}

/// The custom property keys the engine reads; with a `script`, every other key is one of its
/// property values.
const KEYS: [&str; 9] = ["collider", "trigger", "friction", "restitution", "body", "mass", "tags", "prefab", "script"];

/// Whether a node is a collider only, drawn nowhere: its name ends with `_collider` (before the
/// `.001` Blender adds to a repeated name).
fn collider_only(name: &str) -> bool {
    let base = name.rsplit_once('.').filter(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).map_or(name, |(base, _)| base);
    base.to_ascii_lowercase().ends_with("_collider")
}

/// A property as on or off: true, a number other than 0, or "true", "yes", "on".
fn truthy(value: &Value) -> bool {
    match value {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
        Value::String(s) => matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "yes" | "on" | "1"),
        _ => false,
    }
}

/// Node `node`'s custom properties as its components (see [`KEYS`]); returns the prefab to place
/// under it.
fn properties(path: &Path, source: &str, node: &ModelNode, components: &mut BTreeMap<String, Value>, notes: &mut Vec<String>) -> Option<String> {
    let props = &node.properties;
    let name = &node.name;
    let mut note = |what: String| notes.push(format!("{name}: {what}"));
    let number = |key: &str| props.get(key).and_then(Value::as_f64).map(|n| n as f32);
    let only = collider_only(name);

    let shape = props.get("collider").map(|v| v.as_str().unwrap_or_default().trim().to_ascii_lowercase());
    let trigger = props.get("trigger").is_some_and(truthy);
    if shape.is_some() || only || trigger {
        let mut collider = Collider { trigger, ..Collider::default() };
        collider.shape = match shape.as_deref() {
            Some("box") => ColliderShape::Box,
            Some("sphere") => ColliderShape::Sphere,
            Some("capsule") => ColliderShape::Capsule,
            Some("convex") => ColliderShape::Convex,
            Some("mesh") => ColliderShape::Mesh,
            None if only && node.mesh => ColliderShape::Mesh,
            None => ColliderShape::Box,
            Some(other) => {
                note(format!("collider \"{other}\" is not a shape (box, sphere, capsule, convex or mesh); a box is used"));
                ColliderShape::Box
            }
        };
        if let Some(friction) = number("friction") {
            collider.friction = friction;
        }
        if let Some(restitution) = number("restitution") {
            collider.restitution = restitution;
        }
        if collider.shape.from_model() && !node.mesh {
            note("a collider shaped by its triangles needs triangles; a box is used".to_owned());
            collider.shape = ColliderShape::Box;
        }
        if collider.shape.from_model() && only {
            // Drawn nowhere, so the collider names the node itself.
            collider.model = source.to_owned();
            collider.node = name.clone();
        } else if !collider.shape.from_model() && node.mesh {
            fit(&mut collider, path, name);
        }
        match collider.validate() {
            Ok(()) => {
                components.insert(Collider::NAME.to_owned(), serde_json::to_value(&collider).unwrap_or_default());
            }
            Err(e) => note(format!("collider: {e}")),
        }
    }
    if only {
        components.remove("mesh");
    }

    if let Some(kind) = props.get("body") {
        let kind = match kind.as_str().unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "dynamic" => Some(BodyKind::Dynamic),
            "kinematic" => Some(BodyKind::Kinematic),
            "static" => Some(BodyKind::Static),
            other => {
                note(format!("body \"{other}\" is not dynamic, kinematic or static"));
                None
            }
        };
        if let Some(kind) = kind {
            let body = RigidBody { kind, mass: number("mass").unwrap_or(1.0), ..RigidBody::default() };
            match body.validate() {
                Ok(()) => {
                    components.insert(RigidBody::NAME.to_owned(), serde_json::to_value(&body).unwrap_or_default());
                }
                Err(e) => note(format!("body: {e}")),
            }
        }
    }

    if let Some(tags) = props.get("tags") {
        let list: Vec<String> = match tags {
            Value::String(text) => text.split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned).collect(),
            Value::Array(items) => items.iter().filter_map(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned).collect(),
            _ => Vec::new(),
        };
        if list.is_empty() {
            note("tags are text, the tags split by commas".to_owned());
        } else {
            components.insert(Tags::NAME.to_owned(), json!(list));
        }
    }

    if let Some(script) = props.get("script") {
        let module = script.as_str().unwrap_or_default().trim().to_owned();
        let mut values = BTreeMap::new();
        for (key, value) in props.iter().filter(|(k, _)| !KEYS.contains(&k.as_str())) {
            match serde_json::from_value::<PropertyValue>(value.clone()) {
                Ok(value) => {
                    values.insert(key.clone(), value);
                }
                Err(_) => note(format!("{key} is not a value a script property can have")),
            }
        }
        let scripts = Scripts(vec![ScriptRef { module, properties: values }]);
        match scripts.validate() {
            Ok(()) => {
                components.insert(Scripts::NAME.to_owned(), serde_json::to_value(&scripts).unwrap_or_default());
            }
            Err(e) => note(format!("script: {e}")),
        }
    } else {
        for key in props.keys().filter(|k| !KEYS.contains(&k.as_str())) {
            note(format!("{key} is not a property the engine reads (without a script)"));
        }
    }

    let prefab = props.get("prefab").map(|p| p.as_str().unwrap_or_default().trim().to_owned());
    match prefab {
        Some(prefab) if Path::new(&prefab).extension().is_some_and(|e| e.eq_ignore_ascii_case("bprefab")) => Some(prefab),
        Some(prefab) => {
            note(format!("prefab \"{prefab}\" is not a .bprefab file"));
            None
        }
        None => None,
    }
}

/// A box, sphere or capsule collider around node `name`'s triangles.
fn fit(collider: &mut Collider, path: &Path, name: &str) {
    let Ok(mesh) = bayleaf_render::assets::load_model_node(path, name) else { return };
    let (min, max) = (glam_vec(mesh.min), glam_vec(mesh.max));
    let (centre, size) = ((min + max) * 0.5, (max - min).max(bayleaf_core::math::Vec3::splat(0.01)));
    collider.offset = centre.to_array();
    collider.size = match collider.shape {
        ColliderShape::Sphere => [size.max_element(); 3],
        ColliderShape::Capsule => {
            let across = size.x.max(size.z);
            [across, size.y.max(across), across]
        }
        _ => size.to_array(),
    };
}

fn glam_vec(v: [f32; 3]) -> bayleaf_core::math::Vec3 {
    bayleaf_core::math::Vec3::from_array(v)
}

/// A model's light as the engine's component: its name and value.
fn light_component(light: &ModelLight) -> (&'static str, Value) {
    let (color, intensity, range) = (light.color, light.intensity, light.range);
    match light.kind {
        // The first sun casts shadows, as a new Directional Light does.
        ModelLightKind::Sun => ("directionalLight", json!({"color": color, "intensity": intensity, "shadows": true})),
        ModelLightKind::Point => ("pointLight", json!({"color": color, "intensity": intensity, "range": range, "shadows": false})),
        ModelLightKind::Spot { angle, softness } => (
            "spotLight",
            json!({"color": color, "intensity": intensity, "range": range, "angle": angle.clamp(1.0, 179.0), "softness": softness.clamp(0.0, 1.0), "shadows": false}),
        ),
    }
}

/// A model's camera as the engine's Camera component.
fn camera_component(camera: ModelCamera) -> Value {
    match camera {
        ModelCamera::Perspective { fov, near, far } => {
            let near = near.max(1e-4);
            json!({"projection": "perspective", "fov": fov.clamp(1.0, 179.0), "size": 5.0, "near": near, "far": far.unwrap_or(1000.0_f32.max(near * 2.0))})
        }
        ModelCamera::Orthographic { size, near, far } => {
            let near = near.max(1e-4);
            json!({"projection": "orthographic", "fov": 60.0, "size": size, "near": near, "far": far.max(near * 2.0)})
        }
    }
}

/// Object `id`'s names from below copy `root` down to it ("Tower/Sails"), which finds the same
/// node again after the file changes.
pub(crate) fn name_path(scene: &bayleaf_scene::Scene, root: StableId, id: StableId) -> String {
    let mut names = Vec::new();
    let mut at = Some(id);
    while let Some(object) = at.filter(|o| *o != root) {
        names.push(scene.name(object).unwrap_or_default().to_owned());
        at = scene.parent(object);
    }
    names.reverse();
    names.join("/")
}

/// The params `scene.file.place` gives the objects' root: placed at `position`.
pub(crate) fn place_root(session: &mut Session, id: StableId, position: Option<[f64; 3]>) -> Result<(), CommandError> {
    if let Some(position) = position {
        let mut transform: Value = session.scene.component(id, "transform")?;
        transform["position"] = json!(position);
        session.scene.set_component(id, "transform", transform)?;
    }
    Ok(())
}
