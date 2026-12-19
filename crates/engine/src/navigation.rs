//! Navigation (M15; the `navigation` feature and module). `navigation.bake` bakes each Navigation
//! Area's walkable ground from the scene's colliders into its `.bnav` file; `navigation.path` finds
//! a way on it. While the game plays, Navigation Agents follow the paths that scripts, behaviours
//! and `navigation.agent.moveTo` ask for, going around each other; an area not baked yet is baked
//! when play starts. Without the feature the commands refuse and say why.
//!
//! [`move_to`], [`stop`] and [`status`] are the same for Rust callers; [`route`] is how a
//! behaviour tree's Move To finds its way (by the object's agent, or along a path it walks itself).

use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_core::math::{DVec3, Vec3};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "navigation.bake",
            label: "Bake Navigation",
            menu: "Object/Bake Navigation",
            shortcut: "",
            params: "{id?}: bakes the walkable ground of the Navigation Area on object id, or of every one in the scene, from the scene's colliders as they stand (3D colliders on the ground; 2D colliders when the area is flat), into each area's baked file (.bnav: the one it names, else one beside the scene, which it then names); returns {baked: [{id, path, cells, seconds}]}",
            prompt: Prompt::None,
            mutates: Mutates::Scene,
            enabled: crate::not_playing,
            run: bake,
        },
        CommandSpec {
            id: "navigation.path",
            label: "Find Navigation Path",
            menu: "",
            shortcut: "",
            params: "{from: [x, y, z], to: [x, y, z]}: a way on the Navigation Areas' walkable ground (as baked; an area not baked yet is baked for the question, and while playing as play baked it) from one world point to the other, around what is in the way (and Navigation Obstacles that cut paths, where they are now) and across open Navigation Links; returns {found, points: [[x, y, z]], length, links: [index of each point reached across a link]}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::always,
            run: path,
        },
        CommandSpec {
            id: "navigation.agent.moveTo",
            label: "Move Agent To",
            menu: "",
            shortcut: "",
            params: "{id, to: [x, y, z]}: sends the Navigation Agent on object id to a world point along a path while the game plays; returns {status: moving | noPath}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::play::playing,
            run: agent_move,
        },
        CommandSpec {
            id: "navigation.agent.stop",
            label: "Stop Agent",
            menu: "",
            shortcut: "",
            params: "{id}: stops the Navigation Agent on object id where it is",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::play::playing,
            run: agent_stop,
        },
        CommandSpec {
            id: "navigation.agent.get",
            label: "Navigation Agents",
            menu: "",
            shortcut: "",
            params: "{id?}: the Navigation Agents while the game plays (the one on object id, or every one): {agents: [{id, name, status: idle | moving | arrived | noPath, position, destination, corners: the corners left to go}]}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::play::playing,
            run: agent_get,
        },
        CommandSpec {
            id: "navigation.overlay",
            label: "Navigation Overlay",
            menu: "",
            shortcut: "",
            params: "{limit?}: what the Scene view's navigation overlay shows, as numbers: {areas: [{origin, cells, edges}] (each \
                     Navigation Area's baked walkable cells and edges of its ground, counted; while playing, the ground play \
                     uses), cut: [{origin, cells, points: [[x, y, z]]}] (per area, the cells Navigation Obstacles that cut \
                     paths leave out where they are now, and the world centres of the first limit of them, 256 by default, \
                     at most 4096), paths: [[[x, y, z]]] (while playing, the corners each moving agent has left to go), \
                     truncated: whether any cut cells were left out of points}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::always,
            run: overlay_command,
        },
    ]
}

/// What the Scene view draws of navigation: each area's walkable cells and the edges of its
/// walkable ground, the cells Navigation Obstacles that cut paths leave out where they are now
/// (baking leaves the obstacles out, so the baked ground runs under them), and while playing each
/// agent's way ahead.
#[derive(Clone, Debug, Default)]
pub struct Overlay {
    pub areas: Arc<Vec<OverlayArea>>,
    /// Per area that obstacles cut, the cut cells (no edges).
    pub cut: Vec<OverlayArea>,
    /// The corners each moving agent has left to go, from where it is.
    pub paths: Vec<Vec<DVec3>>,
}

/// One area's baked ground, as points relative to `origin`.
#[derive(Clone, Debug, Default)]
pub struct OverlayArea {
    pub origin: DVec3,
    /// Each walkable cell's corners, a little in from its edges.
    pub cells: Vec<[Vec3; 4]>,
    /// The edges of the walkable ground.
    pub edges: Vec<[Vec3; 2]>,
}

/// The open scene's baked navigation for the Scene view: the areas' baked files (while playing, the
/// ground play uses) and the agents' ways ahead. Empty without the feature or the module.
pub fn overlay(session: &Session) -> Arc<Overlay> {
    imp::overlay(session)
}

/// Sends `object`'s Navigation Agent to `to` (world space) along a path, while the game plays:
/// `moving`, or `noPath` when there is no way there.
pub fn move_to(session: &mut Session, object: StableId, to: DVec3) -> Result<&'static str, String> {
    imp::move_to(session, object, to)
}

/// Stops `object`'s Navigation Agent where it is.
pub fn stop(session: &mut Session, object: StableId) -> Result<(), String> {
    imp::stop(session, object)
}

/// Where `object`'s Navigation Agent is in going somewhere: `idle`, `moving`, `arrived` or
/// `noPath`; `None` when it has no agent or the game is not playing.
pub fn status(session: &Session, object: StableId) -> Option<&'static str> {
    imp::status(session, object)
}

/// How a behaviour tree's Move To goes to a place (see [`route`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    /// Straight there: this play has no navigation ground (a build without navigation, the module
    /// turned off, no Navigation Area, or only flat 2D ground).
    Straight,
    /// The object's Navigation Agent was sent there, at the speed asked; while it is `moving` the
    /// agent moves the object.
    Agent,
    /// The corners of the path to walk through, after where the object stands (empty when there
    /// is no way there), and how near a corner counts as reached.
    Corners { points: Vec<DVec3>, reach: f64 },
}

