// The 2D world on one Rapier 2D build. Included twice by lib.rs: in `single2` (rapier2d, f32) and
// in `double2` (rapier2d-f64, f64), each of which defines `rp`, `Real`, `real` and `wide`.
//
// Bodies of Rigid Bodies 2D and Colliders 2D move along X and Y and turn about Z, whatever their
// object's Z, which each body keeps as it is (it only orders the drawing).

struct Body {
    handle: rp::RigidBodyHandle,
    kind: BodyKind,
    /// The object's world scale when the body was made; physics moves and turns, it does not scale.
    scale: DVec3,
    /// The object's world Z, which the body leaves as it is.
    depth: f64,
    /// The transform the last step wrote for a dynamic body; a different one at the next step
    /// means a script or a command moved the object, and the body goes there.
    placed: Option<Transform>,
    /// A dynamic body's or character's place and turn before its last step, which frames between
    /// steps show it coming from; none until it steps after being made or moved.
    before: Option<(DVec3, DQuat)>,
    /// A walking character, moved by its controller rather than by forces.
    character: Option<Walker>,
}

/// A character's controller and what scripts and Player Control asked of it.
/// What a character carries along each axis: X and Y, on the 2D plane.
const CARRY_PLANE: DVec3 = DVec3::new(1.0, 1.0, 0.0);

struct Walker {
    controller: ctl::KinematicCharacterController,
    shape: rp::SharedShape,
    /// Walking velocity along X and Y, world units per second.
    walk: DVec3,
    /// Velocity it carries from step to step, world units per second: jumps, falls and pushes.
    carried: DVec3,
    /// How strongly gravity pulls it (1 as the world's gravity).
    gravity_scale: f64,
    /// Fastest it falls along gravity; 0 for no limit.
    max_fall: f64,
    grounded: bool,
    /// Seconds left in which it drops through one-way colliders whatever side it meets them from.
    dropping: f64,
}

/// Longest a character drops through one-way colliders when asked to, in seconds.
const MAX_DROP_SECONDS: f64 = 5.0;

pub(crate) struct World {
    world: rp::PhysicsWorld,
    bodies: HashMap<StableId, Body>,
    owners: HashMap<rp::ColliderHandle, StableId>,
    events: Receiver<rp::CollisionEvent>,
    collector: rp::ChannelEventCollector,
    /// The game's time not yet stepped; below zero, how far the world is ahead of the game. The
    /// world steps ahead, and frames show its moving bodies between their last two steps.
    pending: f32,
    /// Joints made, by the object whose Joint 2D asked for them, with the settings they were made with.
    joints: HashMap<StableId, (rp::ImpulseJointHandle, Joint2d)>,
    /// A fixed body at the origin that joints to the world hold on to, once one does.
    ground: Option<rp::RigidBodyHandle>,
    /// The tile sets Tile Maps name, by the path they name them with.
    tile_sets: TileSets,
    /// A fixed body for each Tile Map with solid tiles, and the map it was made from.
    maps: HashMap<StableId, (rp::RigidBodyHandle, TileMap)>,
    /// Which layers meet which.
    layers: crate::LayerTable,
    /// One-way colliders, by the way their solid side faces in the collider's own frame
    /// (radians from its X).
    one_way: HashMap<rp::ColliderHandle, f64>,
}

/// How far, in radians, a contact's normal may lean from a one-way collider's solid side and
/// still hold: a body landing on a ledge a little aslant lands; one meeting it from below or
/// from the side passes.
const ONE_WAY_SPREAD: f64 = 1.0;

/// The contacts of one-way colliders: those of bodies coming from their solid side hold, others
/// are dropped until the two are apart again (so a body halfway through goes on through).
struct OneWay<'a>(&'a HashMap<rp::ColliderHandle, f64>);

impl rp::PhysicsHooks for OneWay<'_> {
    fn modify_solver_contacts(&self, context: &mut rp::ContactModificationContext) {
        let turn = |handle| context.colliders.get(handle).map_or(0.0, |c| wide(c.position().rotation.angle()));
        // Rapier's contact normal points out of the first collider, in its own frame.
        let local = if let Some(&side) = self.0.get(&context.collider1) {
            side
        } else if let Some(&side) = self.0.get(&context.collider2) {
            // The second's solid side, seen from the first, turned round.
            turn(context.collider2) + side - turn(context.collider1) + std::f64::consts::PI
        } else {
            return;
        };
        let (sin, cos) = local.sin_cos();
        context.update_as_oneway_platform(rp::Vector::new(real(cos), real(sin)), real(ONE_WAY_SPREAD));
    }
}

/// X and Y of a vector.
fn vector(v: DVec3) -> rp::Vector {
    rp::Vector::new(real(v.x), real(v.y))
}

/// A vector of the plane, at Z 0.
fn from_vector(v: rp::Vector) -> DVec3 {
    DVec3::new(wide(v.x), wide(v.y), 0.0)
}

/// A body's place (at the object's Z, `depth`) and its turn about Z.
fn place_of(rb: &rp::RigidBody, depth: f64) -> (DVec3, DQuat) {
    (from_vector(rb.translation()).with_z(depth), DQuat::from_rotation_z(wide(rb.rotation().angle())))
}

/// How far a turn `rotation` turns X about Z, in radians.
fn turn_about_z(rotation: DQuat) -> f64 {
    let x = rotation * DVec3::X;
    if x.x.abs() + x.y.abs() < 1e-9 { 0.0 } else { x.y.atan2(x.x) }
}

