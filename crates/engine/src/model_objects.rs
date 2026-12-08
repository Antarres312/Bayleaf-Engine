//! A model placed as objects: one object for each node of a glTF file, with its name, its place
//! in the hierarchy and its transform, a node with triangles drawing them through its Mesh. The
//! objects are a copy linked to the model file as to a prefab (`prefab.source` names the model),
//! so exporting the file again updates them and keeps what was changed in the editor; changes are
//! matched to the nodes by name, so nodes added or removed in the file do not move them.

use std::collections::BTreeMap;
use std::path::Path;

use bayleaf_core::StableId;
use bayleaf_core::math::{EulerRot, Quat};
use bayleaf_render::assets::{ModelCamera, ModelLight, ModelLightKind};
use bayleaf_scene::doc::ObjectDoc;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, Session};

/// Whether a copy's source is a model file (placed as objects) rather than a `.bprefab` file.
pub(crate) fn is_model(source: &str) -> bool {
    Path::new(source).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("glb") || e.eq_ignore_ascii_case("gltf"))
}

/// The objects model `source` (as scenes name it) is placed as: a root named after the file, and
/// under it each node, as a prefab file holds its objects.
pub(crate) fn objects(session: &Session, source: &str) -> Result<Vec<ObjectDoc>, CommandError> {
    let path = session.allowed(&session.script_dir().join(source), Access::Read)?;
    let nodes = bayleaf_render::assets::model_nodes(&path).map_err(|e| CommandError::Said(crate::msg!("{e}", e = e)))?;
    let id = |index: usize| StableId::from_u128(index as u128 + 1);
    let root_name = path.file_stem().map_or_else(|| "Model".to_owned(), |s| s.to_string_lossy().into_owned());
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
        docs.push(ObjectDoc { id: id(index + 1), parent: Some(node.parent.map_or(id(0), |p| id(p + 1))), components });
    }
    Ok(docs)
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