/// A way for `object` to go to `to` (world space) at `speed`, while the game plays: its Navigation
/// Agent when it has one (sent there now, going around other agents and across links), else a path
/// on the baked 3D ground (without links, which only agents cross), else straight.
pub fn route(session: &mut Session, object: StableId, to: DVec3, speed: f64) -> Route {
    imp::route(session, object, to, speed)
}

#[cfg(feature = "navigation")]
pub(crate) use imp::OverlayCache;
pub(crate) use imp::{Runtime, request, start, step};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BakeParams {
    #[serde(default)]
    id: Option<StableId>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    from: [f64; 3],
    to: [f64; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveParams {
    id: StableId,
    to: [f64; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: StableId,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GetParams {
    #[serde(default)]
    id: Option<StableId>,
}

fn point(p: [f64; 3]) -> Result<DVec3, CommandError> {
    let v = DVec3::from(p);
    if v.is_finite() && v.abs().max_element() <= 1.0e9 { Ok(v) } else { Err(CommandError::BadParams("points are three finite numbers".to_owned())) }
}

fn bake(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: BakeParams = parse(params)?;
    imp::bake(session, p.id)
}

fn path(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PathParams = parse(params)?;
    let (from, to) = (point(p.from)?, point(p.to)?);
    let found = imp::find(session, from, to)?;
    Ok(match found {
        Some(points) => {
            let length: f64 = points.windows(2).map(|w| w[0].0.distance(w[1].0)).sum();
            let links: Vec<usize> = points.iter().enumerate().filter(|(_, (_, link))| *link).map(|(i, _)| i).collect();
            json!({ "found": true, "points": points.iter().map(|(p, _)| p.to_array()).collect::<Vec<_>>(), "length": length, "links": links })
        }
        None => json!({ "found": false, "points": [], "length": 0.0, "links": [] }),
    })
}

fn agent_move(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: MoveParams = parse(params)?;
    let to = point(p.to)?;
    let status = move_to(session, p.id, to).map_err(CommandError::Failed)?;
    Ok(json!({ "status": status }))
}

fn agent_stop(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    stop(session, p.id).map_err(CommandError::Failed)?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OverlayParams {
    #[serde(default)]
    limit: Option<usize>,
}

/// The most cut cells `navigation.overlay` lists by their centres.
const MAX_OVERLAY_POINTS: usize = 4096;

fn overlay_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: OverlayParams = parse(params)?;
    let limit = p.limit.unwrap_or(256);
    if limit > MAX_OVERLAY_POINTS {
        return Err(CommandError::BadParams(format!("limit is at most {MAX_OVERLAY_POINTS}")));
    }
    let overlay = overlay(session);
    let areas: Vec<Value> = overlay.areas.iter().map(|a| json!({ "origin": a.origin.to_array(), "cells": a.cells.len(), "edges": a.edges.len() })).collect();
    let mut left = limit;
    let mut truncated = false;
    let cut: Vec<Value> = overlay
        .cut
        .iter()
        .map(|a| {
            let shown = a.cells.len().min(left);
            left -= shown;
            truncated |= shown < a.cells.len();
            let points: Vec<[f64; 3]> = a.cells[..shown].iter().map(|c| (a.origin + DVec3::from(c[0] + c[2]) * 0.5).to_array()).collect();
            json!({ "origin": a.origin.to_array(), "cells": a.cells.len(), "points": points })
        })
        .collect();
    let paths: Vec<Vec<[f64; 3]>> = overlay.paths.iter().map(|p| p.iter().map(|c| c.to_array()).collect()).collect();
    Ok(json!({ "areas": areas, "cut": cut, "paths": paths, "truncated": truncated }))
}

fn agent_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: GetParams = parse(params)?;
    imp::agents(session, p.id)
}

#[cfg(feature = "navigation")]
mod imp {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use bayleaf_core::StableId;
    use bayleaf_core::math::{DVec2, DVec3, Vec3};
    use bayleaf_navigation::grid::{DIRECTIONS, NavGrid};
    use bayleaf_navigation::{Crowd, Status, gather};
    use bayleaf_scene::Scene;
    use bayleaf_scene::components::{NavigationAgent, NavigationArea, Transform};
    use serde_json::{Value, json};

    use super::{Overlay, OverlayArea, Route};
    use crate::confine::Access;
    use crate::{CommandError, Level, Session};

    /// The overlay as last worked out, with what it was worked out from.
    #[derive(Default)]
    pub(crate) struct OverlayCache(std::sync::Mutex<Option<CachedOverlay>>);

    /// What the overlay was worked out from (the baked files or the play), the areas drawn, and
    /// their grids, which obstacles' cuts are worked out on.
    type CachedOverlay = (String, Arc<Vec<OverlayArea>>, Arc<Vec<NavGrid>>);

    /// Navigation while the game plays: the areas' ground and the agents.
    pub(crate) struct Runtime {
        grids: Arc<Vec<NavGrid>>,
        crowd: Crowd<StableId>,
        /// The speeds behaviour trees' Move To asked of agents, in place of their own.
        speeds: std::collections::HashMap<StableId, f64>,
        /// Where each Navigation Obstacle was at the last step, for how fast it goes.
        obstacles_were: std::collections::HashMap<StableId, DVec3>,
        /// Counts the plays, so the Scene view knows when the ground changed.
        play: u64,
        /// The project's gravity, which characters' own jumps fall by.
        gravity: [f32; 3],
    }

    static PLAYS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// The ground of each of the scene's areas: read from its baked file, or baked now when it has
    /// none (or the file cannot be read); with what went wrong, and the areas baked now.
    fn grids_for(session: &Session) -> (Vec<NavGrid>, Vec<crate::Message>, Vec<String>) {
        let scene = session.scene();
        let mut sources = None;
        let (mut grids, mut problems, mut unbaked) = (Vec::new(), Vec::new(), Vec::new());
        let gravity = gravity_of(session);
        for area in areas_to_bake(scene, gravity) {
            let name = scene.name(area.id).unwrap_or("Object").to_owned();
            if !area.area.baked.is_empty() {
                match read_baked(session, &area.area.baked) {
                    Ok(grid) => {
                        grids.push(grid);
                        continue;
                    }
                    Err(why) => problems.push(crate::msg!(
                        "{name}: its baked navigation {path} could not be read ({why}); it was baked again for now.",
                        name = name,
                        path = area.area.baked,
                        why = why
                    )),
                }
            } else {
                unbaked.push(name.clone());
            }
            let sources = sources.get_or_insert_with(|| sources_of(session));
            match bayleaf_navigation::bake(&area.settings, area.min, area.max, &gather::geometry(scene, &area, sources)) {
                Ok(grid) => grids.push(grid),
                Err(why) => problems.push(crate::msg!("{name}: navigation could not be baked: {why}", name = name, why = why)),
            }
        }
        (grids, problems, unbaked)
    }

    /// What baking reads besides the scene: collider models, the Tile Maps' tile sets when the
    /// project uses tile maps, and what physics builds for the optional modules: Terrains' ground,
    /// scattered things that collide and bent models that collide; and the colliders plugins made.
    fn sources_of(session: &Session) -> gather::Sources {
        let tile_sets = if crate::modules::is_on(session, "tilemap") { crate::tile_cmds::tile_sets(session) } else { Default::default() };
        let (mut grounds, mut uprights) = grounds_of(session);
        let mut surfaces = bent_of(session);
        plugin_grounds(session, &mut grounds, &mut surfaces, &mut uprights);
        gather::Sources { models: crate::play::collider_models(session).0, tile_sets, grounds, uprights, surfaces }
    }

    /// The colliders plugins made for objects (`plugins::geometry`), as physics takes them: height
    /// fields as ground, triangles in place of the object's own Collider, upright cylinders.
    fn plugin_grounds(
        session: &Session,
        grounds: &mut HashMap<StableId, Arc<gather::Ground>>,
        surfaces: &mut HashMap<StableId, Arc<bayleaf_render::assets::collision::ColliderMesh>>,
        uprights: &mut HashMap<StableId, Arc<Vec<gather::Upright>>>,
    ) {
        use crate::plugins::geometry::Shape;
        for (id, _, built) in session.plugins().geometry().all() {
            match &built.collider {
                Some(Shape::Heights { heights, samples, size, holes }) => {
                    let ground = gather::Ground { heights: heights.to_vec(), samples: *samples, size: *size, holes: holes.clone() };
                    grounds.entry(id).or_insert_with(|| Arc::new(ground));
                }
                Some(Shape::Triangles(mesh)) => {
                    surfaces.entry(id).or_insert_with(|| Arc::clone(mesh));
                }
                Some(Shape::Uprights(things)) => {
                    let things = || Arc::new(things.iter().map(|t| gather::Upright { foot: t.foot, radius: t.radius, height: t.height }).collect());
                    uprights.entry(id).or_insert_with(things);
                }
                None => {}
            }
        }
    }

    type Grounds = (HashMap<StableId, Arc<gather::Ground>>, HashMap<StableId, Arc<Vec<gather::Upright>>>);

    /// The Terrains' ground and the scattered things that collide, as physics takes them; none
    /// without the terrain module.
    fn grounds_of(session: &Session) -> Grounds {
        #[cfg(feature = "terrain")]
        if crate::modules::is_on(session, "terrain") {
            let grounds = crate::terrain_cmds::heightfields_of(session)
                .into_iter()
                .map(|(id, f)| (id, Arc::new(gather::Ground { heights: f.heights, samples: f.samples, size: f.size, holes: f.holes })))
                .collect();
            let uprights = crate::terrain_cmds::scatter_colliders_of(session)
                .into_iter()
                .map(|(id, things)| (id, Arc::new(things.into_iter().map(|t| gather::Upright { foot: t.foot, radius: t.radius, height: t.height }).collect())))
                .collect();
            return (grounds, uprights);
        }
        let _ = session;
        Grounds::default()
    }

    /// The bent models that collide, as physics takes them; none without the splines module.
    fn bent_of(session: &Session) -> HashMap<StableId, Arc<bayleaf_render::assets::collision::ColliderMesh>> {
        #[cfg(feature = "splines")]
        return crate::spline_bend::surfaces(session).0;
        #[cfg(not(feature = "splines"))]
        {
            let _ = session;
            HashMap::new()
        }
    }

    fn read_baked(session: &Session, relative: &str) -> Result<NavGrid, String> {
        let path = session.allowed(&session.script_dir().join(relative), Access::Read).map_err(|e| e.to_string())?;
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        NavGrid::from_bytes(&bytes)
    }

    /// Navigation for a play starting now; `None` when the project turns the module off.
    pub(crate) fn start(session: &Session) -> (Option<Runtime>, Vec<crate::Message>) {
        if !crate::modules::is_on(session, "navigation") {
            return (None, Vec::new());
        }
        let (grids, mut problems, unbaked) = grids_for(session);
        if !unbaked.is_empty() {
            problems.push(crate::msg!(
                "Navigation Areas not baked yet were baked for this play ({names}); Bake Navigation keeps the result, so play starts sooner.",
                names = unbaked.join(", ")
            ));
        }
        let play = PLAYS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let runtime = Runtime {
            grids: Arc::new(grids),
            crowd: Crowd::new(),
            speeds: Default::default(),
            obstacles_were: Default::default(),
            play,
            gravity: gravity_of(session),
        };
        (Some(runtime), problems)
    }

    /// Moves the agents on by `dt` seconds and tells the scripts where they are.
    pub(crate) fn step(session: &mut Session, dt: f32) {
        let Some(mut runtime) = session.play.as_mut().and_then(|p| p.navigation.take()) else { return };
        sync_agents(&session.scene, &mut runtime);
        sync_obstacles(&session.scene, &mut runtime, f64::from(dt));
        // Agents whose objects physics moves go on from where physics left them.
        let movers: std::collections::HashMap<StableId, Mover> = runtime.crowd.agents.keys().map(|id| (*id, mover(session, *id))).collect();
        for (id, how) in &movers {
            if *how != Mover::Placed
                && let Some(world) = session.scene.world_matrix(*id)
            {
                runtime.crowd.moved_to(*id, world.transform_point3(DVec3::ZERO));
            }
            runtime.crowd.set_jumps_by_body(*id, how.walks() && jump_pull(&session.scene, *id, runtime.gravity).is_some());
        }
        let standing = grounded(session);
        for (id, how) in &movers {
            if how.walks() {
                runtime.crowd.set_on_ground(*id, standing.contains(id));
            }
        }
        // A door that shut (or a link turned off or moved) under an agent on its way: a new way.
        let links = gather::links(&session.scene);
        runtime.crowd.reroute(&runtime.grids, &links);
        let before: Vec<(StableId, DVec3, bool)> = runtime.crowd.agents.iter().map(|(id, a)| (*id, a.position, a.status == Status::Moving)).collect();
        runtime.crowd.step(&runtime.grids, f64::from(dt));
        let flat = runtime.grids.first().is_some_and(|g| g.flat);
        for (id, was, was_moving) in before {
            let Some(agent) = runtime.crowd.agents.get(&id) else { continue };
            let facing = || session.scene.get::<NavigationAgent>(id).filter(|a| a.face_movement && !flat).and_then(|_| gather::facing(agent.velocity));
            let how = movers.get(&id).copied().unwrap_or(Mover::Placed);
            if how == Mover::Placed {
                if agent.position.distance_squared(was) > 1e-12 {
                    let facing = facing();
                    place(&mut session.scene, id, agent.position, facing);
                }
            } else if agent.status == Status::Moving || was_moving || agent.is_crossing() {
                // Driven while on its way, and once more as it stops; else physics has it.
                let facing = if how.walks() { facing() } else { None };
                drive(session, id, how, agent, flat, facing, runtime.gravity);
            }
        }
        tell_scripts(session, &runtime, links);
        if let Some(play) = session.play.as_mut() {
            play.navigation = Some(runtime);
        }
    }

    /// Adds the objects that are agents to the crowd and drops those that are no longer, or were
    /// switched off (one switched on again joins where it is, standing).
    fn sync_agents(scene: &Scene, runtime: &mut Runtime) {
        let mut seen = Vec::new();
        for (id, world) in scene.active_world_matrices() {
            if let Some(agent) = scene.get::<NavigationAgent>(id) {
                runtime.crowd.place(id, params(agent, runtime.speeds.get(&id).copied()), world.transform_point3(DVec3::ZERO));
                seen.push(id);
            }
        }
        runtime.crowd.agents.retain(|id, _| seen.binary_search(id).is_ok() || seen.contains(id));
        runtime.speeds.retain(|id, _| runtime.crowd.agents.contains_key(id));
    }

    /// What moves an agent's object: the agent itself (it is put where the agent goes), or physics
    /// following the velocity the agent wants (a Character walks at it, a dynamic body is given it).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Mover {
        Placed,
        #[cfg(any(feature = "physics", feature = "physics2d"))]
        Character,
        #[cfg(any(feature = "physics", feature = "physics2d"))]
        Body,
    }

    impl Mover {
        /// Whether a Character walks it (and so turns it to face its way).
        fn walks(self) -> bool {
            #[cfg(any(feature = "physics", feature = "physics2d"))]
            if self == Mover::Character {
                return true;
            }
            let _ = self;
            false
        }
    }

    fn mover(session: &Session, id: StableId) -> Mover {
        #[cfg(any(feature = "physics", feature = "physics2d"))]
        if let Some(physics) = session.play.as_ref().and_then(|p| p.physics.as_ref()) {
            use bayleaf_scene::components::{BodyKind, RigidBody, RigidBody2d};
            if physics.is_character(id) {
                return Mover::Character;
            }
            let dynamic = session.scene.get::<RigidBody>(id).is_some_and(|b| b.kind == BodyKind::Dynamic)
                || session.scene.get::<RigidBody2d>(id).is_some_and(|b| b.kind == BodyKind::Dynamic);
            if dynamic && physics.velocity(id).is_some() {
                return Mover::Body;
            }
        }
        let _ = (session, id);
        Mover::Placed
    }

    /// Hands the velocity the agent wants to physics: a Character walks at it, a dynamic body takes
    /// it across the ground (keeping its own speed up and down; flat, along Z). Crossing a link, the
    /// body is put where the crossing has it.
    fn drive(session: &mut Session, id: StableId, how: Mover, agent: &bayleaf_navigation::crowd::Agent, flat: bool, facing: Option<f64>, gravity: [f32; 3]) {
        #[cfg(any(feature = "physics", feature = "physics2d"))]
        {
            let world = session.scene.world_matrix(id);
            let pull = jump_pull(&session.scene, id, gravity);
            let Some(physics) = session.play.as_mut().and_then(|p| p.physics.as_mut()) else { return };
            if let Some((from, to)) = agent.body_jump() {
                // The character leaps itself: across at the speed that lands it, up when on the ground.
                if let Some((across, up)) = pull.and_then(|g| bayleaf_navigation::crowd::leap(from, to, g)) {
                    physics.walk(id, across.as_vec3().to_array());
                    physics.jump(id, up as f32);
                }
                return;
            }
            if agent.is_crossing() {
                if let Some(world) = world {
                    let (scale, rotation, _) = world.to_scale_rotation_translation();
                    physics.teleport(id, bayleaf_core::math::DMat4::from_scale_rotation_translation(scale, rotation, agent.position));
                }
                return;
            }
            // Arrived or stopped, it comes to a halt: the agent's own slowing ends with the move.
            let v = if agent.status == Status::Moving { agent.velocity.as_vec3() } else { bayleaf_core::math::Vec3::ZERO };
            match how {
                Mover::Character => {
                    physics.walk(id, v.to_array());
                }
                Mover::Body => {
                    let now = physics.velocity(id).unwrap_or([0.0; 3]);
                    physics.set_velocity(id, if flat { [v.x, v.y, now[2]] } else { [v.x, now[1], v.z] });
                }
                Mover::Placed => {}
            }
            if let Some(yaw) = facing
                && let Some(mut t) = session.scene.get::<Transform>(id).cloned()
            {
                t.rotation[1] = yaw as f32;
                let _ = session.scene.set(id, t);
            }
        }
        let _ = (session, id, how, agent, flat, facing, gravity);
    }

    /// The characters standing on something now.
    fn grounded(session: &Session) -> Vec<StableId> {
        #[cfg(any(feature = "physics", feature = "physics2d"))]
        if let Some(physics) = session.play.as_ref().and_then(|p| p.physics.as_ref()) {
            return physics.grounded();
        }
        let _ = session;
        Vec::new()
    }

    /// How hard a Character 2D falls (the project's gravity in the plane times its own scale),
    /// when it falls at all: such a character makes its own jumps. `None` for any other object.
    fn jump_pull(scene: &Scene, id: StableId, gravity: [f32; 3]) -> Option<f64> {
        let body = scene.get::<bayleaf_scene::components::CharacterBody2d>(id)?;
        let pull = f64::from(bayleaf_core::math::Vec2::new(gravity[0], gravity[1]).length() * body.gravity_scale);
        (pull.is_finite() && pull > 0.0).then_some(pull)
    }

    /// Tells the crowd where the Navigation Obstacles are now and how fast they go.
    fn sync_obstacles(scene: &Scene, runtime: &mut Runtime, dt: f64) {
        let now = gather::obstacles(scene);
        let mut list = Vec::with_capacity(now.len());
        for (id, mut obstacle) in now {
            if dt > 0.0
                && let Some(was) = runtime.obstacles_were.get(&id)
            {
                let velocity = (obstacle.centre - *was) / dt;
                obstacle.velocity = if velocity.is_finite() { velocity } else { DVec3::ZERO };
            }
            list.push((id, obstacle));
        }
        runtime.obstacles_were = list.iter().map(|(id, o)| (*id, o.centre)).collect();
        let grids = Arc::clone(&runtime.grids);
        runtime.crowd.set_obstacles(&grids, list.into_iter().map(|(_, o)| o).collect());
    }

    /// How an agent moves: as its component says, at `speed` when one was asked.
    fn params(agent: &NavigationAgent, speed: Option<f64>) -> bayleaf_navigation::AgentParams {
        let mut params = gather::agent_params(agent);
        if let Some(speed) = speed {
            params.speed = speed;
        }
        params
    }

    /// Puts an object at a world position, turned about Y to `facing` degrees when given.
    fn place(scene: &mut Scene, id: StableId, at: DVec3, facing: Option<f64>) {
        let Some(mut t) = scene.get::<Transform>(id).cloned() else { return };
        let local = match scene.parent(id).and_then(|p| scene.world_matrix(p)) {
            Some(parent) if parent.determinant().abs() > 1e-12 => parent.inverse().transform_point3(at),
            _ => at,
        };
        t.position = local.to_array();
        if let Some(yaw) = facing {
            t.rotation[1] = yaw as f32;
        }
        let _ = scene.set(id, t);
    }

    /// What the scripts read in the next step: the agents' statuses and a way to find paths.
    fn tell_scripts(session: &mut Session, runtime: &Runtime, links: Vec<bayleaf_navigation::Link>) {
        let status = runtime.crowd.agents.iter().filter(|(_, a)| a.status != Status::Idle).map(|(id, a)| (*id, a.status.code())).collect();
        let grids = Arc::clone(&runtime.grids);
        let obstacles = runtime.crowd.obstacles().to_vec();
        let paths: bayleaf_script::PathFinder = Box::new(move |from, to| {
            bayleaf_navigation::find_path_avoiding(&grids, DVec3::from(from), DVec3::from(to), &links, &obstacles)
                .map(|p| p.iter().map(|w| w.position.to_array()).collect())
        });
        if let Some(play) = session.play.as_mut() {
            play.host.set_navigation(bayleaf_script::NavigationView { status, paths: Some(paths) });
        }
    }

    /// What a script asked of an agent: to go to a point, or (`None`) to stop.
    pub(crate) fn request(session: &mut Session, by: StableId, object: StableId, to: Option<[f32; 3]>) {
        let result = match to {
            Some(to) => super::move_to(session, object, DVec3::from(to.map(f64::from))).map(|_| ()),
            None => super::stop(session, object),
        };
        if let Err(why) = result {
            let who = session.scene.name(by).unwrap_or("Object").to_owned();
            session.say(Level::Error, crate::msg!("[{who}] {why}", who = who, why = why));
        }
    }

    fn runtime(session: &mut Session) -> Result<&mut Runtime, String> {
        if !crate::modules::is_on(session, "navigation") {
            return Err(crate::modules::off_message("Navigation", crate::modules::module("navigation").ok_or("no module")?));
        }
        session.play.as_mut().and_then(|p| p.navigation.as_mut()).ok_or_else(|| "play mode is not running".to_owned())
    }

    pub(super) fn move_to(session: &mut Session, object: StableId, to: DVec3) -> Result<&'static str, String> {
        send(session, object, to, None)
    }

    /// Sends `object`'s agent to `to`, at `speed` in place of its own when given.
    fn send(session: &mut Session, object: StableId, to: DVec3, speed: Option<f64>) -> Result<&'static str, String> {
        let name = session.scene.name(object).map(str::to_owned).ok_or_else(|| format!("there is no object {object}"))?;
        let Some(agent) = session.scene.get::<NavigationAgent>(object).map(|a| params(a, speed)) else {
            return Err(format!("{name} has no Navigation Agent to move"));
        };
        let at = session.scene.world_matrix(object).map_or(DVec3::ZERO, |m| m.transform_point3(DVec3::ZERO));
        let links = gather::links(&session.scene);
        let runtime = runtime(session)?;
        if runtime.grids.is_empty() {
            return Err("the scene has no Navigation Area to move on".to_owned());
        }
        match speed {
            Some(speed) => runtime.speeds.insert(object, speed),
            None => runtime.speeds.remove(&object),
        };
        runtime.crowd.place(object, agent, at);
        let grids = Arc::clone(&runtime.grids);
        Ok(if runtime.crowd.move_to(object, to, &grids, &links) { "moving" } else { "noPath" })
    }

    pub(super) fn stop(session: &mut Session, object: StableId) -> Result<(), String> {
        if session.scene.get::<NavigationAgent>(object).is_none() {
            let name = session.scene.name(object).unwrap_or("Object").to_owned();
            return Err(format!("{name} has no Navigation Agent to stop"));
        }
        let runtime = runtime(session)?;
        runtime.crowd.stop(object);
        runtime.speeds.remove(&object);
        Ok(())
    }

    pub(super) fn route(session: &mut Session, object: StableId, to: DVec3, speed: f64) -> Route {
        let Some(runtime) = session.play.as_ref().and_then(|p| p.navigation.as_ref()) else { return Route::Straight };
        if runtime.grids.is_empty() || runtime.grids.iter().any(|g| g.flat) || !(speed > 0.0 && speed.is_finite()) {
            return Route::Straight;
        }
        let grids = Arc::clone(&runtime.grids);
        let obstacles = runtime.crowd.obstacles().to_vec();
        if session.scene.get::<NavigationAgent>(object).is_some() {
            return match send(session, object, to, Some(speed)) {
                Ok(_) => Route::Agent,
                Err(_) => Route::Straight,
            };
        }
        let Some(at) = session.scene.world_matrix(object).map(|m| m.transform_point3(DVec3::ZERO)) else { return Route::Straight };
        let reach = grids.iter().map(|g| g.cell).fold(0.25, f64::max);
        let points =
            bayleaf_navigation::find_path_avoiding(&grids, at, to, &[], &obstacles).map_or_else(Vec::new, |p| p.iter().skip(1).map(|w| w.position).collect());
        Route::Corners { points, reach }
    }

    pub(super) fn status(session: &Session, object: StableId) -> Option<&'static str> {
        let runtime = session.play.as_ref()?.navigation.as_ref()?;
        session.scene.get::<NavigationAgent>(object)?;
        Some(runtime.crowd.agents.get(&object).map_or("idle", |a| a.status.name()))
    }

    pub(super) fn agents(session: &mut Session, only: Option<StableId>) -> Result<Value, CommandError> {
        if let Some(id) = only
            && session.scene.get::<NavigationAgent>(id).is_none()
        {
            return Err(CommandError::BadParams(format!("object {id} has no Navigation Agent")));
        }
        let runtime = runtime(session).map_err(CommandError::Failed)?;
        let list: Vec<(StableId, Value)> = runtime
            .crowd
            .agents
            .iter()
            .filter(|(id, _)| only.is_none_or(|o| o == **id))
            .map(|(id, a)| {
                let corners: Vec<[f64; 3]> = if a.status == Status::Moving { a.remaining().iter().map(|p| p.to_array()).collect() } else { Vec::new() };
                (
                    *id,
                    json!({ "id": id, "status": a.status.name(), "position": a.position.to_array(), "destination": a.target.map(|t| t.to_array()), "corners": corners }),
                )
            })
            .collect();
        let agents: Vec<Value> = list
            .into_iter()
            .map(|(id, mut v)| {
                v["name"] = json!(session.scene.name(id).unwrap_or("Object"));
                v
            })
            .collect();
        Ok(json!({ "agents": agents }))
    }

    /// A path and, for each corner, whether it is reached across a link.
    pub(super) fn find(session: &Session, from: DVec3, to: DVec3) -> Result<Option<Vec<(DVec3, bool)>>, CommandError> {
        if !crate::modules::is_on(session, "navigation") {
            return Err(CommandError::Said(crate::msg!(
                "This command needs the Navigation module, which this project has turned off; turn it on in Window > Modules"
            )));
        }
        let links = gather::links(session.scene());
        let playing = session.play.as_ref().and_then(|p| p.navigation.as_ref()).map(|r| (Arc::clone(&r.grids), r.crowd.obstacles().to_vec()));
        let (grids, obstacles) = match playing {
            Some(found) => found,
            None => (Arc::new(grids_for(session).0), gather::obstacles(session.scene()).into_iter().map(|(_, o)| o).collect()),
        };
        if grids.is_empty() {
            return Err(CommandError::Said(crate::msg!("the scene has no Navigation Area to find a path on")));
        }
        Ok(bayleaf_navigation::find_path_avoiding(&grids, from, to, &links, &obstacles).map(|p| p.iter().map(|w| (w.position, w.link.is_some())).collect()))
    }

    /// The scene's areas, baked with the project's gravity (how long jumps are in the air, and so
    /// the running speed they need).
    fn areas_to_bake(scene: &Scene, gravity: [f32; 3]) -> Vec<gather::PlacedArea> {
        let pull = f64::from(Vec3::from(gravity).length());
        let mut areas = gather::areas(scene);
        if pull.is_finite() && pull > 0.0 {
            for area in &mut areas {
                area.settings.gravity = pull;
            }
        }
        areas
    }

    /// The gravity the project's physics uses.
    fn gravity_of(session: &Session) -> [f32; 3] {
        crate::project_cmds::settings_of(session).physics.gravity
    }

    pub(super) fn bake(session: &mut Session, only: Option<StableId>) -> Result<Value, CommandError> {
        let gravity = gravity_of(session);
        let areas: Vec<_> = areas_to_bake(session.scene(), gravity).into_iter().filter(|a| only.is_none_or(|id| id == a.id)).collect();
        if areas.is_empty() {
            return Err(CommandError::Said(match only {
                Some(id) => crate::msg!("object {id} has no Navigation Area", id = id),
                None => crate::msg!("the scene has no Navigation Area to bake"),
            }));
        }
        // Every file is checked before any work. An area naming the same file as an area left out of
        // this bake, or as one earlier in it (a copy of a baked area, wherever it sits in the
        // hierarchy), gets a file of its own, so no bake overwrites another area's ground.
        let baking: Vec<StableId> = areas.iter().map(|a| a.id).collect();
        let every = gather::areas(session.scene());
        let mut taken = Vec::new();
        let mut planned = Vec::new();
        for area in areas {
            let shared = taken.contains(&area.area.baked) || every.iter().any(|other| !baking.contains(&other.id) && other.area.baked == area.area.baked);
            let relative = if area.area.baked.is_empty() || shared { beside_scene(session, &taken)? } else { area.area.baked.clone() };
            let path = session.allowed(&session.script_dir().join(&relative), Access::Write)?;
            taken.push(relative.clone());
            planned.push((area, relative, path));
        }
        let sources = sources_of(session);
        let mut results = Vec::new();
        for (area, relative, path) in planned {
            let started = bayleaf_core::time::Instant::now();
            let geometry = gather::geometry(session.scene(), &area, &sources);
            let grid = bayleaf_navigation::bake(&area.settings, area.min, area.max, &geometry).map_err(CommandError::Failed)?;
            write(&path, &grid.to_bytes())?;
            if area.area.baked != relative {
                let value =
                    serde_json::to_value(NavigationArea { baked: relative.clone(), ..area.area.clone() }).map_err(|e| CommandError::Failed(e.to_string()))?;
                session.scene.set_component(area.id, "navigationArea", value)?;
            }
            results.push(json!({ "id": area.id, "path": relative, "cells": grid.cells.len(), "seconds": started.elapsed().as_secs_f64() }));
        }
        Ok(json!({ "baked": results }))
    }

    fn write(path: &Path, bytes: &[u8]) -> Result<(), CommandError> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| CommandError::Failed(e.to_string()))?;
        }
        std::fs::write(path, bytes).map_err(|e| CommandError::Failed(format!("{}: {e}", path.display())))
    }

    /// A baked navigation file beside the open scene, relative to the project, that no area names yet.
    fn beside_scene(session: &Session, taken: &[String]) -> Result<String, CommandError> {
        let scene = session.scene_path().ok_or_else(|| CommandError::Said(crate::msg!("save the scene first: its baked navigation is written beside it")))?;
        let folder = scene.parent().unwrap_or(Path::new(""));
        let stem = scene.file_stem().map_or_else(|| "Scene".to_owned(), |s| s.to_string_lossy().into_owned());
        let base = session.script_dir();
        let relative = |name: String| -> String {
            let full: PathBuf = folder.join(name);
            full.strip_prefix(&base).unwrap_or(&full).to_string_lossy().replace('\\', "/")
        };
        let used = |candidate: &String| {
            taken.contains(candidate)
                || session.scene().world_matrices().iter().any(|(id, _)| session.scene().get::<NavigationArea>(*id).is_some_and(|a| a.baked == *candidate))
        };
        (1..)
            .map(|n| {
                if n == 1 {
                    format!("{stem} navigation.{}", bayleaf_navigation::EXTENSION)
                } else {
                    format!("{stem} navigation {n}.{}", bayleaf_navigation::EXTENSION)
                }
            })
            .map(relative)
            .find(|candidate| !used(candidate))
            .ok_or_else(|| CommandError::Failed("no free name for the baked navigation".to_owned()))
    }

    pub(super) fn overlay(session: &Session) -> Arc<Overlay> {
        if !crate::modules::is_on(session, "navigation") {
            return Arc::default();
        }
        let running = session.play.as_ref().and_then(|p| p.navigation.as_ref());
        let key = match running {
            Some(r) => format!("play {}", r.play),
            None => files_key(session),
        };
        let (areas, grids) = {
            let mut cache = session.navigation_overlay.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match cache.as_ref() {
                Some((k, areas, grids)) if *k == key => (Arc::clone(areas), Arc::clone(grids)),
                _ => {
                    let grids: Arc<Vec<NavGrid>> = match running {
                        Some(r) => Arc::clone(&r.grids),
                        None => Arc::new(gather::areas(session.scene()).iter().filter_map(|a| read_baked(session, &a.area.baked).ok()).collect()),
                    };
                    let areas: Arc<Vec<OverlayArea>> = Arc::new(grids.iter().map(drawn).collect());
                    *cache = Some((key, Arc::clone(&areas), Arc::clone(&grids)));
                    (areas, grids)
                }
            }
        };
        // Obstacles move, so what they cut is worked out each time, round where they are now.
        let obstacles: Vec<bayleaf_navigation::obstacle::Obstacle> = match running {
            Some(r) => r.crowd.obstacles().to_vec(),
            None => gather::obstacles(session.scene()).into_iter().map(|(_, o)| o).collect(),
        };
        let cut: Vec<OverlayArea> = if obstacles.iter().any(|o| o.cuts) {
            grids
                .iter()
                .filter_map(|grid| {
                    let mut cells: Vec<usize> = bayleaf_navigation::obstacle::blocked(grid, &obstacles).into_iter().collect();
                    cells.sort_unstable();
                    (!cells.is_empty()).then(|| OverlayArea {
                        origin: grid.origin,
                        cells: cells.into_iter().map(|c| cell_corners(grid, c)).collect(),
                        edges: Vec::new(),
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let paths: Vec<Vec<DVec3>> =
            running.map(|r| r.crowd.agents.values().filter(|a| a.status == Status::Moving).map(|a| a.remaining()).collect()).unwrap_or_default();
        Arc::new(Overlay { areas, cut, paths })
    }

    /// What the overlay of the baked files depends on: each area's file and when it last changed.
    fn files_key(session: &Session) -> String {
        let base = session.script_dir();
        gather::areas(session.scene())
            .iter()
            .map(|a| {
                let changed = std::fs::metadata(base.join(&a.area.baked)).and_then(|m| m.modified()).ok();
                format!("{}:{changed:?}|", a.area.baked)
            })
            .collect()
    }

    /// A point of `cell` (`a`, `b` across it, in cells from its middle) for drawing, relative to the
    /// grid's origin.
    fn corner(grid: &NavGrid, cell: usize, a: f64, b: f64) -> Vec3 {
        let centre = grid.position(cell);
        if grid.side {
            // Seen from the side: a strip along the top of what it stands on.
            return (centre + DVec3::new(a, b * 0.5, 0.0) * grid.cell - grid.origin).as_vec3();
        }
        let lift = if grid.flat { 0.0 } else { 0.03 };
        let q = grid.plane(centre) + DVec2::new(a, b) * grid.cell;
        (grid.world(q, grid.height_of(centre) + lift) - grid.origin).as_vec3()
    }

    /// A cell's corners, a little in from its edges.
    fn cell_corners(grid: &NavGrid, cell: usize) -> [Vec3; 4] {
        let inset = 0.45;
        [corner(grid, cell, -inset, -inset), corner(grid, cell, inset, -inset), corner(grid, cell, inset, inset), corner(grid, cell, -inset, inset)]
    }

    /// A grid's cells and edges for drawing.
    fn drawn(grid: &NavGrid) -> OverlayArea {
        let corner = |cell: usize, a: f64, b: f64| corner(grid, cell, a, b);
        let mut out = OverlayArea { origin: grid.origin, ..OverlayArea::default() };
        // Too many cells to fill each frame are drawn as their edges only.
        let fill = grid.cells.len() <= 120_000;
        for cell in 0..grid.cells.len() {
            if fill {
                out.cells.push(cell_corners(grid, cell));
            }
            for (d, (da, db)) in DIRECTIONS.iter().enumerate() {
                if grid.neighbour(cell, d).is_none() && !(grid.side && *db != 0) {
                    let (da, db) = (*da as f64 * 0.5, *db as f64 * 0.5);
                    // The side of the cell facing that way.
                    let (a0, b0, a1, b1) = if da != 0.0 { (da, -0.5, da, 0.5) } else { (-0.5, db, 0.5, db) };
                    out.edges.push([corner(cell, a0, b0), corner(cell, a1, b1)]);
                }
            }
        }
        out
    }
}

#[cfg(not(feature = "navigation"))]
mod imp {
    use std::sync::Arc;

    use bayleaf_core::StableId;
    use bayleaf_core::math::DVec3;
    use serde_json::Value;

    use super::{Overlay, Route};
    use crate::{CommandError, Level, Session};

    const NOT_BUILT: &str = "this build of the engine has no Navigation module";

    /// Nothing: this build has no navigation.
    pub(crate) struct Runtime;

    pub(crate) fn start(_: &Session) -> (Option<Runtime>, Vec<crate::Message>) {
        (None, Vec::new())
    }

    pub(crate) fn step(_: &mut Session, _: f32) {}

    pub(crate) fn request(session: &mut Session, by: StableId, _: StableId, _: Option<[f32; 3]>) {
        let who = session.scene.name(by).unwrap_or("Object").to_owned();
        session.say(Level::Error, crate::msg!("[{who}] {why}; Navigation Agents do not move", who = who, why = NOT_BUILT));
    }

    pub(super) fn move_to(_: &mut Session, _: StableId, _: DVec3) -> Result<&'static str, String> {
        Err(NOT_BUILT.to_owned())
    }

    pub(super) fn stop(_: &mut Session, _: StableId) -> Result<(), String> {
        Err(NOT_BUILT.to_owned())
    }

    pub(super) fn status(_: &Session, _: StableId) -> Option<&'static str> {
        None
    }

    pub(super) fn route(_: &mut Session, _: StableId, _: DVec3, _: f64) -> Route {
        Route::Straight
    }

    pub(super) fn agents(_: &mut Session, _: Option<StableId>) -> Result<Value, CommandError> {
        Err(CommandError::Failed(NOT_BUILT.to_owned()))
    }

    pub(super) fn find(_: &Session, _: DVec3, _: DVec3) -> Result<Option<Vec<(DVec3, bool)>>, CommandError> {
        Err(CommandError::Failed(NOT_BUILT.to_owned()))
    }

    pub(super) fn bake(_: &mut Session, _: Option<StableId>) -> Result<Value, CommandError> {
        Err(CommandError::Failed(NOT_BUILT.to_owned()))
    }

    pub(super) fn overlay(_: &Session) -> Arc<Overlay> {
        Arc::default()
    }
}
