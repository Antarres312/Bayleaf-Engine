// The 3D world on one Rapier 3D build. Included twice by lib.rs: in `single` (rapier3d, f32)
// and in `double` (rapier3d-f64, f64), each of which defines `rp`, `Real`, `real` and `wide`.

struct Body {
    handle: rp::RigidBodyHandle,
    kind: BodyKind,
    /// The object's world scale when the body was made; physics moves and turns, it does not scale.
    scale: DVec3,
    /// A walking character, moved by its controller rather than by forces.
    character: Option<Walker>,
    /// The transform the last step wrote for a dynamic body or a character; a different one at the
    /// next step means a script or a command moved the object, and the body goes there.
    placed: Option<Transform>,
    /// A dynamic body's or character's place and turn before its last step, which frames between
    /// steps show it coming from; none until it steps after being made or moved.
    before: Option<(DVec3, DQuat)>,
}

/// A character's controller and what scripts asked of it.
/// What a character carries along each axis: all three.
const CARRY_PLANE: DVec3 = DVec3::ONE;

struct Walker {
    controller: ctl::KinematicCharacterController,
    shape: rp::SharedShape,
    /// Walking velocity scripts set, world units per second.
    walk: DVec3,
    /// Velocity it carries from step to step, world units per second: jumps, falls and pushes.
    carried: DVec3,
    /// How strongly gravity pulls it (1 as the world's gravity).
    gravity_scale: f64,
    /// Fastest it falls along gravity; 0 for no limit.
    max_fall: f64,
    grounded: bool,
}

pub(crate) struct World {
    world: rp::PhysicsWorld,
    bodies: HashMap<StableId, Body>,
    owners: HashMap<rp::ColliderHandle, StableId>,
    events: Receiver<rp::CollisionEvent>,
    collector: rp::ChannelEventCollector,
    /// The game's time not yet stepped; below zero, how far the world is ahead of the game. The
    /// world steps ahead, and frames show its moving bodies between their last two steps.
    pending: f32,
    /// Joints made, by the object whose Joint asked for them, with the settings they were made with.
    joints: HashMap<StableId, (rp::ImpulseJointHandle, Joint)>,
    /// A fixed body at the origin that joints to the world hold on to, once one does.
    ground: Option<rp::RigidBodyHandle>,
    /// Which layers meet which.
    layers: crate::LayerTable,
    /// The shapes Colliders take from models.
    models: crate::ColliderModels,
    /// Terrains' height fields, by object.
    heightfields: crate::HeightFields,
    /// Scattered things that collide, by object.
    uprights: crate::Uprights,
    /// Surfaces made for objects elsewhere, by object.
    surfaces: crate::Surfaces,
}

fn vector(v: DVec3) -> rp::Vector {
    rp::Vector::new(real(v.x), real(v.y), real(v.z))
}

fn from_vector(v: rp::Vector) -> DVec3 {
    DVec3::new(wide(v.x), wide(v.y), wide(v.z))
}

/// A body's place and turn in the world.
fn place_of(rb: &rp::RigidBody) -> (DVec3, DQuat) {
    let r = rb.rotation();
    (from_vector(rb.translation()), DQuat::from_xyzw(wide(r.x), wide(r.y), wide(r.z), wide(r.w)))
}

/// A world matrix as a Rapier pose (translation and rotation) and the scale it leaves out.
fn pose_of(world: DMat4) -> (rp::Pose, DVec3) {
    let (scale, rotation, translation) = world.to_scale_rotation_translation();
    let rotation = rp::Rotation::from_xyzw(real(rotation.x), real(rotation.y), real(rotation.z), real(rotation.w));
    (rp::Pose::from_parts(vector(translation), rotation), scale)
}

/// What a body is made with, from a Rigid Body or a Rigid Body 2D.
struct Settings {
    kind: BodyKind,
    mass: f32,
    gravity_scale: f32,
    lock_rotation: bool,
}