/// A world matrix as a pose on the plane (its X and Y, and its turn about Z), the scale it leaves
/// out and the Z it leaves out.
fn pose_of(world: DMat4) -> (rp::Pose, DVec3, f64) {
    let (scale, rotation, translation) = world.to_scale_rotation_translation();
    (rp::Pose::new(vector(translation), real(turn_about_z(rotation))), scale, translation.z)
}

impl World {
    /// Height fields are ground for the 3D world only: the 2D one takes none.
    pub(crate) fn add_grounds(&mut self, _: crate::HeightFields, _: crate::Uprights) {}

    /// Surfaces of triangles are for the 3D world only.
    pub(crate) fn add_surfaces(&mut self, _: crate::Surfaces) {}

    pub(crate) fn uprights_given(&self) -> usize {
        0
    }

    /// A world with the X and Y of `gravity`, where the layers meet as `layers` says; Tile Maps'
    /// solid tiles come from `tile_sets`.
    pub(crate) fn build(scene: &Scene, gravity: [f64; 3], tile_sets: TileSets, layers: crate::LayerTable) -> Self {
        let (collision_send, events) = channel();
        let (force_send, _) = channel();
        let (tear_send, _) = channel();
        let mut world = rp::PhysicsWorld::new();
        world.gravity = vector(DVec3::from(gravity));
        world.integration_parameters.dt = real(f64::from(STEP));
        world.integration_parameters.num_solver_iterations = SOLVER_PASSES;
        world.integration_parameters.num_internal_pgs_iterations = SOLVER_INNER_PASSES;
        let mut physics = Self {
            world,
            bodies: HashMap::new(),
            owners: HashMap::new(),
            events,
            collector: rp::ChannelEventCollector::new(collision_send, force_send, tear_send),
            pending: 0.0,
            joints: HashMap::new(),
            ground: None,
            tile_sets,
            maps: HashMap::new(),
            layers,
            one_way: HashMap::new(),
        };
        #[cfg(not(target_arch = "wasm32"))]
        physics.world.set_thread_pool(crate::pool::shared());
        physics.sync_objects(scene);
        // Scene queries (raycasts) work before the first step: a step of no time fills them in.
        physics.world.integration_parameters.dt = real(0.0);
        physics.world.step_with_events(&OneWay(&physics.one_way), &physics.collector);
        physics.world.integration_parameters.dt = real(f64::from(STEP));
        physics
    }

    /// Bodies for objects that gained 2D physics, none for objects that are gone.
    fn sync_objects(&mut self, scene: &Scene) {
        // In id order, here and for joints: a HashMap's order changes from run to run, and the
        // order bodies and joints come and go in decides Rapier's handles and so its solving order.
        // Only objects switched on have bodies: one switched off (or under one) loses its body, and
        // gets a new one where it is when it is switched on again.
        let objects = scene.active_world_matrices();
        let on: std::collections::HashSet<StableId> = objects.iter().map(|(id, _)| *id).collect();
        let mut gone: Vec<StableId> = self.bodies.keys().filter(|id| !on.contains(*id)).copied().collect();
        gone.sort_unstable();
        for id in gone {
            if let Some(body) = self.bodies.remove(&id) {
                // Bodies that touched it wake up and fall.
                self.world.remove_body_with_colliders(body.handle, true);
            }
        }
        self.owners.retain(|handle, _| self.world.colliders.get(*handle).is_some());
        self.one_way.retain(|handle, _| self.world.colliders.get(*handle).is_some());
        for &(id, world) in &objects {
            if self.bodies.contains_key(&id) {
                continue;
            }
            let (pose, scale, depth) = pose_of(world);
            if let Some(character) = scene.get::<CharacterBody2d>(id) {
                self.add_character(id, character, pose, scale, depth);
                continue;
            }
            let body = scene.get::<RigidBody2d>(id);
            let collider = scene.get::<Collider2d>(id);
            if body.is_none() && collider.is_none() {
                continue;
            }
            let (kind, mass, gravity_scale, lock_rotation) = body.map_or((BodyKind::Static, 1.0, 1.0, false), |b| (b.kind, b.mass, b.gravity_scale, b.lock_rotation));
            let builder = match kind {
                BodyKind::Dynamic => rp::RigidBodyBuilder::dynamic(),
                BodyKind::Kinematic => rp::RigidBodyBuilder::kinematic_position_based(),
                BodyKind::Static => rp::RigidBodyBuilder::fixed(),
            }
            .pose(pose)
            .gravity_scale(real(f64::from(gravity_scale)))
            .ccd_enabled(kind == BodyKind::Dynamic);
            let builder = if lock_rotation { builder.lock_rotations() } else { builder };
            let handle = self.world.bodies.insert(builder);
            let settings = collider.cloned().unwrap_or_default();
            let shape = collider_for(&settings, scale.abs());
            let collider_handle = self.world.insert_collider(shape.mass(real(f64::from(mass))), Some(handle));
            self.owners.insert(collider_handle, id);
            if settings.one_way && !settings.trigger {
                // A mirrored object (a negative scale) mirrors its solid side too.
                let [x, y] = settings.solid_side();
                self.one_way.insert(collider_handle, (y * scale.y.signum()).atan2(x * scale.x.signum()));
            }
            self.bodies.insert(id, Body { handle, kind, scale, depth, placed: None, before: None, character: None });
        }
        self.sync_tile_maps(scene, &on);
        self.sync_joints(scene);
        self.sync_layers(scene);
    }

