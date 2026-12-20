//! L4: rigid-body physics for play mode, on Rapier, in single or double precision.
//!
//! [`Physics::build`] makes a body for every object with a Rigid Body or a Collider (a Collider
//! alone is a static obstacle), in a 3D world, and for every object with a Rigid Body 2D or a
//! Collider 2D, in a 2D world of its own. Each [`Physics::step`] advances in fixed steps of 1/60 s,
//! moves kinematic bodies to their objects' transforms, writes dynamic bodies' places back to the
//! scene, and returns the collisions and trigger contacts that began or ended. Objects that appear
//! or disappear during play are picked up on the next step.
//!
//! The 2D world lays every 2D body on one plane, whatever its object's Z (which only orders the
//! drawing): bodies move along X and Y and turn about Z. 2D and 3D bodies do not meet.
//!
//! Each world is its own Rapier build, a cargo feature of this crate: `three` (rapier3d) and `two`
//! (rapier2d), both by default. A 2D game builds only `two`; a world whose feature is off is never
//! made.
//!
//! On desktops a step runs on a pool of worker threads that every world shares ([`threads`]:
//! the processor's threads up to [`MAX_THREADS`], or [`THREADS_VARIABLE`]); the web player steps
//! on its one thread. Rapier's parallel step gives the same results, bit for bit, whatever the
//! number of threads and with or without it, so replays and tests read the same everywhere.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

#[cfg(not(any(feature = "three", feature = "two")))]
compile_error!("bayleaf-physics needs a world: turn on its `three` feature, its `two` feature or both");

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};

use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, DQuat, DVec3};
use bayleaf_scene::Scene;
use bayleaf_scene::components::{BodyKind, Layer, Transform};

/// Length of one physics step, in seconds.
pub const STEP: f32 = 1.0 / 60.0;
/// Most steps one frame may take; a slower frame makes the game run slower instead of stalling.
pub const MAX_STEPS_PER_FRAME: u32 = 5;
/// Passes the solver makes over contacts and joints each step, and inner passes in each. With
/// Rapier's own four and one, a chain of joints (a rope bridge) stretches and bounces.
const SOLVER_PASSES: usize = 8;
const SOLVER_INNER_PASSES: usize = 2;

/// Time too short to step: what is left over from adding up steps, not time the game has run.
const STEP_SLACK: f32 = STEP * 1e-3;

/// Where a moving body shows: between its place and turn a step before its last step (`before`;
/// none when it has not stepped since it was made or moved) and those it has now, at the game's
/// time, which is `ahead` seconds (up to one step) behind the world's. Frames come more often than
/// steps, and a body shown where the last step left it would move in jerks.
fn shown(before: Option<(DVec3, DQuat)>, now: (DVec3, DQuat), ahead: f32) -> (DVec3, DQuat) {
    let along = f64::from(1.0 - ahead / STEP);
    match before {
        Some((place, turn)) if along < 1.0 => {
            let along = along.max(0.0);
            (place.lerp(now.0, along), turn.slerp(now.1, along))
        }
        _ => now,
    }
}

/// A character's carried velocity (jumps, falls, pushes) one step on: gravity times the
/// character's scale added, then held to `max_fall` along gravity when that is above 0.
fn carry(carried: DVec3, gravity: DVec3, scale: f64, max_fall: f64, dt: f64) -> DVec3 {
    let carried = carried + gravity * scale * dt;
    let Some(down) = gravity.try_normalize() else { return carried };
    let fall = carried.dot(down);
    if max_fall > 0.0 && fall > max_fall { carried - down * (fall - max_fall) } else { carried }
}

/// A character's carried velocity after a step that asked to move by `asked` and moved by `went`:
/// along each axis where something stopped it (it went less than half as far that way), it carries
/// no more speed that way. So a head that meets a ceiling starts falling at once instead of hanging
/// under it, and a push into a wall ends at the wall. Steps and slopes only ever lift a character
/// more than asked.
fn after_blocked(carried: DVec3, asked: DVec3, went: DVec3) -> DVec3 {
    let axis = |v: f64, asked: f64, went: f64| if v * asked > 0.0 && went / asked < 0.5 { 0.0 } else { v };
    DVec3::new(axis(carried.x, asked.x, went.x), axis(carried.y, asked.y, went.y), axis(carried.z, asked.z, went.z))
}

