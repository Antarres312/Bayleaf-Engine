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
/// here; version 80 the Reflection Volume (`reflectionVolume`); version 81 the Flat Mirror (`flatMirror`).
/// Older files still load.
pub const VERSION: u32 = 81;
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
