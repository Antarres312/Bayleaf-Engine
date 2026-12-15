//! Splines (`docs/roadmap.md`, M15): the components a scene stores. A Spline is a curve of points
//! with handles in its object's own space; a Follow Spline moves its object along one in play mode,
//! a Spread Along Spline draws copies of a model or a prefab along one, and a Bend Along Spline
//! bends a model to follow one. Measuring, sampling and drawing them are the splines module's (the
//! engine's `splines` feature, crate `bayleaf-spline`). Without the module the components stay as
//! written and do nothing.

use serde::{Deserialize, Serialize};

use crate::components::{SceneComponent, file_field};

/// Most points a Spline keeps.
pub const MAX_POINTS: usize = 4096;
/// Farthest a point or the end of a handle may be from the object's origin, each way.
pub const MAX_COORDINATE: f64 = 1.0e7;
/// Most copies one Spread Along Spline places.
pub const MAX_COPIES: usize = 10_000;
/// Fastest a Follow Spline goes, in world units a second either way.
pub const MAX_SPEED: f32 = 100_000.0;
/// The model a new Spread Along Spline places.
pub const DEFAULT_MODEL: &str = "shapes/Cube.glb";
/// Most a point's roll turns either way, in degrees (ten turns).
pub const MAX_ROLL: f64 = 3600.0;

/// How a Spline point's handles move (scene version 60).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HandleMode {
    /// The handles point a third of the way to the neighbouring points and follow them, so the
    /// spline runs in straight lines into a sharp corner there.
    Corner,
    /// The handles stay on one line, opposite each other, so the spline passes through smoothly;
    /// moving one turns the other.
    #[default]
    Smooth,
    /// Each handle moves alone, so the spline may bend sharply there.
    Free,
}

impl HandleMode {
    pub const NAMES: &'static [&'static str] = &["corner", "smooth", "free"];
    pub const ALL: [Self; 3] = [Self::Corner, Self::Smooth, Self::Free];

    /// Its name as stored and as the commands take it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Corner => "corner",
            Self::Smooth => "smooth",
            Self::Free => "free",
        }
    }

    /// Its name as the editor shows it (English; the editor translates it).
    pub fn label(self) -> &'static str {
        match self {
            Self::Corner => "Corner",
            Self::Smooth => "Smooth",
            Self::Free => "Free",
        }
    }

    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// One point of a Spline: where it is and its two handles, as offsets from it, in the object's own
/// space. The segment arriving at the point is pulled toward `in`, the one leaving toward `out`.
/// `mode` says how the handles move and `roll` turns the spline's up about its direction there
/// (scene version 60; older points are smooth and unrolled).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplinePoint {
    pub position: [f64; 3],
    #[serde(rename = "in")]
    pub in_handle: [f64; 3],
    #[serde(rename = "out")]
    pub out_handle: [f64; 3],
    #[serde(default, skip_serializing_if = "HandleMode::is_default")]
    pub mode: HandleMode,
    /// Degrees the up turns about the way the spline runs: above 0 it leans to the right of it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub roll: f64,
}

impl SplinePoint {
    /// A smooth point without a roll.
    pub fn new(position: [f64; 3], in_handle: [f64; 3], out_handle: [f64; 3]) -> Self {
        Self { position, in_handle, out_handle, mode: HandleMode::Smooth, roll: 0.0 }
    }

    /// Whether every coordinate is finite and the point and its handles' ends are within
    /// [`MAX_COORDINATE`] of the origin, and the roll is a finite number within [`MAX_ROLL`].
    pub fn is_valid(&self) -> bool {
        let fine = |v: &[f64; 3]| v.iter().all(|c| c.is_finite() && c.abs() <= MAX_COORDINATE);
        let end = |h: &[f64; 3]| [self.position[0] + h[0], self.position[1] + h[1], self.position[2] + h[2]];
        let roll = self.roll.is_finite() && self.roll.abs() <= MAX_ROLL;
        roll && fine(&self.position) && fine(&self.in_handle) && fine(&self.out_handle) && fine(&end(&self.in_handle)) && fine(&end(&self.out_handle))
    }
}

/// A curve through its points in order, back to the first when `closed`: roads, rails, fences and
/// paths for things to follow. Each pair of points is joined by a cubic Bezier segment pulled by
/// their handles. Edited in the Scene view and by the `spline.*` commands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Spline {
    pub points: Vec<SplinePoint>,
    pub closed: bool,
}