/// Earth's gravity, in metres per second squared, pointing down.
pub const GRAVITY: [f64; 3] = [0.0, -9.81, 0.0];

/// Most worker threads physics takes by default, however many the processor has.
pub const MAX_THREADS: usize = 8;
/// Most worker threads anyone may ask for.
pub const THREADS_LIMIT: usize = 64;
/// The environment variable that sets how many worker threads the shared pool has (1 to
/// [`THREADS_LIMIT`]), read when the first world is built.
pub const THREADS_VARIABLE: &str = "BAYLEAF_PHYSICS_THREADS";

/// The worker threads physics steps on by default: [`THREADS_VARIABLE`] when it holds a number,
/// otherwise the processor's threads up to [`MAX_THREADS`]. Always 1 on the web.
pub fn threads() -> usize {
    if cfg!(target_arch = "wasm32") {
        return 1;
    }
    let asked = std::env::var(THREADS_VARIABLE).ok().and_then(|v| v.trim().parse::<usize>().ok());
    match asked {
        Some(n) => n.clamp(1, THREADS_LIMIT),
        None => std::thread::available_parallelism().map_or(1, usize::from).min(MAX_THREADS),
    }
}

/// The pool of worker threads every world steps on, made once.
#[cfg(not(target_arch = "wasm32"))]
mod pool {
    use std::sync::{Arc, OnceLock};

    pub(crate) use rayon::ThreadPool;

    static SHARED: OnceLock<Option<Arc<ThreadPool>>> = OnceLock::new();

    /// The shared pool; `None` only if the system would not start threads, and then Rapier
    /// steps on rayon's own pool.
    pub(crate) fn shared() -> Option<Arc<ThreadPool>> {
        SHARED.get_or_init(|| make(super::threads())).clone()
    }

    /// A pool of `threads` workers.
    pub(crate) fn make(threads: usize) -> Option<Arc<ThreadPool>> {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads.clamp(1, super::THREADS_LIMIT))
            .thread_name(|i| format!("bayleaf-physics-{i}"))
            .build()
            .ok()
            .map(Arc::new)
    }
}

/// What began or ended between two objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactKind {
    CollisionStart,
    CollisionEnd,
    TriggerEnter,
    TriggerExit,
}

/// A contact, reported once to each of the two objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contact {
    pub object: StableId,
    pub other: StableId,
    pub kind: ContactKind,
}

/// What a ray or a cast shape hit. For a shape, the distance is how far its centre went, the point
/// where it touched the collider, and the normal the collider's surface there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub object: StableId,
    pub distance: f64,
    pub point: DVec3,
    pub normal: DVec3,
}

/// A shape to cast through the worlds, centred on its own origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CastShape {
    /// A ball of this radius; it meets 2D colliders as a circle.
    Ball(f64),
    /// A box of these half sizes.
    Box(DVec3),
    /// An upright capsule: half its straight part's height, and its radius.
    Capsule(f64, f64),
}

impl CastShape {
    /// True when its sizes are finite and it is larger than nothing.
    fn sized(self) -> bool {
        match self {
            CastShape::Ball(r) => r.is_finite() && r > 0.0,
            CastShape::Box(half) => half.is_finite() && half.min_element() > 0.0,
            CastShape::Capsule(half, r) => half.is_finite() && half >= 0.0 && r.is_finite() && r > 0.0,
        }
    }
}

/// Which layers meet which: bit `j` of `meets[i]` is set when what is on layer `i` meets what is on
/// layer `j` (collides, touches a trigger, stops a character). Every layer meets every other by
/// default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerTable {
    meets: [u32; 32],
}

impl Default for LayerTable {
    fn default() -> Self {
        Self { meets: [u32::MAX; 32] }
    }
}

impl LayerTable {
    /// The table `meets` gives, kept even: two layers meet only when each says it meets the other.
    pub fn new(meets: [u32; 32]) -> Self {
        let mut even = [0u32; 32];
        for (i, row) in even.iter_mut().enumerate() {
            for j in 0..32 {
                if meets[i] & (1 << j) != 0 && meets[j] & (1 << i) != 0 {
                    *row |= 1 << j;
                }
            }
        }
        Self { meets: even }
    }