    /// A fixed body for each Tile Map with solid tiles, made again when its cells change; none for
    /// maps that are gone or have no solid tile. Only the layers that collide count; on a square
    /// grid each row's run of solid cells side by side is one rectangle, on the others each solid
    /// cell is its diamond or hexagon.
    fn sync_tile_maps(&mut self, scene: &Scene, on: &std::collections::HashSet<StableId>) {
        let mut stale: Vec<StableId> =
            self.maps.iter().filter(|(id, (_, made))| !on.contains(*id) || scene.get::<TileMap>(**id) != Some(made)).map(|(id, _)| *id).collect();
        stale.sort_unstable();
        for id in stale {
            if let Some((handle, _)) = self.maps.remove(&id) {
                self.world.remove_body_with_colliders(handle, true);
            }
        }
        self.owners.retain(|handle, _| self.world.colliders.get(*handle).is_some());
        self.one_way.retain(|handle, _| self.world.colliders.get(*handle).is_some());
        for (id, world) in scene.active_world_matrices() {
            if self.maps.contains_key(&id) {
                continue;
            }
            let Some(map) = scene.get::<TileMap>(id) else { continue };
            let Some(tiles) = self.tile_sets.get(&map.tile_set).cloned() else { continue };
            let pieces = bayleaf_scene::tile_grid::solid_parts(map, &tiles);
            if pieces.is_empty() {
                continue;
            }
            let (pose, scale, _) = pose_of(world);
            let handle = self.world.bodies.insert(rp::RigidBodyBuilder::fixed().pose(pose));
            let (sx, sy) = (scale.x.abs(), scale.y.abs());
            for (piece, one_way) in pieces {
                let collider = match piece {
                    bayleaf_scene::tile_grid::SolidPiece::Box(lo, hi) => {
                        let centre = DVec3::new((lo[0] + hi[0]) * 0.5 * sx, (lo[1] + hi[1]) * 0.5 * sy, 0.0);
                        rp::ColliderBuilder::cuboid(real((hi[0] - lo[0]) * 0.5 * sx), real((hi[1] - lo[1]) * 0.5 * sy)).translation(vector(centre))
                    }
                    bayleaf_scene::tile_grid::SolidPiece::Outline(corners) => {
                        let corners: Vec<rp::Vector> = corners.iter().map(|c| vector(DVec3::new(c[0] * sx, c[1] * sy, 0.0))).collect();
                        let Some(shape) = rp::ColliderBuilder::convex_hull(&corners) else { continue };
                        shape
                    }
                }
                .active_events(rp::ActiveEvents::COLLISION_EVENTS);
                let collider = if one_way.is_some() { collider.active_hooks(rp::ActiveHooks::MODIFY_SOLVER_CONTACTS) } else { collider };
                let collider_handle = self.world.insert_collider(collider, Some(handle));
                self.owners.insert(collider_handle, id);
                if let Some(one_way) = one_way {
                    // A mirrored map mirrors its tiles' solid sides too.
                    let [x, y] = one_way.solid_side();
                    self.one_way.insert(collider_handle, (y * scale.y.signum()).atan2(x * scale.x.signum()));
                }
            }
            self.maps.insert(id, (handle, map.clone()));
        }
    }

    /// Makes and drops bodies for what changed in the scene since the last step (objects switched
    /// on or off, added or deleted) and brings scene queries up to date at once, moving nothing.
    pub(crate) fn sync(&mut self, scene: &Scene) {
        self.sync_objects(scene);
        self.world.detect_collisions(&OneWay(&self.one_way), &self.collector);
    }