impl Default for Spline {
    fn default() -> Self {
        Self {
            points: vec![
                SplinePoint::new([-2.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [1.0, 0.0, 1.0]),
                SplinePoint::new([2.0, 0.0, 0.0], [-1.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            ],
            closed: false,
        }
    }
}

impl SceneComponent for Spline {
    const NAME: &'static str = "spline";
    const LABEL: &'static str = "Spline";
    const MENU: &'static str = "World/Spline";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if self.points.len() > MAX_POINTS {
            return Err(format!("a spline has at most {MAX_POINTS} points"));
        }
        match self.points.iter().position(|p| !p.is_valid()) {
            Some(i) => Err(format!(
                "point {i}: positions and handles must be finite numbers within {MAX_COORDINATE} of the object's origin, and the roll within {MAX_ROLL} degrees"
            )),
            None => Ok(()),
        }
    }
}

/// What a Follow Spline does at the end of its spline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SplineRepeat {
    /// Starts again from the other end (on a closed spline, goes on round).
    #[default]
    Loop,
    /// Stops there.
    Once,
    /// Turns back, and back again at the other end.
    BackAndForth,
}

impl SplineRepeat {
    pub const NAMES: &'static [&'static str] = &["loop", "once", "backAndForth"];
}

/// How a Follow Spline turns its object as it goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SplineFacing {
    /// Keeps its own rotation.
    None,
    /// Faces along the spline: its forward (−Z) the way it goes, its +Y the spline's up.
    #[default]
    Forward,
    /// For 2D: turned about Z only, so its +X points the way it goes on the XY plane.
    Flat,
}

impl SplineFacing {
    pub const NAMES: &'static [&'static str] = &["none", "forward", "flat"];
}

/// Moves its object along a Spline in play mode, at a speed, from a start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FollowSpline {
    /// The object with the Spline, by name (the first with that name); empty for this object's parent.
    pub spline: String,
    /// World units a second along the spline; below 0 it goes back toward the start.
    pub speed: f32,
    /// Where it starts, in world units along the spline from its first point.
    pub start: f32,
    pub repeat: SplineRepeat,
    pub facing: SplineFacing,
}

impl Default for FollowSpline {
    fn default() -> Self {
        Self { spline: String::new(), speed: 2.0, start: 0.0, repeat: SplineRepeat::Loop, facing: SplineFacing::Forward }
    }
}

/// Longest object name a spline field takes, in bytes.
const MAX_NAME: usize = 256;

impl SceneComponent for FollowSpline {
    const NAME: &'static str = "followSpline";
    const LABEL: &'static str = "Follow Spline";
    const MENU: &'static str = "World/Follow Spline";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if self.spline.len() > MAX_NAME {
            return Err(format!("the spline's object name is at most {MAX_NAME} bytes"));
        }
        if !(self.speed.is_finite() && self.speed.abs() <= MAX_SPEED) {
            return Err(format!("speed must be between -{MAX_SPEED} and {MAX_SPEED}"));
        }
        if !(self.start.is_finite() && self.start >= 0.0 && f64::from(self.start) <= MAX_COORDINATE) {
            return Err(format!("start must be between 0 and {MAX_COORDINATE}"));
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        match field {
            "repeat" => SplineRepeat::NAMES,
            "facing" => SplineFacing::NAMES,
            _ => &[],
        }
    }
}

/// Copies of a model, or of a prefab's meshes, drawn along a Spline at a spacing: posts of a
/// fence, sleepers of a track, lamps along a road. They are drawn, not made objects: they move with
/// the spline at once and cost nothing in the scene, but do not collide or run scripts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SpreadAlongSpline {
    /// The object with the Spline, by name (the first with that name); empty for this object.
    pub spline: String,
    /// A model (`.glb`, `.gltf`, `.obj`, `.fbx`), relative to the project folder.
    pub model: String,
    /// A prefab (`.bprefab`) whose meshes are drawn instead of `model`; empty for the model.
    pub prefab: String,
    /// Linear RGBA; it tints the model's own colour.
    pub color: [f32; 4],
    /// World units along the spline from one copy to the next.
    pub spacing: f32,
    /// Where the first copy is, in world units along the spline from its first point.
    pub start: f32,
    /// Each copy faces along the spline (its −Z the way it goes, its +Y the spline's up); off, they
    /// keep this object's rotation.
    pub align: bool,
    /// Each copy's size.
    pub scale: f32,
}

