//! Splines in play mode and in the views: Follow Spline moves its object along a spline each step,
//! scripts sample the scene's splines (`spline_sample`), and Spread Along Spline draws copies of a
//! model or a prefab along one. Without the `splines` feature, or with the module turned off,
//! none of it happens.
//!
//! Spread Along Spline draws its copies as instances, the way Scatter does, instead of making
//! child objects: they follow every edit of the spline at once, add nothing to the hierarchy or
//! the file, and cost one draw item a part. The price is that copies are only drawn: they do not
//! collide or run scripts. `spline.spread.makeObjects` turns them into child objects that do
//! ([`spread_to_objects`]).

#[cfg(feature = "splines")]
pub(crate) use imp::{PlaySplines, Splines, draw, spread_to_objects};
pub(crate) use imp::{before_scripts, follow, place_at_start};

#[cfg(feature = "splines")]
mod imp {
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::time::SystemTime;

    use bayleaf_core::StableId;
    use bayleaf_core::math::{DMat3, DMat4, DQuat, DVec3, Mat4, Vec4};
    use bayleaf_render::{AssetSource, CameraView, DrawItem, Look, WHOLE_IMAGE};
    use bayleaf_scene::Scene;
    use bayleaf_scene::components::SceneComponent;
    use bayleaf_scene::components::{Mesh, Shape, Transform};
    use bayleaf_scene::spline::{FollowSpline, Spline, SplineFacing, SplineRepeat, SpreadAlongSpline};
    use bayleaf_spline::{Curve, Sample};

    use crate::spline_cmds::{local_curve, named};
    use crate::{Level, Session};

    /// Most draw items one Spread Along Spline adds to a frame.
    const MAX_DRAWN: usize = 50_000;

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A spline's curve in world space, kept until the spline or its placement changes.
    struct Held {
        spline: Spline,
        world: DMat4,
        curve: Option<Arc<Curve>>,
    }

    /// The scene's curves in world space, by object, made again only for what changed.
    #[derive(Default)]
    pub(crate) struct Curves(HashMap<StableId, Held>);

    impl Curves {
        /// Brings the curves up to date with `scene`.
        fn refresh(&mut self, scene: &Scene) {
            // A scene without splines is not walked each step.
            if !scene.any_has::<Spline>() {
                self.0.clear();
                return;
            }
            let mut seen = HashSet::new();
            for (id, world) in scene.world_matrices() {
                let Some(spline) = scene.get::<Spline>(id) else { continue };
                seen.insert(id);
                if self.0.get(&id).is_some_and(|held| held.world == world && held.spline == *spline) {
                    continue;
                }
                let curve = local_curve(spline).and_then(|c| c.transformed(world).ok()).filter(|c| !c.points().is_empty()).map(Arc::new);
                self.0.insert(id, Held { spline: spline.clone(), world, curve });
            }
            self.0.retain(|id, _| seen.contains(id));
        }

        fn get(&self, id: StableId) -> Option<&Arc<Curve>> {
            self.0.get(&id).and_then(|held| held.curve.as_ref())
        }
    }

    /// What play mode keeps of splines: their curves and how far each follower went.
    #[derive(Default)]
    pub(crate) struct PlaySplines {
        curves: Curves,
        /// Each follower's way along its spline, unfolded: back and forth reads it folded.
        travel: HashMap<StableId, f64>,
        /// Followers already told why they cannot move.
        told: HashSet<StableId>,
        /// Each follower's Start as last seen: a changed one (a cutscene's key) puts it there.
        starts: HashMap<StableId, f32>,
    }

    /// The scene's splines for scripts, as the step begins.
    pub(crate) fn before_scripts(session: &mut Session) {
        if !crate::modules::is_on(session, "splines") {
            return;
        }
        let Some(play) = session.play.as_mut() else { return };
        play.splines.curves.refresh(&session.scene);
        let curves: HashMap<StableId, Arc<Curve>> =
            play.splines.curves.0.iter().filter_map(|(id, held)| Some((*id, Arc::clone(held.curve.as_ref()?)))).collect();
        let sample: bayleaf_script::SplineSampler = Box::new(move |object, distance| {
            let curve = curves.get(&object)?;
            let at = curve.sample(distance)?;
            Some(bayleaf_script::SplineSample {
                position: at.position.to_array(),
                direction: at.direction.as_vec3().to_array(),
                up: at.up.as_vec3().to_array(),
                length: curve.length(),
            })
        });
        play.host.set_splines(bayleaf_script::SplineView { sample: Some(sample) });
    }