    pub(crate) fn step(&mut self, scene: &mut Scene, dt: f32) -> Vec<Contact> {
        self.sync_objects(scene);
        self.follow_moves(scene);
        for (id, body) in &self.bodies {
            if body.kind == BodyKind::Kinematic
                && body.character.is_none()
                && let Some(world) = scene.world_matrix(*id)
                && let Some(rb) = self.world.bodies.get_mut(body.handle)
            {
                rb.set_next_kinematic_position(pose_of(world).0);
            }
        }
        self.pending = (self.pending + dt.max(0.0)).min(STEP * MAX_STEPS_PER_FRAME as f32);
        while self.pending > STEP_SLACK {
            for body in self.bodies.values_mut() {
                if body.kind == BodyKind::Dynamic || body.character.is_some() {
                    body.before = self.world.bodies.get(body.handle).map(|rb| place_of(rb, body.depth));
                }
            }
            self.walk_characters();
            self.world.step_with_events(&OneWay(&self.one_way), &self.collector);
            self.pending -= STEP;
        }
        let ahead = (-self.pending).max(0.0);
        for (id, body) in &mut self.bodies {
            if body.kind != BodyKind::Dynamic && body.character.is_none() {
                continue;
            }
            let Some(rb) = self.world.bodies.get(body.handle) else { continue };
            let (translation, rotation) = shown(body.before, place_of(rb, body.depth), ahead);
            let world = DMat4::from_scale_rotation_translation(body.scale, rotation, translation);
            let local = match scene.parent(*id).and_then(|p| scene.world_matrix(p)) {
                Some(parent) => parent.inverse() * world,
                None => world,
            };
            let mut transform = Transform::from_matrix(local);
            // A character only moves: its turn and size stay as the scene (and Player Control) set them.
            if body.character.is_some()
                && let Some(own) = scene.get::<Transform>(*id)
            {
                transform.rotation = own.rotation;
                transform.scale = own.scale;
            }
            if transform.is_finite() {
                body.placed = Some(transform.clone());
                let _ = scene.set(*id, transform);
            }
        }
        let mut contacts = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            let (a, b, started) = match event {
                rp::CollisionEvent::Started(a, b, _) => (a, b, true),
                rp::CollisionEvent::Stopped(a, b, _) => (a, b, false),
            };
            let (Some(&first), Some(&second)) = (self.owners.get(&a), self.owners.get(&b)) else { continue };
            let sensor = [a, b].iter().any(|h| self.world.colliders.get(*h).is_some_and(rp::Collider::is_sensor));
            let kind = match (sensor, started) {
                (false, true) => ContactKind::CollisionStart,
                (false, false) => ContactKind::CollisionEnd,
                (true, true) => ContactKind::TriggerEnter,
                (true, false) => ContactKind::TriggerExit,
            };
            contacts.push(Contact { object: first, other: second, kind });
            contacts.push(Contact { object: second, other: first, kind });
        }
        contacts
    }

    /// Puts each dynamic body whose object was moved since the last step (by a script's Set
    /// Position, a command) where the object now is, keeping its velocity.
    fn follow_moves(&mut self, scene: &Scene) {
        for (id, body) in &mut self.bodies {
            let Some(placed) = &body.placed else { continue };
            let now = scene.get::<Transform>(*id);
            if now == Some(placed) {
                continue;
            }
            // A character only turned or sized keeps its place and where it was coming from, so
            // frames between steps stay smooth; its body turns.
            if body.character.is_some()
                && let Some(now) = now.filter(|now| now.position == placed.position)
            {
                body.placed = Some(now.clone());
                if let (Some(world), Some(rb)) = (scene.world_matrix(*id), self.world.bodies.get_mut(body.handle)) {
                    let turned = rp::Pose::new(rb.translation(), pose_of(world).0.rotation.angle());
                    rb.set_position(turned, true);
                }
                continue;
            }
            body.placed = None;
            body.before = None;
            let Some(world) = scene.world_matrix(*id) else { continue };
            let (pose, _, depth) = pose_of(world);
            body.depth = depth;
            if let Some(rb) = self.world.bodies.get_mut(body.handle) {
                rb.set_position(pose, true);
            }
        }
    }

    /// Pushes a dynamic body by the X and Y of an impulse.
    pub(crate) fn apply_impulse(&mut self, id: StableId, impulse: [f32; 3]) -> bool {
        let v = vector(DVec3::from(impulse.map(f64::from)));
        self.dynamic_body(id).map(|rb| rb.apply_impulse(v, true)).is_some()
    }

    /// Sets the X and Y of a dynamic body's velocity.
    pub(crate) fn set_velocity(&mut self, id: StableId, velocity: [f32; 3]) -> bool {
        let v = vector(DVec3::from(velocity.map(f64::from)));
        self.dynamic_body(id).map(|rb| rb.set_linvel(v, true)).is_some()
    }

    pub(crate) fn velocity(&self, id: StableId) -> Option<[f32; 3]> {
        let rb = self.world.bodies.get(self.bodies.get(&id)?.handle)?;
        Some(from_vector(rb.linvel()).as_vec3().to_array())
    }

    /// Gives this world its own pool of worker threads, or the shared one again with `None`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_pool(&mut self, pool: Option<std::sync::Arc<crate::pool::ThreadPool>>) {
        self.world.set_thread_pool(pool.or_else(crate::pool::shared));
    }

    /// The worker threads a step runs on.
    pub(crate) fn threads(&self) -> usize {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(threads) = self.world.num_threads() {
            return threads;
        }
        1
    }

    pub(crate) fn ids(&self) -> impl Iterator<Item = StableId> + '_ {
        self.bodies.keys().copied()
    }

    /// The largest distance of a moving body from the world's centre, on the plane.
    pub(crate) fn farthest(&self) -> f64 {
        self.bodies
            .values()
            .filter(|b| b.kind != BodyKind::Static)
            .filter_map(|b| self.world.bodies.get(b.handle))
            .map(|rb| from_vector(rb.translation()).length())
            .fold(0.0, f64::max)
    }

    /// A Character 2D's capsule body, moved by a character controller on the plane.
    fn add_character(&mut self, id: StableId, character: &CharacterBody2d, pose: rp::Pose, scale: DVec3, depth: f64) {
        let radius = f64::from(character.radius);
        let half = (f64::from(character.height) * 0.5 - radius).max(0.0);
        let shape = rp::SharedShape::capsule_y(real(half), real(radius));
        let handle = self.world.bodies.insert(rp::RigidBodyBuilder::kinematic_position_based().pose(pose));
        let collider = rp::ColliderBuilder::new(shape.clone()).active_events(rp::ActiveEvents::COLLISION_EVENTS);
        let collider_handle = self.world.insert_collider(collider, Some(handle));
        self.owners.insert(collider_handle, id);
        let slope = real(f64::from(character.max_slope).to_radians());
        let controller = ctl::KinematicCharacterController {
            up: rp::Vector::new(real(0.0), real(1.0)),
            max_slope_climb_angle: slope,
            min_slope_slide_angle: slope,
            autostep: Some(ctl::CharacterAutostep {
                max_height: ctl::CharacterLength::Absolute(real(f64::from(character.step_height))),
                min_width: ctl::CharacterLength::Absolute(real(radius * 0.5)),
                include_dynamic_bodies: false,
            }),
            snap_to_ground: Some(ctl::CharacterLength::Absolute(real(0.05))),
            ..ctl::KinematicCharacterController::default()
        };
        let walker = Walker { controller, shape, walk: DVec3::ZERO,
            carried: DVec3::ZERO,
            gravity_scale: f64::from(character.gravity_scale),
            max_fall: f64::from(character.max_fall_speed),
            grounded: false,
            dropping: 0.0,
        };
        self.bodies.insert(id, Body { handle, kind: BodyKind::Kinematic, scale, depth, placed: None, before: None, character: Some(walker) });
    }

    /// Moves every character by one step: its walking velocity, its jump and gravity, stopped and
    /// slid by what it meets.
    fn walk_characters(&mut self) {
        let dt = f64::from(STEP);
        let gravity = from_vector(self.world.gravity);
        let mut moves = Vec::new();
        for body in self.bodies.values_mut() {
            let Some(walker) = body.character.as_mut() else { continue };
            let Some(rb) = self.world.bodies.get(body.handle) else { continue };
            walker.carried = carry(walker.carried, gravity, walker.gravity_scale, walker.max_fall, dt);
            let desired = (walker.walk + walker.carried).with_z(0.0) * dt;
            // The character meets only what its layer meets.
            let groups = rb.colliders().first().and_then(|c| self.world.colliders.get(*c)).map(|c| c.collision_groups());
            let pose = *rb.position();
            // One-way colliders it is moving out of through their solid side, or is inside, let it
            // by; all of them while it drops through.
            let dropping = walker.dropping > 0.0;
            walker.dropping = (walker.dropping - dt).max(0.0);
            let passing: Vec<rp::ColliderHandle> = self
                .one_way
                .iter()
                .filter(|(handle, side)| {
                    if dropping {
                        return true;
                    }
                    let Some(collider) = self.world.colliders.get(**handle) else { return false };
                    let (sin, cos) = (wide(collider.position().rotation.angle()) + **side).sin_cos();
                    desired.x * cos + desired.y * sin > 0.0
                        || intersection_test(&pose, &*walker.shape, collider.position(), collider.shape()).is_ok_and(|hit| hit.intersecting)
                })
                .map(|(handle, _)| *handle)
                .collect();
            let solid = |handle: rp::ColliderHandle, _: &rp::Collider| !passing.contains(&handle);
            let filter = rp::QueryFilter { groups, ..rp::QueryFilter::default().exclude_rigid_body(body.handle).exclude_sensors().predicate(&solid) };
            let queries = self.world.query_pipeline_with_filter(filter);
            let moved = walker.controller.move_shape(real(dt), &queries, &*walker.shape, &pose, vector(desired), |_| {});
            walker.grounded = moved.grounded;
            if moved.grounded && walker.carried.y < 0.0 {
                walker.carried.y = 0.0;
            }
            walker.carried = after_blocked(walker.carried, desired, from_vector(moved.translation));
            moves.push((body.handle, rb.translation() + moved.translation));
        }
        for (handle, target) in moves {
            if let Some(rb) = self.world.bodies.get_mut(handle) {
                rb.set_next_kinematic_translation(target);
            }
        }
    }

    /// Sets the walking velocity of a character (its X and Y). False when the object is not one.
    pub(crate) fn walk(&mut self, id: StableId, velocity: [f32; 3]) -> bool {
        let Some(walker) = self.bodies.get_mut(&id).and_then(|b| b.character.as_mut()) else { return false };
        walker.walk = DVec3::new(f64::from(velocity[0]), f64::from(velocity[1]), 0.0);
        true
    }

    /// Makes a character on the ground jump with an upward speed. False when it is not a character
    /// or is in the air.
    pub(crate) fn jump(&mut self, id: StableId, speed: f32) -> bool {
        let Some(walker) = self.bodies.get_mut(&id).and_then(|b| b.character.as_mut()) else { return false };
        if !walker.grounded {
            return false;
        }
        walker.carried.y = f64::from(speed);
        walker.grounded = false;
        true
    }

    /// Lets a character drop through the one-way colliders it stands on, or meets, for `seconds`
    /// (once inside one, it goes on through as usual). False when the object is not a character.
    pub(crate) fn drop_through(&mut self, id: StableId, seconds: f32) -> bool {
        let Some(walker) = self.bodies.get_mut(&id).and_then(|b| b.character.as_mut()) else { return false };
        walker.dropping = f64::from(seconds).clamp(0.0, MAX_DROP_SECONDS);
        if walker.dropping > 0.0 {
            walker.grounded = false;
        }
        true
    }

    /// A character's carried velocity: jumps, falls and pushes, without its walking.
    pub(crate) fn character_velocity(&self, id: StableId) -> Option<[f32; 3]> {
        self.bodies.get(&id).and_then(|b| b.character.as_ref()).map(|w| w.carried.as_vec3().to_array())
    }

    /// Every character's carried velocity.
    pub(crate) fn character_velocities(&self) -> Vec<(StableId, [f32; 3])> {
        self.bodies.iter().filter_map(|(id, b)| Some((*id, b.character.as_ref()?.carried.as_vec3().to_array()))).collect()
    }

    /// Sets a character's carried velocity, or adds to it. False when the object is not one.
    pub(crate) fn set_character_velocity(&mut self, id: StableId, velocity: [f32; 3], add: bool) -> bool {
        let Some(walker) = self.bodies.get_mut(&id).and_then(|b| b.character.as_mut()) else { return false };
        let velocity = CARRY_PLANE * DVec3::from(velocity.map(f64::from));
        walker.carried = if add { walker.carried + velocity } else { velocity };
        if walker.carried.y > 0.0 {
            walker.grounded = false;
        }
        true
    }

    pub(crate) fn is_character(&self, id: StableId) -> bool {
        self.bodies.get(&id).is_some_and(|b| b.character.is_some())
    }

    /// Characters standing on something.
    pub(crate) fn grounded(&self) -> Vec<StableId> {
        self.bodies.iter().filter(|(_, b)| b.character.as_ref().is_some_and(|w| w.grounded)).map(|(id, _)| *id).collect()
    }

    /// Moves a body to a world place at once (its X, Y and turn about Z; it keeps the new Z), stopping it.
    pub(crate) fn teleport(&mut self, id: StableId, world: DMat4) -> bool {
        let Some(body) = self.bodies.get_mut(&id) else { return false };
        if let Some(walker) = body.character.as_mut() {
            walker.carried = DVec3::ZERO;
        }
        let (pose, _, depth) = pose_of(world);
        body.depth = depth;
        body.before = None;
        let Some(rb) = self.world.bodies.get_mut(body.handle) else { return false };
        rb.set_position(pose, true);
        rb.set_next_kinematic_position(pose);
        rb.set_linvel(vector(DVec3::ZERO), true);
        true
    }

    /// The first collider a ray from `origin` along `direction` (unit length) hits within `max`,
    /// leaving out triggers and what `leave` names: the object, the distance and the surface
    /// normal. The ray goes along its X and Y on the plane, and the distance is still measured
    /// along `direction`.
    pub(crate) fn raycast(&self, origin: DVec3, direction: DVec3, max: f64, leave: crate::Leave<'_>) -> Option<(StableId, f64, DVec3)> {
        let keep = self.keeper(leave);
        let (planar, along) = planar(direction)?;
        let ray = rp::Ray::new(vector(origin), vector(planar));
        let (collider, hit) = self.world.cast_ray_and_get_normal(&ray, real(max * along), true, self.query_filter(leave, &keep))?;
        Some((*self.owners.get(&collider)?, wide(hit.time_of_impact) / along, from_vector(hit.normal)))
    }

    /// The first collider a shape hits when it moves from `origin` along `direction` (unit length)
    /// up to `max`, turned only about Z as `rotation` turns its X, leaving out triggers and what
    /// `leave` names: the object, the distance its centre went, where it touched (at the depth its
    /// centre has then) and the collider's normal there. A ball is a circle here, a box its outline.
    pub(crate) fn shape_cast(
        &self,
        shape: CastShape,
        origin: DVec3,
        rotation: DQuat,
        direction: DVec3,
        max: f64,
        leave: crate::Leave<'_>,
    ) -> Option<(StableId, f64, DVec3, DVec3)> {
        let keep = self.keeper(leave);
        let (planar, along) = planar(direction)?;
        let cast = shared_shape(shape);
        let pose = rp::Pose::new(vector(origin), real(turn_about_z(rotation)));
        let options = ShapeCastOptions {
            max_time_of_impact: real(max * along),
            target_distance: real(0.0),
            stop_at_penetration: true,
            compute_impact_geometry_on_penetration: true,
        };
        let (collider, hit) = self.world.cast_shape(&pose, vector(planar), &*cast, options, self.query_filter(leave, &keep))?;
        let distance = wide(hit.time_of_impact) / along;
        let point = from_vector(hit.witness1).with_z(origin.z + direction.z * distance);
        let normal = from_vector(hit.normal1).normalize_or_zero();
        Some((*self.owners.get(&collider)?, distance, point, normal))
    }

    /// The objects whose colliders a shape at `centre`, turned only about Z as `rotation` turns
    /// its X, touches or holds at any Z, leaving out triggers and what `leave` names. A ball is a
    /// circle here, a box its outline. An object with several colliders comes once.
    pub(crate) fn overlap(&self, shape: CastShape, centre: DVec3, rotation: DQuat, leave: crate::Leave<'_>) -> Vec<StableId> {
        let keep = self.keeper(leave);
        let shape = shared_shape(shape);
        let pose = rp::Pose::new(vector(centre), real(turn_about_z(rotation)));
        let mut found: Vec<StableId> =
            self.world.intersect_shape(pose, &*shape, self.query_filter(leave, &keep)).filter_map(|(c, _)| self.owners.get(&c).copied()).collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Every collider a ray from `origin` along `direction` (unit length) meets within `max`,
    /// going along its X and Y on the plane, leaving out triggers and what `leave` names: the
    /// object, the distance along `direction` and the surface normal where it first meets each,
    /// in no order.
    pub(crate) fn raycast_all(&self, origin: DVec3, direction: DVec3, max: f64, leave: crate::Leave<'_>) -> Vec<(StableId, f64, DVec3)> {
        let keep = self.keeper(leave);
        let Some((planar, along)) = planar(direction) else { return Vec::new() };
        let ray = rp::Ray::new(vector(origin), vector(planar));
        self.world
            .intersect_ray(ray, real(max * along), true, self.query_filter(leave, &keep))
            .filter_map(|(c, _, hit)| Some((*self.owners.get(&c)?, wide(hit.time_of_impact) / along, from_vector(hit.normal))))
            .collect()
    }

    /// Whether a query keeps a collider: on one of the layers `leave` looks on, and not one of the
    /// objects it leaves out.
    fn keeper<'a>(&'a self, leave: crate::Leave<'a>) -> impl Fn(rp::ColliderHandle, &rp::Collider) -> bool + 'a {
        move |handle, collider| {
            collider.collision_groups().memberships.bits() & leave.filter.layers != 0 && self.owners.get(&handle).is_none_or(|id| !leave.objects.contains(id))
        }
    }

    /// What a query looks at: no triggers, not the body `leave` skips, and what `keep` keeps.
    fn query_filter<'a>(&self, leave: crate::Leave<'_>, keep: &'a impl Fn(rp::ColliderHandle, &rp::Collider) -> bool) -> rp::QueryFilter<'a> {
        let filter = rp::QueryFilter::default().exclude_sensors().predicate(keep);
        match leave.filter.skip.and_then(|id| self.bodies.get(&id)) {
            Some(body) => filter.exclude_rigid_body(body.handle),
            None => filter,
        }
    }

    /// Puts every collider, a Tile Map's too, in its object's layer, with the layers that layer meets.
    fn sync_layers(&mut self, scene: &Scene) {
        let table = self.layers;
        for (handle, id) in &self.owners {
            let want = layer_groups(&table, Layer::of(scene, *id));
            if let Some(collider) = self.world.colliders.get_mut(*handle)
                && collider.collision_groups() != want
            {
                collider.set_collision_groups(want);
            }
        }
    }

    fn dynamic_body(&mut self, id: StableId) -> Option<&mut rp::RigidBody> {
        let body = self.bodies.get(&id).filter(|b| b.kind == BodyKind::Dynamic)?;
        self.world.bodies.get_mut(body.handle)
    }
}