    /// The layers `layer` meets, one bit each; none for a layer past the last.
    pub fn meets_of(&self, layer: u8) -> u32 {
        self.meets.get(usize::from(layer)).copied().unwrap_or(0)
    }
}

/// What a query looks at: colliders on the layers `layers` has a bit for (bit `n` for layer `n`),
/// leaving out `skip`'s own body. Triggers are always left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filter {
    pub skip: Option<StableId>,
    pub layers: u32,
}

impl Filter {
    /// Every layer, leaving nothing out.
    pub const ALL: Filter = Filter { skip: None, layers: u32::MAX };

    /// Every layer, leaving out `id`'s own body.
    pub fn skipping(id: StableId) -> Self {
        Self { skip: Some(id), ..Self::ALL }
    }
}

impl Default for Filter {
    fn default() -> Self {
        Self::ALL
    }
}

/// What a query leaves out: what its filter does, and the colliders of objects already met.
#[derive(Clone, Copy)]
pub(crate) struct Leave<'a> {
    pub(crate) filter: Filter,
    pub(crate) objects: &'a [StableId],
}

impl Leave<'_> {
    fn only(filter: Filter) -> Self {
        Leave { filter, objects: &[] }
    }
}

/// How precisely physics counts positions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Precision {
    /// Single precision (f32): faster, exact to about a millimetre within 10 km of the centre.
    #[default]
    Single,
    /// Double precision (f64): about a third slower, exact far from the centre.
    Double,
}

/// Distance from the world's centre beyond which single-precision physics loses accuracy.
pub const SINGLE_PRECISION_RANGE: f64 = 10_000.0;

/// The 3D world in single precision.
#[cfg(feature = "three")]
mod single {
    use super::{
        BodyKind, CastShape, Contact, ContactKind, DMat4, DQuat, DVec3, HashMap, Layer, MAX_STEPS_PER_FRAME, Receiver, SOLVER_INNER_PASSES, SOLVER_PASSES,
        STEP, STEP_SLACK, Scene, StableId, Transform, after_blocked, carry, channel, shown,
    };
    use bayleaf_scene::components::{CharacterBody, Collider, ColliderShape, Joint, JointKind, Mesh, RigidBody};
    use rapier3d::control as ctl;
    use rapier3d::parry::query::ShapeCastOptions;
    use rapier3d::parry::shape::{HeightField as ParryHeightField, HeightFieldCellStatus};
    use rapier3d::parry::utils::Array2;
    use rapier3d::prelude as rp;

    type Real = f32;

    fn real(v: f64) -> Real {
        v as f32
    }

    fn wide(v: Real) -> f64 {
        f64::from(v)
    }

    include!("backend.rs");
}

/// The 3D world in double precision.
#[cfg(feature = "three")]
mod double {
    use super::{
        BodyKind, CastShape, Contact, ContactKind, DMat4, DQuat, DVec3, HashMap, Layer, MAX_STEPS_PER_FRAME, Receiver, SOLVER_INNER_PASSES, SOLVER_PASSES,
        STEP, STEP_SLACK, Scene, StableId, Transform, after_blocked, carry, channel, shown,
    };
    use bayleaf_scene::components::{CharacterBody, Collider, ColliderShape, Joint, JointKind, Mesh, RigidBody};
    use rapier3d_f64::control as ctl;
    use rapier3d_f64::parry::query::ShapeCastOptions;
    use rapier3d_f64::parry::shape::{HeightField as ParryHeightField, HeightFieldCellStatus};
    use rapier3d_f64::parry::utils::Array2;
    use rapier3d_f64::prelude as rp;

    type Real = f64;

    fn real(v: f64) -> Real {
        v
    }

    fn wide(v: Real) -> f64 {
        v
    }

    include!("backend.rs");
}