    /// Where a follower is along a spline `length` long after going `travel`, and whether it is
    /// going the way the spline runs.
    fn fold(repeat: SplineRepeat, travel: f64, length: f64) -> (f64, bool) {
        if length <= 0.0 {
            return (0.0, true);
        }
        match repeat {
            SplineRepeat::Loop => (travel.rem_euclid(length), true),
            SplineRepeat::Once => (travel.clamp(0.0, length), true),
            SplineRepeat::BackAndForth => {
                let u = travel.rem_euclid(2.0 * length);
                if u <= length { (u, true) } else { (2.0 * length - u, false) }
            }
        }
    }

    /// Moves every Follow Spline's object along its spline by `dt` seconds.
    pub(crate) fn follow(session: &mut Session, dt: f32) {
        if !crate::modules::is_on(session, "splines") {
            return;
        }
        let Some(play) = session.play.as_mut() else { return };
        let state = &mut play.splines;
        state.curves.refresh(&session.scene);
        // A scene without Follow Splines is not walked.
        let followers: Vec<(StableId, FollowSpline)> = if session.scene.any_has::<FollowSpline>() {
            session.scene.world_matrices().into_iter().filter_map(|(id, _)| Some((id, session.scene.get::<FollowSpline>(id)?.clone()))).collect()
        } else {
            Vec::new()
        };
        state.travel.retain(|id, _| followers.iter().any(|(f, _)| f == id));
        state.starts.retain(|id, _| followers.iter().any(|(f, _)| f == id));
        let mut problems = Vec::new();
        // One switched off waits where it is on its way, and goes on when switched on again.
        let followers: Vec<(StableId, FollowSpline)> = followers.into_iter().filter(|(id, _)| session.scene.is_active(*id)).collect();
        for (id, settings) in followers {
            let target = if settings.spline.trim().is_empty() { session.scene.parent(id) } else { named(&session.scene, &settings.spline) };
            let curve = match target {
                Some(t) if t == id || session.scene.is_inside(t, id) => Err("it follows a spline that moves with it"),
                Some(t) => state.curves.get(t).cloned().ok_or("the spline it follows has no points, or none there"),
                None => Err("it finds no spline to follow"),
            };
            let curve = match curve {
                Ok(curve) => curve,
                Err(why) => {
                    if state.told.insert(id) {
                        problems.push((id, why));
                    }
                    continue;
                }
            };
            let length = curve.length();
            let moved = state.starts.insert(id, settings.start).is_some_and(|before| before != settings.start);
            let travel = state.travel.entry(id).or_insert(f64::from(settings.start));
            if moved {
                *travel = f64::from(settings.start);
            }
            *travel += f64::from(settings.speed) * f64::from(dt);
            let (at, ahead) = fold(settings.repeat, *travel, length);
            if settings.repeat == SplineRepeat::Once {
                *travel = at;
            }
            let Some(sample) = curve.sample(at) else { continue };
            let forward = ahead == (settings.speed >= 0.0);
            place(&mut session.scene, id, &sample, forward, settings.facing);
        }
        for (id, why) in problems {
            let who = session.scene.name(id).unwrap_or("Object").to_owned();
            session.say(Level::Error, crate::msg!("[{who}] Follow Spline does not move: {why}", who = who, why = why));
        }
    }

    /// Puts the Follow Spline objects among `ids` where their Start says along their splines, at
    /// once: a cutscene's pose in the editor, where nothing follows. Those that find no spline
    /// stay put.
    pub(crate) fn place_at_start(session: &mut Session, ids: &[StableId]) {
        if !crate::modules::is_on(session, "splines") {
            return;
        }
        let followers: Vec<(StableId, FollowSpline)> = ids.iter().filter_map(|id| Some((*id, session.scene.get::<FollowSpline>(*id)?.clone()))).collect();
        if followers.is_empty() {
            return;
        }
        let mut curves = Curves::default();
        curves.refresh(&session.scene);
        for (id, settings) in followers {
            let target = if settings.spline.trim().is_empty() { session.scene.parent(id) } else { named(&session.scene, &settings.spline) };
            let Some(curve) = target.filter(|t| *t != id && !session.scene.is_inside(*t, id)).and_then(|t| curves.get(t).cloned()) else { continue };
            let (at, ahead) = fold(settings.repeat, f64::from(settings.start), curve.length());
            let Some(sample) = curve.sample(at) else { continue };
            place(&mut session.scene, id, &sample, ahead == (settings.speed >= 0.0), settings.facing);
        }
    }