/// The Rapier shape a query asks with, on the plane.
fn shared_shape(shape: CastShape) -> rp::SharedShape {
    match shape {
        CastShape::Ball(r) => rp::SharedShape::ball(real(r)),
        CastShape::Box(half) => rp::SharedShape::cuboid(real(half.x), real(half.y)),
        CastShape::Capsule(half, r) => rp::SharedShape::capsule_y(real(half), real(r)),
    }
}

/// The collision groups of a collider on `layer`: it is in that layer and meets the layers the
/// table says it meets.
fn layer_groups(table: &crate::LayerTable, layer: u8) -> rp::InteractionGroups {
    let bit = 1u32.checked_shl(u32::from(layer)).unwrap_or(0);
    rp::InteractionGroups::new(rp::Group::from_bits_retain(bit), rp::Group::from_bits_retain(table.meets_of(layer)), rp::InteractionTestMode::And)
}

/// A direction's way across the plane (unit length) and how far it goes on the plane for each
/// unit along it; `None` straight along Z.
fn planar(direction: DVec3) -> Option<(DVec3, f64)> {
    let planar = DVec3::new(direction.x, direction.y, 0.0);
    let along = planar.length();
    (along >= 1e-9).then(|| (planar / along, along))
}

/// The collider for a Collider 2D component, scaled by the object's world X and Y scale.
fn collider_for(shape: &Collider2d, scale: DVec3) -> rp::ColliderBuilder {
    let (sx, sy) = (scale.x, scale.y);
    let (w, h) = (f64::from(shape.size[0]) * sx, f64::from(shape.size[1]) * sy);
    let offset = DVec3::new(f64::from(shape.offset[0]) * sx, f64::from(shape.offset[1]) * sy, 0.0);
    let rectangle = |w: f64, h: f64| rp::ColliderBuilder::cuboid(real(w * 0.5), real(h * 0.5));
    let builder = match shape.shape {
        ColliderShape2d::Box => rectangle(w, h),
        ColliderShape2d::Circle => rp::ColliderBuilder::ball(real(w * 0.5)),
        ColliderShape2d::Capsule => {
            let radius = w * 0.5;
            rp::ColliderBuilder::capsule_y(real((h * 0.5 - radius).max(0.0)), real(radius))
        }
        ColliderShape2d::Polygon => {
            let corners: Vec<rp::Vector> =
                convex_outline(&shape.points).unwrap_or_default().into_iter().map(|[x, y]| vector(DVec3::new(x * sx, y * sy, 0.0))).collect();
            // Validation keeps polygons that make an outline; a box of their size stands in otherwise.
            rp::ColliderBuilder::convex_hull(&corners).unwrap_or_else(|| rectangle(w, h))
        }
    };
    let builder = if shape.one_way { builder.active_hooks(rp::ActiveHooks::MODIFY_SOLVER_CONTACTS) } else { builder };
    builder
        .translation(vector(offset))
        .friction(real(f64::from(shape.friction)))
        .restitution(real(f64::from(shape.restitution)))
        .sensor(shape.trigger)
        .active_events(rp::ActiveEvents::COLLISION_EVENTS)
}