/// The 2D world in single precision.
#[cfg(feature = "two")]
mod single2 {
    use super::{
        BodyKind, CastShape, Contact, ContactKind, DMat4, DQuat, DVec3, HashMap, Layer, MAX_STEPS_PER_FRAME, Receiver, SOLVER_INNER_PASSES, SOLVER_PASSES,
        STEP, STEP_SLACK, Scene, StableId, TileSets, Transform, after_blocked, carry, channel, shown,
    };
    use bayleaf_scene::components::{CharacterBody2d, Collider2d, ColliderShape2d, Joint2d, JointKind2d, RigidBody2d, TileMap, convex_outline};
    use rapier2d::control as ctl;
    use rapier2d::parry::query::{ShapeCastOptions, intersection_test};
    use rapier2d::prelude as rp;

    type Real = f32;

    fn real(v: f64) -> Real {
        v as f32
    }

    fn wide(v: Real) -> f64 {
        f64::from(v)
    }

    include!("backend2d.rs");
}

/// The 2D world in double precision.
#[cfg(feature = "two")]
mod double2 {
    use super::{
        BodyKind, CastShape, Contact, ContactKind, DMat4, DQuat, DVec3, HashMap, Layer, MAX_STEPS_PER_FRAME, Receiver, SOLVER_INNER_PASSES, SOLVER_PASSES,
        STEP, STEP_SLACK, Scene, StableId, TileSets, Transform, after_blocked, carry, channel, shown,
    };
    use bayleaf_scene::components::{CharacterBody2d, Collider2d, ColliderShape2d, Joint2d, JointKind2d, RigidBody2d, TileMap, convex_outline};
    use rapier2d_f64::control as ctl;
    use rapier2d_f64::parry::query::{ShapeCastOptions, intersection_test};
    use rapier2d_f64::prelude as rp;

    type Real = f64;

    fn real(v: f64) -> Real {
        v
    }

    fn wide(v: Real) -> f64 {
        v
    }

    include!("backend2d.rs");
}

enum Backend {
    // Boxed: each world is several kilobytes.
    #[cfg(feature = "three")]
    Single(Box<single::World>),
    #[cfg(feature = "three")]
    Double(Box<double::World>),
    #[cfg(feature = "two")]
    Single2(Box<single2::World>),
    #[cfg(feature = "two")]
    Double2(Box<double2::World>),
}

/// Runs `$body` with `$world` bound to the backend's world, whichever kind and precision it has.
macro_rules! on {
    ($backend:expr, $world:ident => $body:expr) => {
        match $backend {
            #[cfg(feature = "three")]
            Backend::Single($world) => $body,
            #[cfg(feature = "three")]
            Backend::Double($world) => $body,
            #[cfg(feature = "two")]
            Backend::Single2($world) => $body,
            #[cfg(feature = "two")]
            Backend::Double2($world) => $body,
        }
    };
}

impl Backend {
    /// The 3D world, if this build has it.
    fn three(
        scene: &Scene,
        gravity: [f64; 3],
        precision: Precision,
        layers: LayerTable,
        shapes: (ColliderModels, HeightFields, Uprights, Surfaces),
    ) -> Option<Self> {
        #[cfg(feature = "three")]
        return Some(match precision {
            Precision::Single => Backend::Single(Box::new(single::World::build(scene, gravity, layers, shapes))),
            Precision::Double => Backend::Double(Box::new(double::World::build(scene, gravity, layers, shapes))),
        });
        #[cfg(not(feature = "three"))]
        {
            let _ = (scene, gravity, precision, layers, shapes);
            None
        }
    }

    /// The 2D world, if this build has it.
    fn two(scene: &Scene, gravity: [f64; 3], precision: Precision, tile_sets: TileSets, layers: LayerTable) -> Option<Self> {
        #[cfg(feature = "two")]
        return Some(match precision {
            Precision::Single => Backend::Single2(Box::new(single2::World::build(scene, gravity, tile_sets, layers))),
            Precision::Double => Backend::Double2(Box::new(double2::World::build(scene, gravity, tile_sets, layers))),
        });
        #[cfg(not(feature = "two"))]
        {
            let _ = (scene, gravity, precision, tile_sets, layers);
            None
        }
    }
}

/// The tile sets Tile Maps name, by the path they name them with: where 2D physics finds which
/// tiles are solid. Maps whose tile set is not here have no colliders.
pub type TileSets = HashMap<String, std::sync::Arc<bayleaf_scene::tiles::TileSet>>;