impl Default for SpreadAlongSpline {
    fn default() -> Self {
        Self {
            spline: String::new(),
            model: DEFAULT_MODEL.to_owned(),
            prefab: String::new(),
            color: [0.8, 0.8, 0.8, 1.0],
            spacing: 1.0,
            start: 0.0,
            align: true,
            scale: 0.25,
        }
    }
}

/// How a Bend Along Spline lays its model along the spline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BendFit {
    /// Copies end to end, each stretched a little so a whole number of them fill the spline.
    #[default]
    Repeat,
    /// One copy stretched over all of the spline.
    Stretch,
}

impl BendFit {
    pub const NAMES: &'static [&'static str] = &["repeat", "stretch"];
}

/// Most vertices one Bend Along Spline lays: copies past them are left out, and the Inspector and
/// `spline.bend.get` say so.
pub const MAX_BENT_VERTICES: usize = 250_000;

/// A model bent to follow a Spline: roads, rails, pipes and walls. The model's length runs along
/// its Z axis, its front (-Z) the way the spline runs; its X goes to the spline's right and its Y
/// along the spline's up, scaled by `scale`. Its vertices are moved, so it bends with every curve
/// and roll of the spline. With `collides`, physics gives it a solid surface of the same triangles
/// (scene version 60).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BendAlongSpline {
    /// The object with the Spline, by name (the first with that name); empty for this object.
    pub spline: String,
    /// A model (`.glb`, `.gltf`, `.obj`, `.fbx`), relative to the project folder.
    pub model: String,
    /// A material graph (`.bmaterial`); empty for the model's own material, tinted by `color`.
    pub material: String,
    /// Linear RGBA; it tints the model's own colour.
    pub color: [f32; 4],
    pub fit: BendFit,
    /// The model's size across: along its X (width) and its Y (height).
    pub scale: [f32; 2],
    /// Physics meets its bent triangles (a fixed surface), in play mode and in physics queries.
    pub collides: bool,
}

impl Default for BendAlongSpline {
    fn default() -> Self {
        Self {
            spline: String::new(),
            model: DEFAULT_MODEL.to_owned(),
            material: String::new(),
            color: [0.8, 0.8, 0.8, 1.0],
            fit: BendFit::Repeat,
            scale: [1.0, 1.0],
            collides: false,
        }
    }
}

impl SceneComponent for BendAlongSpline {
    const NAME: &'static str = "bendAlongSpline";
    const LABEL: &'static str = "Bend Along Spline";
    const MENU: &'static str = "World/Bend Along Spline";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if self.spline.len() > MAX_NAME {
            return Err(format!("the spline's object name is at most {MAX_NAME} bytes"));
        }
        file_field("model", &self.model, &["glb", "gltf", "obj", "fbx"])?;
        file_field("material", &self.material, &["bmaterial"])?;
        if !self.color.iter().all(|c| (0.0..=1.0).contains(c)) {
            return Err("colour values must be between 0 and 1".to_owned());
        }
        if !self.scale.iter().all(|s| s.is_finite() && *s > 0.0 && *s <= 1000.0) {
            return Err("scale must be more than 0 and at most 1000 each way".to_owned());
        }
        Ok(())
    }

    fn options(field: &str) -> &'static [&'static str] {
        match field {
            "fit" => BendFit::NAMES,
            _ => &[],
        }
    }
}

impl SceneComponent for SpreadAlongSpline {
    const NAME: &'static str = "spreadAlongSpline";
    const LABEL: &'static str = "Spread Along Spline";
    const MENU: &'static str = "World/Spread Along Spline";
    const REMOVABLE: bool = true;

    fn validate(&self) -> Result<(), String> {
        if self.spline.len() > MAX_NAME {
            return Err(format!("the spline's object name is at most {MAX_NAME} bytes"));
        }
        file_field("model", &self.model, &["glb", "gltf", "obj", "fbx"])?;
        file_field("prefab", &self.prefab, &["bprefab"])?;
        if !self.color.iter().all(|c| (0.0..=1.0).contains(c)) {
            return Err("colour values must be between 0 and 1".to_owned());
        }
        if !(self.spacing.is_finite() && (0.01..=100_000.0).contains(&self.spacing)) {
            return Err("spacing must be between 0.01 and 100000".to_owned());
        }
        if !(self.start.is_finite() && self.start >= 0.0 && f64::from(self.start) <= MAX_COORDINATE) {
            return Err(format!("start must be between 0 and {MAX_COORDINATE}"));
        }
        if !(self.scale.is_finite() && self.scale > 0.0 && self.scale <= 1000.0) {
            return Err("scale must be more than 0 and at most 1000".to_owned());
        }
        Ok(())
    }
}