/// A world matrix's scale, turn about Z and place on the plane.
fn pose_parts(world: DMat4) -> (DVec3, f64, DVec3) {
    let (scale, rotation, translation) = world.to_scale_rotation_translation();
    (scale, turn_about_z(rotation), translation.with_z(0.0))
}

/// A world matrix laid on the plane: its X and Y, its turn about Z and its scale.
fn on_plane(world: DMat4) -> DMat4 {
    let (scale, rotation, translation) = world.to_scale_rotation_translation();
    DMat4::from_scale_rotation_translation(scale, DQuat::from_rotation_z(turn_about_z(rotation)), translation.with_z(0.0))
}

/// The joint a Joint 2D asks for, between the object's body (world matrix `world1`) and what it
/// holds on to (`world2`; `None` for the world, a fixed body at the origin).
fn joint_data(settings: &Joint2d, world1: DMat4, world2: Option<DMat4>) -> rp::GenericJoint {
    let (_, turn1, position1) = pose_parts(world1);
    let (turn2, position2) = world2.map_or((0.0, DVec3::ZERO), |w| {
        let (_, turn, position) = pose_parts(w);
        (turn, position)
    });
    let (rotation1, rotation2) = (DQuat::from_rotation_z(turn1), DQuat::from_rotation_z(turn2));
    // The anchor, in the object's own space (with its scale), where it is on the plane.
    let anchor_world = on_plane(world1).transform_point3(DVec3::new(f64::from(settings.anchor[0]), f64::from(settings.anchor[1]), 0.0)).with_z(0.0);
    let anchor1 = rotation1.inverse() * (anchor_world - position1);
    let anchor2 = rotation2.inverse() * (anchor_world - position2);
    let (sin, cos) = f64::from(settings.angle).to_radians().sin_cos();
    let axis1 = DVec3::new(cos, sin, 0.0);
    let axis2 = rotation2.inverse() * (rotation1 * axis1);
    // Rapier measures the second body against the first: the object is the second, so a slider's
    // limits and a motor's speed are the object's own movement.
    let mut data = match settings.kind {
        JointKind2d::Fixed => {
            let mut data = rp::FixedJointBuilder::new().build().data;
            // Held in the turn they have now, too.
            data.set_local_frame1(rp::Pose::new(vector(anchor2), real(turn1 - turn2)));
            data.set_local_frame2(rp::Pose::new(vector(anchor1), real(0.0)));
            data
        }
        JointKind2d::Hinge => {
            let mut data = rp::RevoluteJointBuilder::new().build().data;
            data.set_local_anchor1(vector(anchor2));
            data.set_local_anchor2(vector(anchor1));
            data
        }
        JointKind2d::Slider => {
            let mut data = rp::PrismaticJointBuilder::new(vector(axis2)).build().data;
            data.set_local_axis1(vector(axis2));
            data.set_local_axis2(vector(axis1));
            data.set_local_anchor1(vector(anchor2));
            data.set_local_anchor2(vector(anchor1));
            data
        }
    };
    drive(&mut data, settings);
    // The two bodies pass through each other: touching where they are joined (planks side by
    // side, a door in its frame), their contacts would fight the joint and shake them.
    data.contacts_enabled = false;
    data
}