/// What a world is built with beyond its gravity, precision and worlds.
#[derive(Clone, Debug, Default)]
pub struct Extras {
    /// The tile sets Tile Maps name, by the path they name them with.
    pub tile_sets: TileSets,
    /// Which layers meet which.
    pub layers: LayerTable,
    /// The shapes Colliders take from models, by `Collider::model_key`.
    pub models: ColliderModels,
    /// Terrains' height fields, by their object: each a fixed body shaped like its ground.
    pub heightfields: HeightFields,
    /// Scattered things that collide, by the object whose Scatter placed them: fixed upright
    /// cylinders on the object's body (one made for them when it has none).
    pub uprights: Uprights,
    /// Triangles made for an object elsewhere (a model bent along a spline), in its own space:
    /// each a fixed body of those triangles, standing in for the object's own Collider.
    pub surfaces: Surfaces,
}

/// A Terrain's ground for physics: a grid of `samples` by `samples` heights (0 to 1, rows along Z
/// of samples along X), centred on its object, `size[0]` wide along X, `size[2]` deep along Z,
/// and a height of 1 standing `size[1]` high.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightField {
    pub heights: Vec<f32>,
    pub samples: u32,
    pub size: [f32; 3],
    /// The cells left out (holes), each its column along X and row along Z: nothing collides there.
    pub holes: Vec<[u32; 2]>,
}

/// Height fields by the object whose Terrain they are.
pub type HeightFields = HashMap<StableId, std::sync::Arc<HeightField>>;

/// A scattered thing that collides: an upright cylinder standing on `foot` (its object's own
/// space), `radius` wide and `height` tall, before the object's scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Upright {
    pub foot: [f32; 3],
    pub radius: f32,
    pub height: f32,
}

/// Uprights by the object whose Scatter placed them.
pub type Uprights = HashMap<StableId, std::sync::Arc<Vec<Upright>>>;

/// Most upright colliders of scattered things a world takes, all objects together.
pub const MAX_UPRIGHTS: usize = 50_000;

/// Surfaces of triangles by the object they are made for (see [`Extras::surfaces`]).
pub type Surfaces = HashMap<StableId, std::sync::Arc<bayleaf_assets::collision::ColliderMesh>>;

pub use bayleaf_assets::collision::ColliderModels;

/// Which worlds [`Physics::build_worlds`] makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Worlds {
    /// Bodies of Rigid Bodies, Colliders, Characters and Joints.
    pub three: bool,
    /// Bodies of Rigid Bodies 2D and Colliders 2D.
    pub two: bool,
}

impl Worlds {
    pub const BOTH: Self = Self { three: true, two: true };
}

/// The physics of one play session: a 3D world and a 2D world, each as the project turns it on.
pub struct Physics {
    three: Option<Backend>,
    two: Option<Backend>,
    precision: Precision,
}

impl Physics {
    /// Both worlds, with `gravity`, and a body for every object that has a Rigid Body or a
    /// Collider, 2D or 3D.
    pub fn build(scene: &Scene, gravity: [f64; 3], precision: Precision) -> Self {
        Self::build_worlds(scene, gravity, precision, Worlds::BOTH)
    }

    /// The worlds `worlds` asks for that this build has, with `gravity` (the 2D world leaves out its Z).
    pub fn build_worlds(scene: &Scene, gravity: [f64; 3], precision: Precision, worlds: Worlds) -> Self {
        Self::build_with(scene, gravity, precision, worlds, Extras::default())
    }

    /// As [`Physics::build_worlds`], with what [`Extras`] adds: the tile sets the scene's Tile Maps
    /// name, so their solid tiles collide in the 2D world, and which layers meet.
    pub fn build_with(scene: &Scene, gravity: [f64; 3], precision: Precision, worlds: Worlds, extras: Extras) -> Self {
        Self {
            three: if worlds.three {
                Backend::three(scene, gravity, precision, extras.layers, (extras.models, extras.heightfields, extras.uprights, extras.surfaces))
            } else {
                None
            },
            two: if worlds.two { Backend::two(scene, gravity, precision, extras.tile_sets, extras.layers) } else { None },
            precision,
        }
    }