    /// The turn that makes -Z run along `direction` with +Y toward `up`, or only about Y (`flat`).
    fn turn_toward(direction: DVec3, up: DVec3, flat: bool) -> Option<DQuat> {
        if flat {
            let level = DVec3::new(direction.x, 0.0, direction.z);
            return (level.length_squared() > 1e-12).then(|| DQuat::from_rotation_y((-level.x).atan2(-level.z)));
        }
        let back = -direction.normalize_or_zero();
        let side = up.cross(back).normalize_or_zero();
        if back == DVec3::ZERO || side == DVec3::ZERO {
            return None;
        }
        Some(DQuat::from_mat3(&DMat3::from_cols(side, back.cross(side), back)))
    }

    /// Puts object `id` at the sample (world space), turned as `facing` says.
    fn place(scene: &mut Scene, id: StableId, at: &Sample, forward: bool, facing: SplineFacing) {
        let world = scene.world_matrix(id).unwrap_or(DMat4::IDENTITY);
        let (scale, rotation, _) = world.to_scale_rotation_translation();
        let direction = if forward { at.direction } else { -at.direction };
        let turn = match facing {
            SplineFacing::None => None,
            SplineFacing::Forward => turn_toward(direction, at.up, false),
            SplineFacing::Flat => turn_toward(direction, at.up, true),
        };
        let placed = DMat4::from_scale_rotation_translation(scale, turn.unwrap_or(rotation), at.position);
        let local = match scene.parent(id).and_then(|p| scene.world_matrix(p)) {
            Some(parent) if parent.determinant().abs() > 1e-12 => parent.inverse() * placed,
            _ => placed,
        };
        let Some(mut t) = scene.get::<Transform>(id).cloned() else { return };
        if turn.is_some() {
            t = Transform { scale: t.scale, ..Transform::from_matrix(local) };
        } else {
            t.position = local.w_axis.truncate().to_array();
        }
        let _ = scene.set(id, t);
    }

    /// One part a copy draws: a model placed relative to the copy.
    #[derive(Clone)]
    struct Part {
        relative: DMat4,
        model: String,
        node: String,
        color: [f32; 4],
        material: String,
        metallic: f32,
        roughness: f32,
    }

    /// A prefab's parts, with its file's time when they were read.
    type PrefabParts = (Option<SystemTime>, Arc<Vec<Part>>);

    /// A Spread Along Spline's copies as last placed.
    struct Spread {
        key: (Spline, DMat4, SpreadAlongSpline),
        copies: Arc<Vec<DMat4>>,
    }

    /// What the views drew of splines: each spread's copies, and each prefab's parts by file.
    #[derive(Default)]
    pub(crate) struct Splines {
        spreads: Mutex<HashMap<StableId, Spread>>,
        prefabs: Mutex<HashMap<String, PrefabParts>>,
        /// Each Bend Along Spline's bent model.
        pub(crate) bends: crate::spline_bend::Bends,
    }

    /// Where each copy goes, in world space: along `curve` from `start` every `spacing`, turned to
    /// run along it when `align`.
    fn copies(curve: &Curve, spread: &SpreadAlongSpline) -> Vec<DMat4> {
        let scale = DVec3::splat(f64::from(spread.scale));
        curve
            .spaced(f64::from(spread.start), f64::from(spread.spacing), bayleaf_scene::spline::MAX_COPIES)
            .iter()
            .map(|s| {
                let turn = if spread.align { turn_toward(s.direction, s.up, false).unwrap_or(DQuat::IDENTITY) } else { DQuat::IDENTITY };
                DMat4::from_scale_rotation_translation(scale, turn, s.position)
            })
            .collect()
    }

    fn prefab_parts(session: &Session, source: &str) -> Arc<Vec<Part>> {
        let full: Option<PathBuf> = session.allowed(&session.script_dir().join(source), crate::confine::Access::Read).ok();
        let modified = full.as_deref().and_then(bayleaf_core::files::modified);
        let mut cache = lock(&session.splines.prefabs);
        if let Some((when, parts)) = cache.get(source)
            && *when == modified
        {
            return Arc::clone(parts);
        }
        let parts = Arc::new(crate::prefab_cmds::read_prefab(session, source).map(|objects| parts_of(&objects)).unwrap_or_default());
        cache.insert(source.to_owned(), (modified, Arc::clone(&parts)));
        parts
    }