impl World {
    /// A world with `gravity`, where the layers meet as `layers` says.
    pub(crate) fn build(
        scene: &Scene,
        gravity: [f64; 3],
        layers: crate::LayerTable,
        (models, heightfields, uprights, surfaces): (crate::ColliderModels, crate::HeightFields, crate::Uprights, crate::Surfaces),
    ) -> Self {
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
            layers,
            models,
            heightfields,
            uprights,
            surfaces,
        };
        #[cfg(not(target_arch = "wasm32"))]
        physics.world.set_thread_pool(crate::pool::shared());
        physics.sync_objects(scene);
        // Scene queries (raycasts) work before the first step: a step of no time fills them in.
        physics.world.integration_parameters.dt = real(0.0);
        physics.world.step_with_events(&(), &physics.collector);
        physics.world.integration_parameters.dt = real(f64::from(STEP));
        physics
    }

    /// Height fields for Terrains that joined the scene after the world was built (a streamed
    /// area's); each becomes a body at the next step. One the world has already is kept.
    pub(crate) fn add_grounds(&mut self, more: crate::HeightFields, uprights: crate::Uprights) {
        for (id, field) in more {
            self.heightfields.entry(id).or_insert(field);
        }
        for (id, things) in uprights {
            self.uprights.entry(id).or_insert(things);
        }
    }

    /// Surfaces made for objects that joined the scene after the world was built; each becomes a
    /// fixed body at the next step. One the world has already is kept.
    pub(crate) fn add_surfaces(&mut self, more: crate::Surfaces) {
        for (id, surface) in more {
            self.surfaces.entry(id).or_insert(surface);
        }
    }

    /// How many upright colliders of scattered things the world was given.
    pub(crate) fn uprights_given(&self) -> usize {
        self.uprights.values().map(|u| u.len()).sum()
    }

    /// Bodies for objects that gained physics, none for objects that are gone.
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
        for &(id, world) in &objects {
            if self.bodies.contains_key(&id) {
                self.follow_kind(scene, id);
                continue;
            }
            let Some((settings, pose, scale, shape, more)) = self.wanted(scene, id, world) else { continue };
            let builder = match settings.kind {
                BodyKind::Dynamic => rp::RigidBodyBuilder::dynamic(),
                BodyKind::Kinematic => rp::RigidBodyBuilder::kinematic_position_based(),
                BodyKind::Static => rp::RigidBodyBuilder::fixed(),
            }
            .pose(pose)
            .gravity_scale(real(f64::from(settings.gravity_scale)))
            .ccd_enabled(settings.kind == BodyKind::Dynamic);
            let builder = if settings.lock_rotation { builder.lock_rotations() } else { builder };
            let handle = self.world.bodies.insert(builder);
            let collider_handle = self.world.insert_collider(shape.mass(real(f64::from(settings.mass))), Some(handle));
            self.owners.insert(collider_handle, id);
            // Scattered things that collide stand on the same body, adding no mass.
            if let Some(more) = more {
                let more_handle = self.world.insert_collider(more.mass(real(0.0)), Some(handle));
                self.owners.insert(more_handle, id);
            }
            self.bodies.insert(id, Body { handle, kind: settings.kind, scale, character: None, placed: None, before: None });
        }
        self.sync_joints(scene);
        self.sync_layers(scene);
    }

    /// Gives object `id`'s body the kind its Rigid Body asks for now, when that changed (a
    /// skeleton's bodies going limp and back). Characters, Terrains and surfaces made for the
    /// object keep theirs.
    fn follow_kind(&mut self, scene: &Scene, id: StableId) {
        if self.heightfields.contains_key(&id) || self.surfaces.contains_key(&id) {
            return;
        }
        let Some(kind) = scene.get::<RigidBody>(id).map(|b| b.kind) else { return };
        let Some(body) = self.bodies.get_mut(&id).filter(|b| b.character.is_none() && b.kind != kind) else { return };
        let Some(rb) = self.world.bodies.get_mut(body.handle) else { return };
        rb.set_body_type(
            match kind {
                BodyKind::Dynamic => rp::RigidBodyType::Dynamic,
                BodyKind::Kinematic => rp::RigidBodyType::KinematicPositionBased,
                BodyKind::Static => rp::RigidBodyType::Fixed,
            },
            true,
        );
        rb.enable_ccd(kind == BodyKind::Dynamic);
        body.kind = kind;
        body.placed = None;
        body.before = None;
    }

    /// The body the object asks for in this world, if any: its settings, its pose, the scale the
    /// pose leaves out, its collider, and the collider of its scattered things that collide when
    /// the body is not only theirs. A character is added here.
    fn wanted(&mut self, scene: &Scene, id: StableId, world: DMat4) -> Option<Wanted> {
        let fixed = |b: Option<(BodyKind, f32, f32, bool)>| {
            let (kind, mass, gravity_scale, lock_rotation) = b.unwrap_or((BodyKind::Static, 1.0, 1.0, false));
            Settings { kind, mass, gravity_scale, lock_rotation }
        };
        let (pose, scale) = pose_of(world);
        if let Some(character) = scene.get::<CharacterBody>(id) {
            self.add_character(id, character, pose, scale);
            return None;
        }
        let scattered = self.uprights.get(&id).filter(|u| !u.is_empty()).map(|u| uprights_for(u, scale.abs()));
        // A Terrain is fixed ground shaped like its height field.
        if let Some(field) = self.heightfields.get(&id) {
            let settings = fixed(None);
            return Some((settings, pose, scale, heightfield_for(field, scale.abs()), scattered));
        }
        // A surface made for it (a bent model) is fixed too, in place of its own Collider.
        if let Some(surface) = self.surfaces.get(&id) {
            let shape = Collider { shape: ColliderShape::Mesh, ..Collider::default() };
            return Some((fixed(None), pose, scale, collider_for(&shape, scale.abs(), Some(&**surface)), scattered));
        }
        let body = scene.get::<RigidBody>(id);
        let collider = scene.get::<Collider>(id);
        if body.is_none() && collider.is_none() {
            // Only scattered things: a fixed body of their own.
            return scattered.map(|shape| (fixed(None), pose, scale, shape, None));
        }
        let settings = fixed(body.map(|b| (b.kind, b.mass, b.gravity_scale, b.lock_rotation)));
        let collider = collider.cloned().unwrap_or_default();
        let model = collider.model_key(scene.get::<Mesh>(id)).and_then(|key| self.models.get(&key));
        let shape = collider_for(&collider, scale.abs(), model.map(|m| &**m));
        Some((settings, pose, scale, shape, scattered))
    }

    /// Makes and drops bodies for what changed in the scene since the last step (objects switched
    /// on or off, added or deleted) and brings scene queries up to date at once, moving nothing.
    pub(crate) fn sync(&mut self, scene: &Scene) {
        self.sync_objects(scene);
        self.world.detect_collisions(&(), &self.collector);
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
                    body.before = self.world.bodies.get(body.handle).map(place_of);
                }
            }
            self.walk_characters();
            self.world.step_with_events(&(), &self.collector);
            self.pending -= STEP;
        }
        let ahead = (-self.pending).max(0.0);
        for (id, body) in &mut self.bodies {
            if body.kind != BodyKind::Dynamic && body.character.is_none() {
                continue;
            }
            let Some(rb) = self.world.bodies.get(body.handle) else { continue };
            let (translation, rotation) = shown(body.before, place_of(rb), ahead);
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

    /// Puts each dynamic body and character whose object was moved since the last step (by a
    /// script's Set Position, a command) where the object now is, keeping its velocity. A
    /// character only turned or sized (a script turning it every step, as a mouse look does) keeps
    /// its place and where it was coming from, so frames between steps stay smooth; its body turns.
    fn follow_moves(&mut self, scene: &Scene) {
        for (id, body) in &mut self.bodies {
            let Some(placed) = &body.placed else { continue };
            let now = scene.get::<Transform>(*id);
            if now == Some(placed) {
                continue;
            }
            if body.character.is_some()
                && let Some(now) = now.filter(|now| now.position == placed.position)
            {
                body.placed = Some(now.clone());
                if let (Some(world), Some(rb)) = (scene.world_matrix(*id), self.world.bodies.get_mut(body.handle)) {
                    let turned = rp::Pose::from_parts(rb.translation(), pose_of(world).0.rotation);
                    rb.set_position(turned, true);
                    rb.set_next_kinematic_position(turned);
                }
                continue;
            }
            body.placed = None;
            body.before = None;
            let Some(world) = scene.world_matrix(*id) else { continue };
            let pose = pose_of(world).0;
            if let Some(rb) = self.world.bodies.get_mut(body.handle) {
                rb.set_position(pose, true);
                if body.character.is_some() {
                    rb.set_next_kinematic_position(pose);
                }
            }
        }
    }

    pub(crate) fn apply_impulse(&mut self, id: StableId, impulse: [f32; 3]) -> bool {
        let v = vector(DVec3::from(impulse.map(f64::from)));
        self.dynamic_body(id).map(|rb| rb.apply_impulse(v, true)).is_some()
    }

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

    /// The largest distance of a moving body from the world's centre.
    pub(crate) fn farthest(&self) -> f64 {
        self.bodies
            .values()
            .filter(|b| b.kind != BodyKind::Static)
            .filter_map(|b| self.world.bodies.get(b.handle))
            .map(|rb| from_vector(rb.translation()).length())
            .fold(0.0, f64::max)
    }

    fn add_character(&mut self, id: StableId, character: &CharacterBody, pose: rp::Pose, scale: DVec3) {
        let radius = f64::from(character.radius);
        let half = (f64::from(character.height) * 0.5 - radius).max(0.0);
        let shape = rp::SharedShape::capsule_y(real(half), real(radius));
        let handle = self.world.bodies.insert(rp::RigidBodyBuilder::kinematic_position_based().pose(pose));
        let collider = rp::ColliderBuilder::new(shape.clone()).active_events(rp::ActiveEvents::COLLISION_EVENTS);
        let collider_handle = self.world.insert_collider(collider, Some(handle));
        self.owners.insert(collider_handle, id);
        let slope = real(f64::from(character.max_slope).to_radians());
        let controller = ctl::KinematicCharacterController {
            up: rp::Vector::new(real(0.0), real(1.0), real(0.0)),
            max_slope_climb_angle: slope,
            min_slope_slide_angle: slope,
            autostep: Some(ctl::CharacterAutostep {
                max_height: ctl::CharacterLength::Absolute(real(f64::from(character.step_height))),
                min_width: ctl::CharacterLength::Absolute(real(radius * 0.5)),
                include_dynamic_bodies: false,
            }),
            snap_to_ground: Some(ctl::CharacterLength::Absolute(real(0.1))),
            ..ctl::KinematicCharacterController::default()
        };
        let walker = Walker { controller, shape, walk: DVec3::ZERO,
            carried: DVec3::ZERO,
            gravity_scale: f64::from(character.gravity_scale),
            max_fall: f64::from(character.max_fall_speed),
            grounded: false,
        };
        self.bodies.insert(id, Body { handle, kind: BodyKind::Kinematic, scale, character: Some(walker), placed: None, before: None });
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
            let desired = (walker.walk + walker.carried) * dt;
            // The character meets only what its layer meets.
            let groups = rb.colliders().first().and_then(|c| self.world.colliders.get(*c)).map(|c| c.collision_groups());
            let filter = rp::QueryFilter { groups, ..rp::QueryFilter::default().exclude_rigid_body(body.handle).exclude_sensors() };
            let queries = self.world.query_pipeline_with_filter(filter);
            let pose = *rb.position();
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

    /// Sets the walking velocity of a character. False when the object is not one.
    pub(crate) fn walk(&mut self, id: StableId, velocity: [f32; 3]) -> bool {
        let Some(walker) = self.bodies.get_mut(&id).and_then(|b| b.character.as_mut()) else { return false };
        walker.walk = DVec3::from(velocity.map(f64::from));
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

    /// The 3D world has no one-way colliders to drop through.
    pub(crate) fn drop_through(&mut self, _id: StableId, _seconds: f32) -> bool {
        false
    }

    /// Moves a body to a world place at once, stopping it (a character also stops falling).
    pub(crate) fn teleport(&mut self, id: StableId, world: DMat4) -> bool {
        let Some(body) = self.bodies.get_mut(&id) else { return false };
        if let Some(walker) = body.character.as_mut() {
            walker.carried = DVec3::ZERO;
        }
        body.before = None;
        let pose = pose_of(world).0;
        let Some(rb) = self.world.bodies.get_mut(body.handle) else { return false };
        rb.set_position(pose, true);
        rb.set_next_kinematic_position(pose);
        rb.set_linvel(vector(DVec3::ZERO), true);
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

    /// The first collider a ray from `origin` along `direction` (unit length) hits within `max`,
    /// leaving out triggers and what `leave` names: the object, the distance and the surface normal.
    pub(crate) fn raycast(&self, origin: DVec3, direction: DVec3, max: f64, leave: crate::Leave<'_>) -> Option<(StableId, f64, DVec3)> {
        let keep = self.keeper(leave);
        let ray = rp::Ray::new(vector(origin), vector(direction));
        let (collider, hit) = self.world.cast_ray_and_get_normal(&ray, real(max), true, self.query_filter(leave, &keep))?;
        Some((*self.owners.get(&collider)?, wide(hit.time_of_impact), from_vector(hit.normal)))
    }

    /// The first collider a shape turned by `rotation` hits when it moves from `origin` along
    /// `direction` (unit length) up to `max`, leaving out triggers and what `leave` names: the
    /// object, the distance its centre went, where it touched and the collider's normal there.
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
        let cast = shared_shape(shape);
        let turn = rp::Rotation::from_xyzw(real(rotation.x), real(rotation.y), real(rotation.z), real(rotation.w));
        let pose = rp::Pose::from_parts(vector(origin), turn);
        let options = ShapeCastOptions {
            max_time_of_impact: real(max),
            target_distance: real(0.0),
            stop_at_penetration: true,
            compute_impact_geometry_on_penetration: true,
        };
        let (collider, hit) = self.world.cast_shape(&pose, vector(direction), &*cast, options, self.query_filter(leave, &keep))?;
        Some((*self.owners.get(&collider)?, wide(hit.time_of_impact), from_vector(hit.witness1), from_vector(hit.normal1)))
    }

    /// The objects whose colliders a shape turned by `rotation` at `centre` touches or holds,
    /// leaving out triggers and what `leave` names. An object with several colliders comes once.
    pub(crate) fn overlap(&self, shape: CastShape, centre: DVec3, rotation: DQuat, leave: crate::Leave<'_>) -> Vec<StableId> {
        let keep = self.keeper(leave);
        let shape = shared_shape(shape);
        let turn = rp::Rotation::from_xyzw(real(rotation.x), real(rotation.y), real(rotation.z), real(rotation.w));
        let pose = rp::Pose::from_parts(vector(centre), turn);
        let mut found: Vec<StableId> =
            self.world.intersect_shape(pose, &*shape, self.query_filter(leave, &keep)).filter_map(|(c, _)| self.owners.get(&c).copied()).collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Every collider a ray from `origin` along `direction` (unit length) meets within `max`,
    /// leaving out triggers and what `leave` names: the object, the distance and the surface normal
    /// where it first meets each, in no order.
    pub(crate) fn raycast_all(&self, origin: DVec3, direction: DVec3, max: f64, leave: crate::Leave<'_>) -> Vec<(StableId, f64, DVec3)> {
        let keep = self.keeper(leave);
        let ray = rp::Ray::new(vector(origin), vector(direction));
        self.world
            .intersect_ray(ray, real(max), true, self.query_filter(leave, &keep))
            .filter_map(|(c, _, hit)| Some((*self.owners.get(&c)?, wide(hit.time_of_impact), from_vector(hit.normal))))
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

    /// Puts every collider in its object's layer, with the layers that layer meets.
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

/// The collision groups of a collider on `layer`: it is in that layer and meets the layers the
/// table says it meets.
fn layer_groups(table: &crate::LayerTable, layer: u8) -> rp::InteractionGroups {
    let bit = 1u32.checked_shl(u32::from(layer)).unwrap_or(0);
    rp::InteractionGroups::new(rp::Group::from_bits_retain(bit), rp::Group::from_bits_retain(table.meets_of(layer)), rp::InteractionTestMode::And)
}

/// The Rapier shape a query asks with.
fn shared_shape(shape: CastShape) -> rp::SharedShape {
    match shape {
        CastShape::Ball(r) => rp::SharedShape::ball(real(r)),
        CastShape::Box(half) => rp::SharedShape::cuboid(real(half.x), real(half.y), real(half.z)),
        CastShape::Capsule(half, r) => rp::SharedShape::capsule_y(real(half), real(r)),
    }
}

/// The Rapier collider for a Collider component, scaled by the object's world scale. A shape
/// from a model takes `model`'s triangles; without them (the model did not read) it is a box of
/// the collider's size.
fn collider_for(shape: &Collider, scale: DVec3, model: Option<&bayleaf_assets::collision::ColliderMesh>) -> rp::ColliderBuilder {
    let size = DVec3::from(shape.extent().map(f64::from)) * scale;
    let offset = DVec3::from(shape.offset.map(f64::from)) * scale;
    let points = |m: &bayleaf_assets::collision::ColliderMesh| -> Vec<rp::Vector> {
        m.positions.iter().map(|p| vector(DVec3::from(p.map(f64::from)) * scale)).collect()
    };
    let from_model = match (shape.shape, model) {
        (ColliderShape::Mesh, Some(m)) => rp::ColliderBuilder::trimesh(points(m), m.triangles.clone()).ok(),
        (ColliderShape::Convex, Some(m)) => rp::ColliderBuilder::convex_hull(&points(m)),
        _ => None,
    };
    let builder = from_model.unwrap_or_else(|| match shape.shape {
        // A plane is a box with no thickness along the axis it faces.
        ColliderShape::Box | ColliderShape::Mesh | ColliderShape::Convex | ColliderShape::Plane => {
            rp::ColliderBuilder::cuboid(real(size.x * 0.5), real(size.y * 0.5), real(size.z * 0.5))
        }
        ColliderShape::Sphere => rp::ColliderBuilder::ball(real(size.x.max(size.y).max(size.z) * 0.5)),
        ColliderShape::Capsule => {
            let radius = size.x.max(size.z) * 0.5;
            rp::ColliderBuilder::capsule_y(real((size.y * 0.5 - radius).max(0.0)), real(radius))
        }
    });
    finish(builder.translation(vector(offset)), shape.friction, shape.restitution, shape.trigger)
}

/// What [`World::wanted`] gives: the body's settings, its pose, the scale the pose leaves out, its
/// collider, and its scattered things' collider when it has more than them.
type Wanted = (Settings, rp::Pose, DVec3, rp::ColliderBuilder, Option<rp::ColliderBuilder>);

/// The Rapier collider for a Terrain's height field, scaled by the object's world scale, its
/// holes' cells left out.
fn heightfield_for(field: &crate::HeightField, scale: DVec3) -> rp::ColliderBuilder {
    let n = field.samples as usize;
    let whole = field.heights.len() == n * n && n >= 2;
    // Rapier keeps the grid column by column, rows along Z and columns along X.
    let heights = if whole { Array2::from_fn(n, n, |z, x| real(f64::from(field.heights[z * n + x]))) } else { Array2::repeat(2, 2, real(0.0)) };
    let size = DVec3::new(f64::from(field.size[0]), f64::from(field.size[1]), f64::from(field.size[2])) * scale;
    let mut shape = ParryHeightField::new(heights, vector(size));
    if whole {
        for &[x, z] in &field.holes {
            if (x as usize) < n - 1 && (z as usize) < n - 1 {
                shape.set_cell_status(z as usize, x as usize, HeightFieldCellStatus::CELL_REMOVED);
            }
        }
    }
    let defaults = Collider::default();
    finish(rp::ColliderBuilder::new(rp::SharedShape::new(shape)), defaults.friction, defaults.restitution, false)
}

/// One collider of upright cylinders for scattered things, scaled by the object's world scale.
fn uprights_for(uprights: &[crate::Upright], scale: DVec3) -> rp::ColliderBuilder {
    let across = scale.x.max(scale.z);
    let parts: Vec<(rp::Pose, rp::SharedShape)> = uprights
        .iter()
        .filter(|u| u.radius > 0.0 && u.height > 0.0 && u.foot.iter().all(|v| v.is_finite()))
        .map(|u| {
            let half = f64::from(u.height) * scale.y * 0.5;
            let middle = DVec3::new(f64::from(u.foot[0]), f64::from(u.foot[1]), f64::from(u.foot[2])) * scale + DVec3::Y * half;
            let pose = rp::Pose::from_parts(vector(middle), rp::Rotation::from_xyzw(real(0.0), real(0.0), real(0.0), real(1.0)));
            (pose, rp::SharedShape::cylinder(real(half), real(f64::from(u.radius) * across)))
        })
        .collect();
    let defaults = Collider::default();
    finish(rp::ColliderBuilder::compound(parts), defaults.friction, defaults.restitution, false)
}

/// What every collider is made with: friction, bounciness, whether it is a trigger, and its events.
fn finish(builder: rp::ColliderBuilder, friction: f32, restitution: f32, trigger: bool) -> rp::ColliderBuilder {
    builder
        .friction(real(f64::from(friction)))
        .restitution(real(f64::from(restitution)))
        .sensor(trigger)
        .active_events(rp::ActiveEvents::COLLISION_EVENTS)
}

/// The joint a Joint component asks for, between the object's body (world matrix `world1`) and
/// what it holds on to (`world2`; `None` for the world, a fixed body at the origin).
fn joint_data(settings: &Joint, world1: DMat4, world2: Option<DMat4>) -> rp::GenericJoint {
    let (_, rotation1, position1) = world1.to_scale_rotation_translation();
    let anchor_world = world1.transform_point3(DVec3::from(settings.anchor.map(f64::from)));
    let anchor1 = rotation1.inverse() * (anchor_world - position1);
    let axis1 = DVec3::from(settings.axis.map(f64::from)).normalize_or(DVec3::Y);
    let (rotation2, position2) = world2.map_or((DQuat::IDENTITY, DVec3::ZERO), |w| {
        let (_, r, t) = w.to_scale_rotation_translation();
        (r, t)
    });
    let anchor2 = rotation2.inverse() * (anchor_world - position2);
    let axis2 = rotation2.inverse() * (rotation1 * axis1);
    // Rapier measures the second body against the first: the object is the second, so a slider's
    // limits and a motor's speed are the object's own movement.
    let mut data = match settings.kind {
        JointKind::Fixed => rp::FixedJointBuilder::new().build().data,
        JointKind::Hinge => rp::RevoluteJointBuilder::new(vector(axis2)).build().data,
        JointKind::Ball => rp::SphericalJointBuilder::new().build().data,
        JointKind::Slider => rp::PrismaticJointBuilder::new(vector(axis2)).build().data,
    };
    match settings.kind {
        // A fixed joint holds the turn they have now; a ball's limits count from it.
        JointKind::Fixed | JointKind::Ball => {
            let turn = rotation2.inverse() * rotation1;
            let rotation = rp::Rotation::from_xyzw(real(turn.x), real(turn.y), real(turn.z), real(turn.w));
            data.set_local_frame1(rp::Pose::from_parts(vector(anchor2), rotation));
            data.set_local_frame2(rp::Pose::from_parts(vector(anchor1), rp::Rotation::IDENTITY));
        }
        JointKind::Hinge | JointKind::Slider => {
            data.set_local_axis1(vector(axis2));
            data.set_local_axis2(vector(axis1));
            data.set_local_anchor1(vector(anchor2));
            data.set_local_anchor2(vector(anchor1));
        }
    }
    drive(&mut data, settings);
    // The two bodies pass through each other: touching where they are joined (planks side by
    // side, a door in its frame), their contacts would fight the joint and shake them.
    data.contacts_enabled = false;
    data
}

/// How hard a motor pulls toward its speed (Rapier's velocity factor), within its force.
const MOTOR_STRENGTH: f64 = 10.0;

/// A hinge's or slider's limits and motor, from the component: degrees for a hinge, units for a slider.
fn drive(data: &mut rp::GenericJoint, settings: &Joint) {
    let (axis, unit) = match settings.kind {
        JointKind::Hinge => (rp::JointAxis::AngX, std::f64::consts::PI / 180.0),
        JointKind::Slider => (rp::JointAxis::LinX, 1.0),
        JointKind::Ball => {
            // A ball turns as far as Lower and Upper (degrees) about each of its axes.
            let unit = std::f64::consts::PI / 180.0;
            for axis in [rp::JointAxis::AngX, rp::JointAxis::AngY, rp::JointAxis::AngZ] {
                if settings.limited {
                    data.set_limits(axis, [real(f64::from(settings.lower) * unit), real(f64::from(settings.upper) * unit)]);
                } else {
                    data.limit_axes.remove(axis.into());
                }
            }
            return;
        }
        JointKind::Fixed => return,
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

/// Whether two Joint components make the same joint, differing at most in limits and motor.
fn same_joint(a: &Joint, b: &Joint) -> bool {
    a.kind == b.kind && a.connected == b.connected && a.anchor == b.anchor && a.axis == b.axis
}

impl World {
    /// The joint the object asks for: its Joint.
    fn joint_of(scene: &Scene, id: StableId) -> Option<Joint> {
        scene.get::<Joint>(id).cloned()
    }

    /// Joints for objects that have a Joint and a body, once what they hold on to has a body (or
    /// at once, for the world). Changed limits and motors apply to the joint; other changes make
    /// it again where the bodies are now.
    fn sync_joints(&mut self, scene: &Scene) {
        // A joint whose other body went (its object deleted or switched off) went with it, and is
        // made again once that body is back.
        let mut stale: Vec<StableId> = self
            .joints
            .iter()
            .filter(|(id, (handle, _))| !self.bodies.contains_key(id) || Self::joint_of(scene, **id).is_none() || !self.world.impulse_joints.contains(*handle))
            .map(|(id, _)| *id)
            .collect();
        stale.sort_unstable();
        for id in stale {
            if let Some((handle, _)) = self.joints.remove(&id) {
                self.world.impulse_joints.remove(handle, true);
            }
        }
        let mut wanted: Vec<(StableId, Joint)> = self.bodies.keys().filter_map(|id| Self::joint_of(scene, *id).map(|j| (*id, j))).collect();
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
                // The first other object with that name, once it has a body: one beside it under
                // the same parent first (a bone of the same skeleton's bodies), then any.
                let named = |o: &StableId| *o != id && scene.name(*o) == Some(settings.connected.trim());
                let Some(&(other, world2)) = objects
                    .iter()
                    .find(|(o, _)| named(o) && scene.parent(*o) == scene.parent(id))
                    .or_else(|| objects.iter().find(|(o, _)| named(o)))
                else {
                    continue;
                };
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