    /// The worlds this build can make: `three` and `two` as its features are on.
    pub const BUILT: Worlds = Worlds { three: cfg!(feature = "three"), two: cfg!(feature = "two") };

    /// Which worlds it has (those asked for that this build has).
    pub fn worlds(&self) -> Worlds {
        Worlds { three: self.three.is_some(), two: self.two.is_some() }
    }

    fn backends(&self) -> impl Iterator<Item = &Backend> {
        self.three.iter().chain(self.two.iter())
    }

    fn backends_mut(&mut self) -> impl Iterator<Item = &mut Backend> {
        self.three.iter_mut().chain(self.two.iter_mut())
    }

    /// Adds the height fields of Terrains, and the upright colliders of scattered things, of
    /// objects that joined the scene after the world was built (a streamed area's), as
    /// [`Extras::heightfields`] and [`Extras::uprights`] give them at the start: each becomes
    /// fixed at the next step. An object the world has them for keeps its own.
    pub fn add_grounds(&mut self, heightfields: HeightFields, uprights: Uprights) {
        if let Some(backend) = self.three.as_mut() {
            on!(backend, w => w.add_grounds(heightfields, uprights));
        }
    }

    /// Adds surfaces of triangles made for objects that joined the scene after the world was
    /// built, as [`Extras::surfaces`] gives them at the start: each becomes fixed at the next step,
    /// in place of the object's own Collider. An object the world has one for keeps its own.
    pub fn add_surfaces(&mut self, surfaces: Surfaces) {
        if let Some(backend) = self.three.as_mut() {
            on!(backend, w => w.add_surfaces(surfaces));
        }
    }

    /// How many more upright colliders of scattered things the world takes: the limit for a
    /// scene, [`MAX_UPRIGHTS`], less those it was given.
    pub fn uprights_left(&self) -> usize {
        let given = self.three.as_ref().map_or(0, |backend| on!(backend, w => w.uprights_given()));
        MAX_UPRIGHTS.saturating_sub(given)
    }