/// How hard a motor pulls toward its speed (Rapier's velocity factor), within its force.
const MOTOR_STRENGTH: f64 = 10.0;

/// A hinge's or slider's limits and motor, from the component: degrees for a hinge, units for a slider.
fn drive(data: &mut rp::GenericJoint, settings: &Joint2d) {
    let (axis, unit) = match settings.kind {
        JointKind2d::Hinge => (rp::JointAxis::AngX, std::f64::consts::PI / 180.0),
        JointKind2d::Slider => (rp::JointAxis::LinX, 1.0),
        JointKind2d::Fixed => return,
    };
    // Without limits or a motor the axis is left free: Rapier counts a limit or motor once it is set.
    if settings.limited {
        data.set_limits(axis, [real(f64::from(settings.lower) * unit), real(f64::from(settings.upper) * unit)]);
    } else {
        data.limit_axes.remove(axis.into());
    }
    if settings.motor_force == 0.0 {
        data.motor_axes.remove(axis.into());
    } else {
        data.set_motor_velocity(axis, real(f64::from(settings.motor_speed) * unit), real(MOTOR_STRENGTH));
        data.set_motor_max_force(axis, real(f64::from(settings.motor_force)));
    }
}

/// Whether two Joint 2D components make the same joint, differing at most in limits and motor.
fn same_joint(a: &Joint2d, b: &Joint2d) -> bool {
    a.kind == b.kind && a.connected == b.connected && a.anchor == b.anchor && a.angle == b.angle
}