    /// The Meshes with a model in a prefab's objects, placed relative to its root.
    fn parts_of(objects: &[bayleaf_scene::doc::ObjectDoc]) -> Vec<Part> {
        let mut placed: HashMap<StableId, DMat4> = HashMap::new();
        let mut parts = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            let own =
                object.components.get("transform").and_then(|v| serde_json::from_value::<Transform>(v.clone()).ok()).map_or(DMat4::IDENTITY, |t| t.matrix());
            // The root's own placement is the copy's.
            let relative = match object.parent.and_then(|p| placed.get(&p)) {
                Some(parent) => *parent * own,
                None if i == 0 => DMat4::IDENTITY,
                None => own,
            };
            placed.insert(object.id, relative);
            let Some(mesh) = object.components.get("mesh").and_then(|v| serde_json::from_value::<Mesh>(v.clone()).ok()) else { continue };
            if mesh.model.is_empty() {
                continue;
            }
            parts.push(Part {
                relative,
                model: mesh.model,
                node: mesh.node,
                color: mesh.color,
                material: mesh.material,
                metallic: mesh.metallic,
                roughness: mesh.roughness,
            });
        }
        parts
    }

    /// Adds what object `id`'s Spread Along Spline draws to a frame (see
    /// [`AssetSource::module_items`]): `world` is the object in the frame's coordinates.
    pub(crate) fn draw(
        session: &Session,
        scene: &Scene,
        id: StableId,
        world: Mat4,
        camera: &CameraView,
        assets: &mut dyn AssetSource,
        items: &mut Vec<DrawItem>,
    ) {
        if !crate::modules::is_on(session, "splines") {
            return;
        }
        let Some(spread) = scene.get::<SpreadAlongSpline>(id) else { return };
        let Some(copies) = placed_copies(session, scene, id, spread) else { return };
        let parts = if spread.prefab.is_empty() {
            Arc::new(vec![Part {
                relative: DMat4::IDENTITY,
                model: spread.model.clone(),
                node: String::new(),
                color: spread.color,
                material: String::new(),
                metallic: 0.0,
                roughness: 0.8,
            }])
        } else {
            prefab_parts(session, &spread.prefab)
        };
        // The copies are in world space; the frame places the object by `world`.
        let own = scene.world_matrix(id).unwrap_or(DMat4::IDENTITY);
        if own.determinant().abs().partial_cmp(&1e-18) != Some(std::cmp::Ordering::Greater) {
            return;
        }
        let to_frame = world * own.inverse().as_mat4();
        let limit = items.len().saturating_add(MAX_DRAWN);
        for part in parts.iter() {
            let mesh = if part.node.is_empty() { assets.model(&part.model) } else { assets.model_node(&part.model, &part.node) };
            // A model that cannot be read draws its basic shape, as a Mesh's does.
            let shape = Shape::of_model(&part.model).unwrap_or_default();
            let material = if part.material.is_empty() { None } else { assets.material(&part.material) };
            for copy in copies.iter() {
                let model = to_frame * (*copy * part.relative).as_mat4();
                let detail = mesh.as_ref().map(|m| bayleaf_render::at_detail(Arc::clone(m), model, camera));
                if items.len().saturating_add(detail.as_ref().map_or(1, |d| d.parts.len().max(1))) > limit {
                    return;
                }
                let item = DrawItem {
                    object: id,
                    shape,
                    model,
                    color: Vec4::from(part.color),
                    metallic: part.metallic,
                    roughness: part.roughness,
                    unlit: false,
                    material: material.clone(),
                    mesh: detail.clone(),
                    textures: Vec::new(),
                    part: None,
                    additive: false,
                    look: Look::PLAIN,
                    uv_rect: WHOLE_IMAGE,
                    skin: None,
                    sprite: None,
                    fade: None,
                    text: None,
                };
                bayleaf_render::push_parts(items, item, detail.as_ref());
            }
        }
    }

    /// Most objects one Spread Along Spline is turned into.
    pub(crate) const MAX_OBJECTS: usize = 2000;

    /// What each object made from a spread's copy collides with.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub(crate) enum CopyCollider {
        /// No Collider.
        None,
        /// A box of the copy's size.
        Box,
        /// The model's triangles as they are (copies stay still).
        #[default]
        Mesh,
        /// The convex shape round the model's points.
        Convex,
    }

    /// Turns object `id`'s Spread Along Spline into child objects, one for each copy where it is
    /// drawn: a Mesh of the model (with a Collider as `collider` says) or a linked copy of the
    /// prefab. The component is taken away, so nothing is drawn twice. Returns the new objects.
    /// On a refusal or a failure partway, the scene is as it was.
    pub(crate) fn spread_to_objects(session: &mut Session, id: StableId, collider: CopyCollider) -> Result<Vec<StableId>, crate::CommandError> {
        use crate::CommandError;
        let spread = session
            .scene
            .get::<SpreadAlongSpline>(id)
            .cloned()
            .ok_or_else(|| CommandError::Said(crate::msg!("object {id} has no Spread Along Spline", id = id)))?;
        let target = if spread.spline.trim().is_empty() { Some(id) } else { named(&session.scene, &spread.spline) };
        let curve = target
            .and_then(|t| Some((session.scene.get::<Spline>(t)?, session.scene.world_matrix(t)?)))
            .and_then(|(spline, world)| local_curve(spline)?.transformed(world).ok())
            .filter(|c| !c.points().is_empty())
            .ok_or_else(|| CommandError::Said(crate::msg!("the Spread Along Spline finds no spline with points to spread along")))?;
        let placed = copies(&curve, &spread);
        if placed.is_empty() {
            return Err(CommandError::Said(crate::msg!("the Spread Along Spline places no copies")));
        }
        if placed.len() > MAX_OBJECTS {
            return Err(CommandError::Said(crate::msg!(
                "the Spread Along Spline places {count} copies, more than the {limit} it can turn into objects; space them wider first",
                count = placed.len(),
                limit = MAX_OBJECTS
            )));
        }
        let own = session.scene.world_matrix(id).unwrap_or(DMat4::IDENTITY);
        if own.determinant().abs().partial_cmp(&1e-18) != Some(std::cmp::Ordering::Greater) {
            return Err(CommandError::Said(crate::msg!("object {id} is scaled to nothing, so copies cannot be placed in it", id = id)));
        }
        let before = session.scene.to_doc();
        let made = make_objects(session, id, &spread, &placed, own.inverse(), collider);
        if made.is_err() {
            session.scene = Scene::from_doc(&before).map_err(|e| CommandError::Failed(e.to_string()))?;
        }
        made
    }

    fn make_objects(
        session: &mut Session,
        id: StableId,
        spread: &SpreadAlongSpline,
        placed: &[DMat4],
        to_own: DMat4,
        collider: CopyCollider,
    ) -> Result<Vec<StableId>, crate::CommandError> {
        use bayleaf_scene::components::{Collider, ColliderShape};
        let name = session.scene.name(id).unwrap_or("Copy").to_owned();
        let mut made = Vec::with_capacity(placed.len());
        for (i, copy) in placed.iter().enumerate() {
            let child = if spread.prefab.is_empty() {
                let child = session.scene.create_object(Some(id), &format!("{name} {}", i + 1))?;
                let mesh = Mesh { model: spread.model.clone(), color: spread.color, ..Mesh::default() };
                session.scene.set(child, mesh)?;
                let shape = match collider {
                    CopyCollider::None => None,
                    CopyCollider::Box => Some(ColliderShape::Box),
                    CopyCollider::Mesh => Some(ColliderShape::Mesh),
                    CopyCollider::Convex => Some(ColliderShape::Convex),
                };
                if let Some(shape) = shape {
                    session.scene.set(child, Collider { shape, ..Collider::default() })?;
                }
                child
            } else {
                crate::prefab_cmds::place(session, std::path::Path::new(&spread.prefab), Some(id), None)?
            };
            session.scene.set(child, Transform::from_matrix(to_own * *copy))?;
            made.push(child);
        }
        session.scene.remove_component(id, SpreadAlongSpline::NAME)?;
        Ok(made)
    }

    /// Where object `id`'s copies go, in world space, made again only when the spline, its
    /// placement or the spread's settings changed.
    fn placed_copies(session: &Session, scene: &Scene, id: StableId, spread: &SpreadAlongSpline) -> Option<Arc<Vec<DMat4>>> {
        let target = if spread.spline.trim().is_empty() { Some(id) } else { named(scene, &spread.spline) }?;
        let spline = scene.get::<Spline>(target)?;
        let world = scene.world_matrix(target)?;
        let key = (spline.clone(), world, spread.clone());
        let mut cache = lock(&session.splines.spreads);
        if let Some(kept) = cache.get(&id)
            && kept.key == key
        {
            return Some(Arc::clone(&kept.copies));
        }
        let curve = local_curve(spline)?.transformed(world).ok()?;
        let copies = Arc::new(copies(&curve, spread));
        cache.insert(id, Spread { key, copies: Arc::clone(&copies) });
        Some(copies)
    }
}

#[cfg(feature = "splines")]
pub(crate) use imp::CopyCollider;

#[cfg(not(feature = "splines"))]
mod imp {
    pub(crate) fn before_scripts(_: &mut crate::Session) {}

    pub(crate) fn follow(_: &mut crate::Session, _: f32) {}

    pub(crate) fn place_at_start(_: &mut crate::Session, _: &[bayleaf_core::StableId]) {}
}