    /// Steps this world on its own pool of `threads` workers (1 to [`THREADS_LIMIT`]) instead of
    /// the shared one, and returns how many it now has. The results stay the same; only the time
    /// changes. On the web there is one thread and this does nothing.
    pub fn set_threads(&mut self, threads: usize) -> usize {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let made = pool::make(threads);
            for backend in self.backends_mut() {
                on!(backend, w => w.set_pool(made.clone()));
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = threads;
        self.threads()
    }

    /// The worker threads a step of this world runs on.
    pub fn threads(&self) -> usize {
        self.backends().next().map_or(1, |b| on!(b, w => w.threads()))
    }

    pub fn precision(&self) -> Precision {
        self.precision
    }

    /// Advances by `dt` seconds in fixed steps. Kinematic bodies follow their objects' transforms;
    /// dynamic bodies' places are written back to the scene. Returns the contacts that began or ended.
    pub fn step(&mut self, scene: &mut Scene, dt: f32) -> Vec<Contact> {
        let mut contacts = Vec::new();
        for backend in self.backends_mut() {
            contacts.extend(on!(backend, w => w.step(scene, dt)));
        }
        contacts
    }

    /// Makes and drops bodies at once for what changed in the scene since the last step (objects
    /// switched on or off, added or deleted), so rays and areas asked before the next step see it.
    /// Nothing moves.
    pub fn sync(&mut self, scene: &Scene) {
        for backend in self.backends_mut() {
            on!(backend, w => w.sync(scene));
        }
    }

    /// Pushes a dynamic body by an impulse (mass times change of velocity), in world space.
    pub fn apply_impulse(&mut self, id: StableId, impulse: [f32; 3]) -> bool {
        self.backends_mut().any(|b| on!(b, w => w.apply_impulse(id, impulse)))
    }

    /// Sets a dynamic body's velocity, in world units per second.
    pub fn set_velocity(&mut self, id: StableId, velocity: [f32; 3]) -> bool {
        self.backends_mut().any(|b| on!(b, w => w.set_velocity(id, velocity)))
    }

    /// A body's velocity, if the object has one.
    pub fn velocity(&self, id: StableId) -> Option<[f32; 3]> {
        self.backends().find_map(|b| on!(b, w => w.velocity(id)))
    }

    /// Sets the walking velocity of a character (world units per second). False when the object is not one.
    pub fn walk(&mut self, id: StableId, velocity: [f32; 3]) -> bool {
        self.backends_mut().any(|b| on!(b, w => w.walk(id, velocity)))
    }

    /// Makes a character on the ground jump with an upward speed. False when it is not a character or is in the air.
    pub fn jump(&mut self, id: StableId, speed: f32) -> bool {
        self.backends_mut().any(|b| on!(b, w => w.jump(id, speed)))
    }

    /// Lets a 2D character drop through the one-way colliders under it, for `seconds` (at most 5).
    /// False when the object is not a 2D character.
    pub fn drop_through(&mut self, id: StableId, seconds: f32) -> bool {
        self.backends_mut().any(|b| on!(b, w => w.drop_through(id, seconds)))
    }

    /// Moves a body to a world place at once and stops it. False when the object has no body.
    pub fn teleport(&mut self, id: StableId, world: DMat4) -> bool {
        self.backends_mut().any(|b| on!(b, w => w.teleport(id, world)))
    }

    /// A character's carried velocity, world units per second: what jumps, falls and pushes give
    /// it, without its walking. `None` when the object is not a character.
    pub fn character_velocity(&self, id: StableId) -> Option<[f32; 3]> {
        self.backends().find_map(|b| on!(b, w => w.character_velocity(id)))
    }

    /// Every character's carried velocity (see [`Physics::character_velocity`]).
    pub fn character_velocities(&self) -> HashMap<StableId, [f32; 3]> {
        self.backends().flat_map(|b| on!(b, w => w.character_velocities())).collect()
    }

    /// Sets a character's carried velocity, or adds `velocity` to it, in the air or not; a 2D
    /// character keeps only X and Y. Upward speed lifts it off the ground. False when the object is
    /// not a character.
    pub fn set_character_velocity(&mut self, id: StableId, velocity: [f32; 3], add: bool) -> bool {
        self.backends_mut().any(|b| on!(b, w => w.set_character_velocity(id, velocity, add)))
    }

    /// True when the object is a character.
    pub fn is_character(&self, id: StableId) -> bool {
        self.backends().any(|b| on!(b, w => w.is_character(id)))
    }

    /// Characters standing on something.
    pub fn grounded(&self) -> Vec<StableId> {
        self.backends().flat_map(|b| on!(b, w => w.grounded())).collect()
    }

    /// The first collider a ray hits within `max` (`direction` need not be unit length), leaving out
    /// triggers and what `filter` leaves out: the object, the distance, the hit point and the surface normal.
    /// In the 2D world the ray goes along its X and Y at every Z, as 2D bodies meet.
    pub fn raycast(&self, origin: DVec3, direction: DVec3, max: f64, filter: Filter) -> Option<RayHit> {
        let direction = direction.try_normalize()?;
        let (object, distance, normal) =
            self.backends().filter_map(|b| on!(b, w => w.raycast(origin, direction, max, Leave::only(filter)))).min_by(|a, b| a.1.total_cmp(&b.1))?;
        Some(RayHit { object, distance, point: origin + direction * distance, normal })
    }

    /// The first collider a shape hits when it moves from `origin`, turned by `rotation`, along
    /// `direction` (need not be unit length) up to `max`, leaving out triggers and what `filter` leaves out.
    /// A shape that starts touching a collider hits it at distance 0. In the 2D world the shape
    /// moves along its X and Y at every Z, turned only about Z, as 2D bodies meet; the point is
    /// then at the depth the shape's centre has when it touches. `None` for a shape that is not
    /// finite or not larger than nothing.
    pub fn shape_cast(&self, shape: CastShape, origin: DVec3, rotation: DQuat, direction: DVec3, max: f64, filter: Filter) -> Option<RayHit> {
        self.shape_cast_leaving(shape, origin, rotation, direction, max, Leave::only(filter))
    }

    /// As [`shape_cast`](Self::shape_cast), leaving out what `leave` names.
    fn shape_cast_leaving(&self, shape: CastShape, origin: DVec3, rotation: DQuat, direction: DVec3, max: f64, leave: Leave<'_>) -> Option<RayHit> {
        let direction = direction.try_normalize()?;
        if !shape.sized() || !rotation.is_finite() {
            return None;
        }
        let rotation = rotation.normalize();
        let (object, distance, point, normal) =
            self.backends().filter_map(|b| on!(b, w => w.shape_cast(shape, origin, rotation, direction, max, leave))).min_by(|a, b| a.1.total_cmp(&b.1))?;
        Some(RayHit { object, distance, point, normal })
    }

    /// Every collider a ray meets within `max`, as [`raycast`](Self::raycast) finds the first: each
    /// object once, where the ray first meets it, nearest first, at most `limit` of them.
    pub fn raycast_all(&self, origin: DVec3, direction: DVec3, max: f64, filter: Filter, limit: usize) -> Vec<RayHit> {
        let Some(direction) = direction.try_normalize() else { return Vec::new() };
        let mut hits: Vec<(StableId, f64, DVec3)> =
            self.backends().flat_map(|b| on!(b, w => w.raycast_all(origin, direction, max, Leave::only(filter)))).collect();
        hits.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        let mut seen = std::collections::HashSet::new();
        hits.into_iter()
            .filter(|h| seen.insert(h.0))
            .take(limit)
            .map(|(object, distance, normal)| RayHit { object, distance, point: origin + direction * distance, normal })
            .collect()
    }

    /// Every collider a moving shape touches on its way, as [`shape_cast`](Self::shape_cast) finds
    /// the first: each object once, where the shape first touches it, nearest first. Each next one
    /// is another cast, so take only as many as are needed.
    pub fn shape_cast_all(
        &self,
        shape: CastShape,
        origin: DVec3,
        rotation: DQuat,
        direction: DVec3,
        max: f64,
        filter: Filter,
    ) -> impl Iterator<Item = RayHit> + '_ {
        let mut past: Vec<StableId> = Vec::new();
        std::iter::from_fn(move || {
            let hit = self.shape_cast_leaving(shape, origin, rotation, direction, max, Leave { filter, objects: &past })?;
            past.push(hit.object);
            Some(hit)
        })
    }