impl World {
    /// Joints for objects that have a Joint 2D and a body, once what they hold on to has a body
    /// (or at once, for the world). Changed limits and motors apply to the joint; other changes
    /// make it again where the bodies are now.
    fn sync_joints(&mut self, scene: &Scene) {
        // A joint whose other body went (its object deleted or switched off) went with it, and is
        // made again once that body is back.
        let mut stale: Vec<StableId> = self
            .joints
            .iter()
            .filter(|(id, (handle, _))| !self.bodies.contains_key(id) || scene.get::<Joint2d>(**id).is_none() || !self.world.impulse_joints.contains(*handle))
            .map(|(id, _)| *id)
            .collect();
        stale.sort_unstable();
        for id in stale {
            if let Some((handle, _)) = self.joints.remove(&id) {
                self.world.impulse_joints.remove(handle, true);
            }
        }
        let mut wanted: Vec<(StableId, Joint2d)> = self.bodies.keys().filter_map(|id| scene.get::<Joint2d>(*id).map(|j| (*id, j.clone()))).collect();
        if wanted.is_empty() {
            return;
        }
        wanted.sort_unstable_by_key(|(id, _)| *id);
        let objects = scene.active_world_matrices();
        for (id, settings) in wanted {
            if let Some((handle, made)) = self.joints.get(&id).cloned() {
                if made == settings {
                    continue;
                }
                if same_joint(&made, &settings) {
                    if let Some(joint) = self.world.impulse_joints.get_mut(handle, true) {
                        drive(&mut joint.data, &settings);
                    }
                    self.joints.insert(id, (handle, settings));
                    continue;
                }
                self.world.impulse_joints.remove(handle, true);
                self.joints.remove(&id);
            }
            let Some(&(_, world1)) = objects.iter().find(|(o, _)| *o == id) else { continue };
            let Some(body1) = self.bodies.get(&id).map(|b| b.handle) else { continue };
            let (body2, world2) = if settings.connected.trim().is_empty() {
                (self.ground(), None)
            } else {
                // The first other object with that name, once it has a body.
                let Some(&(other, world2)) = objects.iter().find(|(o, _)| *o != id && scene.name(*o) == Some(settings.connected.trim())) else { continue };
                let Some(body2) = self.bodies.get(&other).map(|b| b.handle) else { continue };
                (body2, Some(world2))
            };
            let handle = self.world.impulse_joints.insert(body2, body1, joint_data(&settings, world1, world2), true);
            self.joints.insert(id, (handle, settings));
        }
    }

    /// A fixed body at the origin that joints to the world hold on to.
    fn ground(&mut self) -> rp::RigidBodyHandle {
        *self.ground.get_or_insert_with(|| self.world.bodies.insert(rp::RigidBodyBuilder::fixed()))
    }
}