    /// The objects whose colliders a shape at `centre`, turned by `rotation`, touches or holds,
    /// leaving out triggers and what `filter` leaves out, in no set order; at most `limit` of them. In the 2D
    /// world the shape meets 2D bodies at any Z, turned only about Z. Empty for a shape that is not
    /// finite or not larger than nothing.
    pub fn overlap(&self, shape: CastShape, centre: DVec3, rotation: DQuat, filter: Filter, limit: usize) -> Vec<StableId> {
        if !shape.sized() || !rotation.is_finite() || !centre.is_finite() {
            return Vec::new();
        }
        let rotation = rotation.normalize();
        let mut found: Vec<StableId> = self.backends().flat_map(|b| on!(b, w => w.overlap(shape, centre, rotation, Leave::only(filter)))).collect();
        found.sort_unstable();
        found.dedup();
        found.truncate(limit);
        found
    }

    /// Every body's velocity, for scripts to read during a step.
    pub fn velocities(&self) -> HashMap<StableId, [f32; 3]> {
        self.backends().flat_map(|b| on!(b, w => w.ids().filter_map(|id| Some((id, w.velocity(id)?))).collect::<Vec<_>>())).collect()
    }

    /// True when single precision is used and a moving body is farther than
    /// [`SINGLE_PRECISION_RANGE`] from the centre, where it starts to lose accuracy.
    pub fn out_of_range(&self) -> bool {
        self.precision() == Precision::Single && self.farthest() > SINGLE_PRECISION_RANGE
    }

    /// The largest distance of a moving body from the world's centre.
    pub fn farthest(&self) -> f64 {
        self.backends().map(|b| on!(b, w => w.farthest())).fold(0.0, f64::max)
    }

    /// Number of bodies.
    pub fn len(&self) -> usize {
        self.backends().map(|b| on!(b, w => w.ids().count())).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
#[cfg(test)]
mod tests;
