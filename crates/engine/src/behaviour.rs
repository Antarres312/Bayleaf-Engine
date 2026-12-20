//! Behaviour trees in play mode (`docs/graphs.md`): each object with a Behaviour Tree component
//! runs its `.bbehaviour` tree a few times a second (or every step), and the `behaviour.*`
//! commands read what its tree is doing and change its values.
//!
//! The tree decides; this module is its [`World`]: where objects are, what the senses find (sight
//! looks over the scene's objects, and physics rays, when physics runs, decide what blocks the view; hearing by the
//! sounds and events made since the tree's last tick), and what its tasks do. Move To and Look At
//! steer every step, between ticks: a Character walks, any other object is moved. On baked
//! navigation ground Move To follows a path ([`crate::navigation::route`]): an object with a
//! Navigation Agent is taken by its agent, any other walks the path's corners; it finds a new way
//! when its target moves far enough. Without navigation ground it goes straight.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bayleaf_behaviour::{Action, Answer, Face, Find, HearingSpec, Held, ListChange, MapChange, Runner, SightSpec, Steer, Tree, Val, World, turn_between};
use bayleaf_core::StableId;
use bayleaf_core::math::{DVec3, Vec3};
use bayleaf_scene::components::{BehaviourTree, CharacterBody, CharacterBody2d, Tags, Transform};
use bayleaf_script::{BehaviourRequest, EventArg, TreeListChange, TreeMapChange, TreeValue};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Level, Mutates, Prompt, Session, parse};

/// How long a sound or event stays to be heard, in seconds of play, once no tree with Hearing
/// still waits to hear it.
const NOISE_SECONDS: f64 = 2.0;
/// Most sounds and events kept to be heard.
const MAX_NOISES: usize = 1024;
/// How fast Move To turns its object to face the way it goes, in degrees a second.
const WALK_TURN: f32 = 540.0;
/// Move To finds a new way when its goal moved this share of the way left, and at least
/// [`REPLAN_LEAST`] world units.
const REPLAN_SHARE: f32 = 0.25;
const REPLAN_LEAST: f32 = 0.5;

/// The way Move To found for one object, and how far along it the object is.
struct Route {
    /// The goal it was found for.
    goal: [f32; 3],
    way: crate::navigation::Route,
    /// The corner it heads for.
    next: usize,
}

/// A sound or event made in play, for hearing.
#[derive(Clone, Debug)]
pub(crate) struct Noise {
    time: f64,
    /// Its place in the order sounds and events were made: each tree hears those after the ones
    /// it heard at its last tick, also those made in the same step.
    seq: u64,
    at: [f32; 3],
    by: Option<StableId>,
    /// The event's name; empty for a sound.
    name: String,
    /// How far it carries.
    carries: f32,
}

/// One object's tree and when it ticks next.
struct Agent {
    path: String,
    runner: Runner,
    /// Seconds until its next tick.
    wait: f32,
    /// The first sound or event (by [`Noise::seq`]) new to it at its next tick; `None` before its
    /// first tick, which hears those of the last second.
    heard_from: Option<u64>,
    /// Its list values as scripts read them, by name, with the revision they were read at: a list
    /// is copied for scripts once per change, not every step.
    lists: Lists,
}

/// List and map tree values as scripts read them: by name, the revision and the value.
type Lists = HashMap<String, (u64, TreeValue)>;

/// The objects running behaviour trees in this play.
#[derive(Default)]
pub(crate) struct Behaviours {
    agents: HashMap<StableId, Agent>,
    /// Trees read this play, by path: compiled, or why they could not be.
    trees: HashMap<String, Result<Arc<Tree>, String>>,
    noises: Vec<Noise>,
    steer: HashMap<StableId, Steer>,
    /// The way each object Move To steers goes, as found for its goal.
    routes: HashMap<StableId, Route>,
    face: HashMap<StableId, Face>,
    /// Trees whose problem the console already shows.
    told: HashSet<String>,
    /// What the scripts read of the trees, as last given to them.
    view: bayleaf_script::BehaviourView,
    /// The number the next sound or event gets.
    next_noise: u64,
    /// The first sound or event (by [`Noise::seq`]) a tree with Hearing has yet to listen for:
    /// it and those after it stay until that tree's next tick, however slow its Rate.
    listening: Option<u64>,
    /// While trees tick, the trees are taken out and this stands in for them: what happens
    /// meanwhile is kept here and brought into the trees after each tick ([`settle`]).
    ticking: bool,
    /// Scripts' requests made while trees tick: by, object, request.
    requests: Vec<(StableId, StableId, bayleaf_script::BehaviourRequest)>,
    /// A scene took the playing scene's place while trees ticked: they start over.
    reset: bool,
    /// The scene's structure and number of objects when the trees last matched its Behaviour Tree
    /// components: they match until either changes, so a step does not look at every object.
    synced: Option<(u64, usize)>,
}

impl Behaviours {
    /// Drops every object's tree and what they did, as when another scene takes the playing
    /// scene's place; the trees read stay.
    fn start_over(&mut self) {
        self.agents.clear();
        self.noises.clear();
        self.steer.clear();
        self.routes.clear();
        self.face.clear();
        self.requests.clear();
        self.listening = None;
        self.reset = false;
        self.synced = None;
    }

    /// Works out again which sounds and events trees with Hearing have yet to listen for.
    fn relisten(&mut self) {
        self.listening = listening_from(&self.agents);
    }
}

/// The first sound or event a tree with Hearing has yet to listen for: the oldest mark of the
/// agents that hear and ticked before (one that has not ticked hears those of the last second).
fn listening_from(agents: &HashMap<StableId, Agent>) -> Option<u64> {
    agents.values().filter(|a| a.runner.tree().hears()).filter_map(|a| a.heard_from).min()
}

/// Another scene took the playing scene's place: every tree starts over on the next step, with its
/// values and nodes as at the start.
pub(crate) fn reset(b: &mut Behaviours) {
    if b.ticking {
        // What the old scene's scripts made or asked during this tick goes with it.
        b.noises.clear();
        b.requests.clear();
        b.reset = true;
    } else {
        b.start_over();
    }
}

/// Keeps `noise` to be heard, numbered after those before it. Sounds and events go when older than
/// [`NOISE_SECONDS`] unless a tree with Hearing has yet to listen for them (from `listening` on),
/// and the oldest go past the most kept.
fn keep_noise(noises: &mut Vec<Noise>, next: &mut u64, listening: Option<u64>, mut noise: Noise) {
    noise.seq = *next;
    *next = next.wrapping_add(1);
    let time = noise.time;
    noises.retain(|n| time - n.time <= NOISE_SECONDS || listening.is_some_and(|from| n.seq >= from));
    if noises.len() >= MAX_NOISES {
        let extra = noises.len() + 1 - MAX_NOISES;
        noises.drain(..extra);
    }
    noises.push(noise);
}

/// Records a sound or event someone made at `at`, heard within `carries`.
pub(crate) fn noise(session: &mut Session, by: Option<StableId>, at: [f32; 3], name: &str, carries: f32) {
    let Some(play) = session.play.as_mut() else { return };
    let time = play.time;
    let b = &mut play.behaviours;
    keep_noise(&mut b.noises, &mut b.next_noise, b.listening, Noise { time, seq: 0, at, by, name: name.to_owned(), carries });
}

/// How far a sound a script plays from a place carries, for hearing.
const SOUND_CARRIES: f32 = 20.0;

/// Records a sound a script played: object `by`'s Audio Source (heard within its range), or a
/// sound file from a place.
pub(crate) fn script_sound(session: &mut Session, by: StableId, at: Option<[f32; 3]>) {
    let (place, carries) = match at {
        Some(at) => (Some(at), SOUND_CARRIES),
        None => {
            let range = session.scene.get::<bayleaf_scene::components::AudioSource>(by).map_or(0.0, |a| a.range);
            (position_of(session, by), if range > 0.0 { range } else { SOUND_CARRIES })
        }
    };
    let Some(place) = place else { return };
    noise(session, Some(by), place, "", carries);
}

/// Where object `id` is in the world.
fn position_of(session: &Session, id: StableId) -> Option<[f32; 3]> {
    session.scene.world_matrix(id).map(|m| m.w_axis.truncate().as_vec3().to_array())
}

/// Which way object `id` faces: degrees about up, 0 looking down -Z.
fn yaw_of(session: &Session, id: StableId) -> Option<f32> {
    let forward = session.scene.world_matrix(id)?.transform_vector3(DVec3::NEG_Z);
    Some((-forward.x).atan2(-forward.z).to_degrees() as f32)
}

/// Lower case, without spaces, `_` and `-`, as searches match names.
fn plain(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, ' ' | '_' | '-')).flat_map(char::to_lowercase).collect()
}

fn matches(session: &Session, id: StableId, find: &Find) -> bool {
    match find {
        Find::Tag(tag) => session.scene.get::<Tags>(id).is_some_and(|t| t.0.iter().any(|t| plain(t) == plain(tag))),
        Find::Name(name) => session.scene.name(id).is_some_and(|n| plain(n) == plain(name)),
        Find::Component(component) => {
            let wanted = plain(component);
            session.scene.component_kinds(id).iter().any(|(name, label)| plain(name) == wanted || plain(label) == wanted)
        }
    }
}

/// Reads and compiles the tree at `path` (relative to the project folder).
fn load(session: &Session, path: &str) -> Result<Arc<Tree>, String> {
    let full = session.allowed(&session.script_dir().join(path), Access::Read).map_err(|e| e.to_string())?;
    let text = std::fs::read_to_string(&full).map_err(|e| format!("cannot be read: {e}"))?;
    let graph = bayleaf_graph::Graph::from_json(&text, bayleaf_graph::registered(&bayleaf_behaviour::CATALOG)).map_err(|e| e.to_string())?;
    bayleaf_behaviour::compile(&graph).map(Arc::new).map_err(|problems| bayleaf_graph::summary(&problems))
}

/// A seed for an object's random choices: the same object chooses the same way each play.
fn seed(id: StableId) -> u64 {
    let v = id.as_u128();
    (v as u64) ^ ((v >> 64) as u64)
}

/// Gives each object with a Behaviour Tree a runner (spawned ones too), and drops those of objects
/// that went, were switched off (a tree starts over when its object comes back) or changed their
/// tree.
fn sync(session: &mut Session, b: &mut Behaviours) {
    // A scene without trees is not walked.
    let wanted: Vec<(StableId, BehaviourTree)> = if session.scene.any_has::<BehaviourTree>() {
        session
            .scene
            .active_world_matrices()
            .into_iter()
            .filter_map(|(id, _)| session.scene.get::<BehaviourTree>(id).filter(|t| !t.tree.is_empty()).map(|t| (id, t.clone())))
            .collect()
    } else {
        Vec::new()
    };
    let keep: HashSet<StableId> = wanted.iter().map(|(id, _)| *id).collect();
    b.agents.retain(|id, a| keep.contains(id) && wanted.iter().any(|(w, t)| w == id && t.tree == a.path));
    // A Character a dropped tree walked stops walking.
    let stopped: Vec<StableId> = b.steer.keys().filter(|id| !b.agents.contains_key(id)).copied().collect();
    for id in stopped {
        b.steer.remove(&id);
        walk(session, id, [0.0; 3]);
    }
    let ended: Vec<StableId> = b.routes.keys().filter(|id| !b.agents.contains_key(id)).copied().collect();
    for id in ended {
        end_route(session, &mut b.routes, id);
    }
    b.face.retain(|id, _| b.agents.contains_key(id));
    for (id, component) in wanted {
        if b.agents.contains_key(&id) {
            continue;
        }
        let tree = b.trees.entry(component.tree.clone()).or_insert_with(|| load(session, &component.tree)).clone();
        match tree {
            Ok(tree) => {
                b.agents.insert(id, Agent { path: component.tree, runner: Runner::new(tree, seed(id)), wait: 0.0, heard_from: None, lists: Lists::new() });
            }
            Err(error) => {
                if b.told.insert(component.tree.clone()) {
                    let who = session.scene.name(id).unwrap_or("Object").to_owned();
                    session.say(
                        Level::Error,
                        crate::msg!("[{who}] cannot run the behaviour tree {path}: {error}", who = who, path = component.tree, error = error),
                    );
                }
            }
        }
    }
}

/// One play step: each tree whose time came ticks, then Move To and Look At steer their objects.
pub(crate) fn step(session: &mut Session, dt: f32) {
    let Some(play) = session.play.as_mut() else { return };
    let mut b = std::mem::take(&mut play.behaviours);
    play.behaviours.ticking = true;
    let now = play.time;
    let shape = |session: &Session| (session.scene.structure(), session.scene.object_count());
    if b.synced != Some(shape(session)) {
        sync(session, &mut b);
        b.synced = Some(shape(session));
    }
    b.relisten();
    let rates: HashMap<StableId, f32> = b.agents.keys().filter_map(|id| session.scene.get::<BehaviourTree>(*id).map(|t| (*id, t.rate))).collect();
    let mut due: Vec<StableId> = Vec::new();
    for (id, agent) in &mut b.agents {
        agent.wait -= dt;
        if agent.wait <= 0.0 {
            due.push(*id);
            let rate = rates.get(id).copied().unwrap_or(0.0);
            agent.wait = if rate > 0.0 { (agent.wait + 1.0 / rate).max(0.0) } else { 0.0 };
        }
    }
    due.sort_unstable();
    let mut messages: Vec<(StableId, String)> = Vec::new();
    for id in due {
        if !session.scene.contains(id) {
            continue;
        }
        // Marks only move on while trees tick, so `listening` from before keeps all they wait for.
        let Behaviours { agents, noises, next_noise, steer, routes, face, view, listening, .. } = &mut b;
        let Some(agent) = agents.get_mut(&id) else { continue };
        let heard_from = agent.heard_from.replace(*next_noise);
        let lists = &mut agent.lists;
        let mut world = PlayWorld { session, noises, next_noise, steer, routes, face, view, lists, now, heard_from, listening: *listening };
        agent.runner.tick(id, &mut world, now);
        messages.extend(agent.runner.take_messages().into_iter().map(|m| (id, m)));
        if !settle(session, &mut b) {
            break;
        }
    }
    b.relisten();
    move_agents(session, &mut b, dt);
    settle(session, &mut b);
    if let Some(play) = session.play.as_mut() {
        play.behaviours = b;
        let view = script_view(&mut play.behaviours);
        play.behaviours.view = view.clone();
        play.host.set_behaviour(view);
    }
    for (id, message) in messages {
        let who = session.scene.name(id).unwrap_or("Object").to_owned();
        session.say(Level::Error, crate::msg!("[{who} · behaviour tree] {message}", who = who, message = message));
    }
}

/// Brings into `b` what happened in the stand-in while a tree ticked: when another scene took the
/// playing scene's place, the trees start over (false); sounds and events scripts made stay to be
/// heard, and what scripts asked of the trees is done.
fn settle(session: &mut Session, b: &mut Behaviours) -> bool {
    let Some(play) = session.play.as_mut() else { return true };
    let stand_in = &mut play.behaviours;
    let went_on = !std::mem::take(&mut stand_in.reset);
    if !went_on {
        b.start_over();
    }
    for noise in std::mem::take(&mut stand_in.noises) {
        keep_noise(&mut b.noises, &mut b.next_noise, b.listening, noise);
    }
    for (by, object, request) in std::mem::take(&mut stand_in.requests) {
        if let Err(error) = change(b, object, request) {
            refused(session, by, object, &error);
        }
    }
    went_on
}

/// Moves and turns the objects Move To and Look At steer, by `dt` seconds.
fn move_agents(session: &mut Session, b: &mut Behaviours, dt: f32) {
    let steering: Vec<(StableId, Steer)> = b.steer.iter().map(|(id, s)| (*id, *s)).collect();
    for (id, steer) in steering {
        let Some(at) = position_of(session, id) else { continue };
        if ground_distance(at, steer.goal) <= steer.within.max(1e-3) {
            b.steer.remove(&id);
            end_route(session, &mut b.routes, id);
            walk(session, id, [0.0; 3]);
            continue;
        }
        let Some(towards) = heading(session, &mut b.routes, id, steer, at) else { continue };
        let to = Vec3::new(towards[0] - at[0], 0.0, towards[2] - at[2]);
        let distance = to.length();
        if distance <= 1e-6 {
            continue;
        }
        let direction = to / distance;
        if !b.face.contains_key(&id) {
            turn_by(session, id, (-direction.x).atan2(-direction.z).to_degrees(), WALK_TURN * dt);
        }
        let velocity = (direction * steer.speed).to_array();
        if !walk(session, id, velocity) {
            let travel = (steer.speed * dt).min(distance);
            move_by(session, id, (direction * travel).as_dvec3());
        }
    }
    let facing: Vec<(StableId, Face)> = b.face.iter().map(|(id, f)| (*id, *f)).collect();
    for (id, face) in facing {
        let by = if face.speed <= 0.0 { 360.0 } else { face.speed * dt };
        if turn_by(session, id, face.yaw, by) {
            b.face.remove(&id);
        }
    }
}

/// How far apart two points are on the ground (across X and Z).
fn ground_distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

/// Where object `id`, at `at`, heads now for Move To: the next corner of its way, or the goal
/// itself when its way goes straight or it has walked the way's corners; `None` while its
/// Navigation Agent takes it. Finds a way when there is none yet or the goal moved far enough.
fn heading(session: &mut Session, routes: &mut HashMap<StableId, Route>, id: StableId, steer: Steer, at: [f32; 3]) -> Option<[f32; 3]> {
    let left = ground_distance(at, steer.goal);
    let stale = routes.get(&id).is_none_or(|r| ground_distance(r.goal, steer.goal) > (left * REPLAN_SHARE).max(REPLAN_LEAST));
    if stale {
        let goal = DVec3::from(steer.goal.map(f64::from));
        let way = crate::navigation::route(session, id, goal, f64::from(steer.speed));
        routes.insert(id, Route { goal: steer.goal, way, next: 0 });
    }
    let route = routes.get_mut(&id)?;
    match &route.way {
        crate::navigation::Route::Straight => Some(steer.goal),
        // The agent moves it while it is on its way; once it stops (at its stopping distance, or
        // finding no way), the rest is straight.
        crate::navigation::Route::Agent => (crate::navigation::status(session, id) != Some("moving")).then_some(steer.goal),
        crate::navigation::Route::Corners { points, reach } => {
            while let Some(corner) = points.get(route.next) {
                let corner = corner.as_vec3().to_array();
                if f64::from(ground_distance(at, corner)) > *reach {
                    return Some(corner);
                }
                route.next += 1;
            }
            Some(steer.goal)
        }
    }
}

/// Forgets the way Move To found for object `id`, stopping its Navigation Agent when that took it.
fn end_route(session: &mut Session, routes: &mut HashMap<StableId, Route>, id: StableId) {
    if routes.remove(&id).is_some_and(|r| r.way == crate::navigation::Route::Agent) && session.scene.contains(id) {
        let _ = crate::navigation::stop(session, id);
    }
}

/// Walks object `id`'s Character at `velocity`; false when it has none in the physics world.
fn walk(session: &mut Session, id: StableId, velocity: [f32; 3]) -> bool {
    let character = session.scene.get::<CharacterBody>(id).is_some() || session.scene.get::<CharacterBody2d>(id).is_some();
    if !character {
        return false;
    }
    #[cfg(any(feature = "physics", feature = "physics2d"))]
    if let Some(physics) = session.play.as_mut().and_then(|p| p.physics.as_mut())
        && physics.is_character(id)
    {
        return physics.walk(id, velocity);
    }
    let _ = velocity;
    false
}

/// Moves object `id` by `delta` in the world.
fn move_by(session: &mut Session, id: StableId, delta: DVec3) {
    let in_parent = match session.scene.parent(id).and_then(|p| session.scene.world_matrix(p)) {
        Some(parent) => parent.inverse().transform_vector3(delta),
        None => delta,
    };
    let Some(mut transform) = session.scene.get::<Transform>(id).cloned() else { return };
    for (axis, by) in transform.position.iter_mut().zip(in_parent.to_array()) {
        *axis += by;
    }
    if transform.position.iter().all(|p| p.is_finite()) {
        let _ = session.scene.set(id, transform);
    }
}

/// Turns object `id` about its up axis towards `yaw` degrees, by at most `by` degrees; true when
/// it faces it.
fn turn_by(session: &mut Session, id: StableId, yaw: f32, by: f32) -> bool {
    let Some(now) = yaw_of(session, id) else { return true };
    let turn = turn_between(now, yaw);
    let step = turn.clamp(-by.abs(), by.abs());
    if let Some(mut transform) = session.scene.get::<Transform>(id).cloned() {
        transform.rotation[1] = (transform.rotation[1] + step + 180.0).rem_euclid(360.0) - 180.0;
        if transform.rotation.iter().all(|r| r.is_finite()) {
            let _ = session.scene.set(id, transform);
        }
    }
    (turn - step).abs() <= 1.0
}

/// The world a tree sees: the playing session.
struct PlayWorld<'a> {
    session: &'a mut Session,
    noises: &'a mut Vec<Noise>,
    next_noise: &'a mut u64,
    steer: &'a mut HashMap<StableId, Steer>,
    routes: &'a mut HashMap<StableId, Route>,
    face: &'a mut HashMap<StableId, Face>,
    view: &'a mut bayleaf_script::BehaviourView,
    /// The ticking object's [`Agent::lists`].
    lists: &'a mut Lists,
    now: f64,
    /// See [`Agent::heard_from`].
    heard_from: Option<u64>,
    /// See [`Behaviours::listening`].
    listening: Option<u64>,
}

impl PlayWorld<'_> {
    /// Objects that may match: every object of the scene switched on but `me`. Sight sees an
    /// object whether or not it has a collider; physics, when it runs, only decides what blocks
    /// the view.
    fn near(&self, me: StableId) -> Vec<StableId> {
        self.session.scene.active_world_matrices().into_iter().map(|(id, _)| id).filter(|id| *id != me).collect()
    }

    /// Whether nothing stands between `from` and object `target` at `to`.
    fn clear_line(&self, me: StableId, from: [f32; 3], to: [f32; 3], target: StableId) -> bool {
        #[cfg(any(feature = "physics", feature = "physics2d"))]
        if let Some(physics) = self.session.play.as_ref().and_then(|p| p.physics.as_ref()) {
            let from = DVec3::from(from.map(f64::from));
            let along = DVec3::from(to.map(f64::from)) - from;
            let distance = along.length();
            let Some(hit) = physics.raycast(from, along, distance, bayleaf_physics::Filter::skipping(me)) else { return true };
            let scene = &self.session.scene;
            return hit.distance >= distance - 0.05 || hit.object == target || scene.is_inside(hit.object, target) || scene.is_inside(target, hit.object);
        }
        let _ = (me, from, to, target);
        true
    }
}

impl World for PlayWorld<'_> {
    fn position(&self, object: StableId) -> Option<[f32; 3]> {
        position_of(self.session, object)
    }

    fn yaw(&self, object: StableId) -> Option<f32> {
        yaw_of(self.session, object)
    }

    fn find(&mut self, me: StableId, find: &Find) -> Option<StableId> {
        let here = Vec3::from(position_of(self.session, me)?);
        self.session
            .scene
            .active_world_matrices()
            .into_iter()
            .filter(|(id, _)| *id != me && matches(self.session, *id, find))
            .map(|(id, m)| (id, m.w_axis.truncate().as_vec3().distance_squared(here)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }

    fn sight(&mut self, me: StableId, spec: &SightSpec) -> Option<(StableId, [f32; 3])> {
        let here = position_of(self.session, me)?;
        let yaw = yaw_of(self.session, me)?;
        let eye = [here[0], here[1] + spec.eye, here[2]];
        let mut best: Option<(f32, StableId, [f32; 3])> = None;
        for id in self.near(me) {
            if !matches(self.session, id, &spec.find) {
                continue;
            }
            let Some(at) = position_of(self.session, id) else { continue };
            let middle = [at[0], at[1] + spec.eye * 0.5, at[2]];
            let distance = Vec3::from(middle).distance(Vec3::from(eye));
            if distance > spec.range || best.is_some_and(|(d, ..)| d <= distance) {
                continue;
            }
            let (dx, dz) = (at[0] - here[0], at[2] - here[2]);
            let inside = dx.hypot(dz) < 1e-3 || turn_between(yaw, (-dx).atan2(-dz).to_degrees()).abs() <= spec.angle * 0.5;
            if inside && self.clear_line(me, eye, middle, id) {
                best = Some((distance, id, at));
            }
        }
        best.map(|(_, id, at)| (id, at))
    }

    fn hearing(&mut self, me: StableId, spec: &HearingSpec, since: f64) -> Option<(Option<StableId>, [f32; 3])> {
        let here = Vec3::from(position_of(self.session, me)?);
        self.noises
            .iter()
            .filter(|n| self.heard_from.map_or(n.time > since, |from| n.seq >= from))
            .filter(|n| n.by != Some(me) && (spec.listen.is_empty() || n.name == spec.listen))
            .filter(|n| Vec3::from(n.at).distance(here) <= spec.range.min(n.carries))
            .max_by_key(|n| n.seq)
            .map(|n| (n.by, n.at))
    }

    fn stopped(&self) -> bool {
        // Another scene took the playing scene's place (or play ended) during this tick: what the
        // tree does next would land in a world that is not its own.
        self.session.play.as_ref().is_none_or(|p| p.behaviours.reset)
    }

    fn act(&mut self, me: StableId, action: Action) -> Result<Option<StableId>, String> {
        if self.stopped() {
            return Ok(None);
        }
        let session = &mut *self.session;
        match action {
            Action::Steer(Some(steer)) => {
                self.steer.insert(me, steer);
            }
            Action::Steer(None) => {
                end_route(session, self.routes, me);
                if self.steer.remove(&me).is_some() {
                    walk(session, me, [0.0; 3]);
                }
            }
            Action::Face(Some(face)) => {
                if face.speed <= 0.0 {
                    turn_by(session, me, face.yaw, 360.0);
                    self.face.remove(&me);
                } else {
                    self.face.insert(me, face);
                }
            }
            Action::Face(None) => {
                self.face.remove(&me);
            }
            Action::Animation { state, name, fade, looping } => {
                let done = if state {
                    crate::animation::go_to_state(session, me, &name, fade)
                } else {
                    crate::animation::play_clip(session, me, &name, fade, looping)
                };
                done.map_err(|e| format!("cannot play {name}: {e}"))?;
            }
            Action::Sound { sound, volume, heard } => {
                let at = position_of(session, me).unwrap_or([0.0; 3]);
                if heard > 0.0 {
                    keep_noise(
                        self.noises,
                        self.next_noise,
                        self.listening,
                        Noise { time: self.now, seq: 0, at, by: Some(me), name: String::new(), carries: heard },
                    );
                }
                let played = if sound.is_empty() { crate::sound::play_object(session, me) } else { crate::sound::play_at(session, &sound, at, volume) };
                played.map_err(|e| format!("cannot play the sound: {e}"))?;
            }
            Action::Event { to, name, value, heard } => {
                if heard > 0.0 {
                    let at = position_of(session, me).unwrap_or([0.0; 3]);
                    keep_noise(
                        self.noises,
                        self.next_noise,
                        self.listening,
                        Noise { time: self.now, seq: 0, at, by: Some(me), name: name.clone(), carries: heard },
                    );
                }
                if !session.scene.contains(to) {
                    return Err(format!("cannot send {name}: the object it goes to is gone"));
                }
                send(session, to, &name, value);
            }
            Action::Spawn { prefab, position } => {
                return crate::play::spawn(session, &prefab, position).map(Some).map_err(|e| format!("could not spawn {prefab}: {e}"));
            }
            Action::Call { function } => send(session, me, &format!("call:{function}"), 0.0),
        }
        Ok(None)
    }

    fn call(&mut self, me: StableId, function: &str, values: &[Held<'_>]) -> Result<Vec<Answer>, String> {
        if self.stopped() {
            return Ok(Vec::new());
        }
        // The scripts read this tree's values as they are now: a function's inputs.
        let read = values.iter().map(|held| (held.name.to_owned(), tree_value(self.lists, held.name, held.value, held.revision))).collect();
        self.view.objects.insert(me, read);
        if let Some(play) = self.session.play.as_mut() {
            play.host.set_behaviour(self.view.clone());
        }
        send(self.session, me, &format!("call:{function}"), 0.0);
        if self.stopped() {
            return Ok(Vec::new());
        }
        // What they asked of this tree while the function ran (its outputs, a finish) counts at
        // once; what they asked of other trees waits for the end of this tick.
        let Some(play) = self.session.play.as_mut() else { return Ok(Vec::new()) };
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut play.behaviours.requests).into_iter().partition(|(_, object, _)| *object == me);
        play.behaviours.requests = rest;
        let mut answers = Vec::new();
        for (by, _, request) in mine {
            let answer = match request {
                BehaviourRequest::Set { name, value } => tree_val(value).map(|value| Answer::Set(name, value)),
                BehaviourRequest::List { name, change } => list_change(change).map(|change| Answer::List(name, change)),
                BehaviourRequest::Map { name, change } => map_change(change).map(|change| Answer::Map(name, change)),
                BehaviourRequest::Finish { succeeded } => Ok(Answer::Finish(succeeded)),
            };
            match answer {
                Ok(answer) => answers.push(answer),
                Err(error) => refused(self.session, by, me, &error),
            }
        }
        Ok(answers)
    }
}

/// A tree value as scripts read it. Text is shared; a list's items or a map's entries are copied
/// once per change (by its `revision`) and kept in `lists`.
fn tree_value(lists: &mut Lists, name: &str, value: &Val, revision: u64) -> TreeValue {
    match value {
        Val::Vector(v) => TreeValue::Vector(*v),
        Val::Object(o) => TreeValue::Object(*o),
        Val::Text(text) => TreeValue::Text(Arc::clone(text)),
        Val::List(_) | Val::Map(_) => {
            if let Some((kept, read)) = lists.get(name)
                && *kept == revision
            {
                return read.clone();
            }
            let read = match value {
                Val::Map(entries) => TreeValue::Map(entries.iter().map(|(k, v)| (k.clone(), event_arg(v))).collect()),
                Val::List(items) => TreeValue::List(items.iter().map(event_arg).collect()),
                _ => TreeValue::List(Arc::from([])),
            };
            lists.insert(name.to_owned(), (revision, read.clone()));
            read
        }
        other => TreeValue::Number(other.number()),
    }
}

/// An item of a list tree value as scripts read it.
fn event_arg(value: &Val) -> EventArg {
    match value {
        Val::Number(n) => EventArg::Number(*n as f32),
        Val::Whole(n) => EventArg::Whole(*n),
        Val::Bool(b) => EventArg::Flag(*b),
        Val::Vector(v) => EventArg::Vector(*v),
        Val::Object(o) => EventArg::Object(*o),
        Val::Text(text) => EventArg::Text(text.to_string()),
        // A list's items and a map's values are never lists or maps.
        Val::List(_) | Val::Map(_) => EventArg::List(Vec::new()),
    }
}

/// A list item a script gave, as the tree holds it.
fn item_val(value: EventArg) -> Result<Val, String> {
    Ok(match value {
        EventArg::Number(n) => Val::Number(f64::from(n)),
        EventArg::Whole(n) => Val::Whole(n),
        EventArg::Flag(b) => Val::Bool(b),
        EventArg::Vector(v) => Val::Vector(v),
        EventArg::Object(o) => Val::Object(o),
        EventArg::Text(text) => Val::Text(text.into()),
        EventArg::List(_) | EventArg::Map(_) => return Err("a list's item or a map's value is one value, not a list or map".to_owned()),
    })
}

/// A value a script set, as the tree holds it.
fn tree_val(value: TreeValue) -> Result<Val, String> {
    Ok(match value {
        TreeValue::Number(n) => Val::Number(n),
        TreeValue::Vector(v) => Val::Vector(v),
        TreeValue::Object(o) => Val::Object(o),
        TreeValue::Text(text) => Val::Text(text),
        TreeValue::List(items) => Val::List(Arc::new(items.iter().cloned().map(item_val).collect::<Result<_, _>>()?)),
        TreeValue::Map(entries) => Val::Map(Arc::new(entries.iter().map(|(k, v)| Ok((k.clone(), item_val(v.clone())?))).collect::<Result<_, String>>()?)),
    })
}

/// A change a script asked of a map tree value, as the tree does it.
fn map_change(change: TreeMapChange) -> Result<MapChange, String> {
    Ok(match change {
        TreeMapChange::Set(key, value) => MapChange::Set(key, item_val(value)?),
        TreeMapChange::Remove(key) => MapChange::Remove(key),
        TreeMapChange::Clear => MapChange::Clear,
    })
}

/// A change a script asked of a list tree value, as the tree does it.
fn list_change(change: TreeListChange) -> Result<ListChange, String> {
    Ok(match change {
        TreeListChange::Add(item) => ListChange::Add(item_val(item)?),
        TreeListChange::Insert(index, item) => ListChange::Insert(index, item_val(item)?),
        TreeListChange::Replace(index, item) => ListChange::Replace(index, item_val(item)?),
        TreeListChange::Remove(index) => ListChange::Remove(index),
        TreeListChange::Clear => ListChange::Clear,
    })
}

/// Delivers a message to the scripts of `to` now, and does what they asked.
fn send(session: &mut Session, to: StableId, name: &str, value: f32) {
    let input = Arc::clone(&session.input);
    if let Some(play) = session.play.as_mut() {
        play.host.send(&mut session.scene, to, name, value, play.time, &input);
    }
    crate::play::after_message(session);
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec =
        |id, label, params, mutates, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates, enabled: playing, run };
    vec![
        spec(
            "behaviour.get",
            "Read Behaviour Tree",
            "{id?}: in play mode, what the object's behaviour tree does now: {id, name, tree, nodes: [{node, result: \"running\" | \"succeeded\" | \"failed\", running}], values: {name: value}, types: {name: type}} (an object value is its id, or null; a text or file value is text, a file by its path, empty for none; a list is an array of its items; a map is an object of its values by key; a type is as graph variables name theirs, a list's \"list:<type>\", a map's \"map:text:<type>\"), each node by its id in the tree's graph with what it gave the last time it ran; without id, every object running a tree: {trees: [...]}",
            Mutates::No,
            get,
        ),
        spec(
            "behaviour.value.set",
            "Set Tree Value",
            "{id, name, value}: in play mode, sets a value of the object's behaviour tree (a number, true/false, three numbers, text, a file's path (empty or null for none), or an object's id or null; for a list, an array of its items; for a map, an object of its values by key), as its type holds it",
            Mutates::No,
            value_set,
        ),
        spec(
            "behaviour.finish",
            "Finish Tree Task",
            "{id, succeeded: true/false}: in play mode, finishes the object's Run Function that waits for its script, with success or failure",
            Mutates::No,
            finish,
        ),
    ]
}

fn playing(session: &Session) -> Result<(), crate::Message> {
    if session.is_playing() { Ok(()) } else { Err(crate::msg!("behaviour trees run in play mode")) }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GetParams {
    #[serde(default)]
    id: Option<StableId>,
}

fn describe(session: &Session, id: StableId, agent: &Agent) -> Value {
    let mut out = agent.runner.report();
    out["id"] = json!(id);
    out["name"] = json!(session.scene.name(id).unwrap_or("Object"));
    out["tree"] = json!(agent.path);
    out
}

fn behaviours(session: &Session) -> Result<&Behaviours, CommandError> {
    session.play.as_ref().map(|p| &p.behaviours).ok_or_else(|| CommandError::Said(crate::msg!("behaviour trees run in play mode")))
}

fn get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: GetParams = parse(params)?;
    let b = behaviours(session)?;
    match p.id {
        Some(id) => {
            let agent = b.agents.get(&id).ok_or_else(|| CommandError::Said(crate::msg!("object {id} runs no behaviour tree", id = id)))?;
            Ok(describe(session, id, agent))
        }
        None => {
            let mut ids: Vec<&StableId> = b.agents.keys().collect();
            ids.sort_unstable();
            Ok(json!({ "trees": ids.into_iter().filter_map(|id| b.agents.get(id).map(|a| describe(session, *id, a))).collect::<Vec<_>>() }))
        }
    }
}

/// What object `id`'s tree did, by graph node: `(node, result, running)`; for the Graph panel.
impl Session {
    pub fn behaviour_report(&self, id: StableId) -> Option<Value> {
        let agent = self.play.as_ref()?.behaviours.agents.get(&id)?;
        Some(describe(self, id, agent))
    }

    /// The objects running the behaviour tree file `file`, in id order.
    pub fn behaviour_objects(&self, file: &std::path::Path) -> Vec<StableId> {
        let Some(play) = self.play.as_ref() else { return Vec::new() };
        let dir = self.script_dir();
        let mut ids: Vec<StableId> = play.behaviours.agents.iter().filter(|(_, a)| dir.join(&a.path) == file).map(|(id, _)| *id).collect();
        ids.sort_unstable();
        ids
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ValueParams {
    id: StableId,
    name: String,
    value: Value,
}

fn agent_mut(session: &mut Session, id: StableId) -> Result<&mut Agent, CommandError> {
    session
        .play
        .as_mut()
        .and_then(|p| p.behaviours.agents.get_mut(&id))
        .ok_or_else(|| CommandError::Said(crate::msg!("object {id} runs no behaviour tree", id = id)))
}

fn value_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ValueParams = parse(params)?;
    let declared = agent_mut(session, p.id)?.runner.tree().value(&p.name).map(|d| (d.ty.stored(), d.shape));
    let value = match declared {
        Some((ty, bayleaf_graph::Shape::List)) => {
            let Value::Array(items) = &p.value else {
                return Err(CommandError::BadParams(format!("{} is a list: give its items as an array", p.name)));
            };
            Val::List(Arc::new(items.iter().map(|item| agent_value(session, Some(ty), item)).collect::<Result<_, _>>()?))
        }
        Some((ty, bayleaf_graph::Shape::Map)) => {
            let Value::Object(entries) = &p.value else {
                return Err(CommandError::BadParams(format!("{} is a map: give its values by key as an object", p.name)));
            };
            Val::Map(Arc::new(entries.iter().map(|(k, v)| Ok((k.clone(), agent_value(session, Some(ty), v)?))).collect::<Result<_, CommandError>>()?))
        }
        other => agent_value(session, other.map(|(ty, _)| ty), &p.value)?,
    };
    let agent = agent_mut(session, p.id)?;
    agent.runner.set_value(&p.name, value).map_err(CommandError::Failed)?;
    Ok(json!({}))
}

/// A value an agent gave for a tree value that holds `ty` (as stored): text for a text or file
/// value, an object's id for an object value.
fn agent_value(session: &Session, ty: Option<bayleaf_graph::VariableType>, value: &Value) -> Result<Val, CommandError> {
    let text = ty == Some(bayleaf_graph::VariableType::Text);
    Ok(match value {
        Value::Null if text => Val::Text(Arc::from("")),
        Value::Null => Val::Object(None),
        Value::Bool(b) => Val::Bool(*b),
        Value::Number(n) => Val::Number(n.as_f64().filter(|f| f.is_finite()).ok_or_else(|| CommandError::BadParams("the value must be finite".to_owned()))?),
        Value::String(t) if text => Val::Text(Arc::from(t.as_str())),
        Value::String(t) => {
            let id = StableId::parse_hex(t).map_err(|e| CommandError::BadParams(e.to_string()))?;
            if !session.scene.contains(id) {
                return Err(CommandError::Said(crate::msg!("there is no object {id}", id = id)));
            }
            Val::Object(Some(id))
        }
        other => {
            Val::Vector(bayleaf_graph::as_triple(other).filter(|v| v.iter().all(|c| c.is_finite())).ok_or_else(|| {
                CommandError::BadParams("the value must be a number, true or false, three numbers, text, or an object's id or null".to_owned())
            })?)
        }
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FinishParams {
    id: StableId,
    succeeded: bool,
}

fn finish(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FinishParams = parse(params)?;
    agent_mut(session, p.id)?.runner.finish_task(p.succeeded);
    Ok(json!({}))
}

/// Scripts' requests: set a tree value, or finish the Run Function waiting on them. While trees
/// tick (a script a tree called, or sent an event to, asks), it is done right after that tree's
/// tick; what a script asks of the tree whose Run Function is calling it, at once.
pub(crate) fn apply_script(session: &mut Session, by: StableId, object: StableId, request: bayleaf_script::BehaviourRequest) {
    let Some(play) = session.play.as_mut() else { return };
    let b = &mut play.behaviours;
    if b.ticking {
        b.requests.push((by, object, request));
        return;
    }
    if let Err(error) = change(b, object, request) {
        refused(session, by, object, &error);
    }
}

/// Does what a script asked of object `object`'s tree.
fn change(b: &mut Behaviours, object: StableId, request: BehaviourRequest) -> Result<(), String> {
    let agent = b.agents.get_mut(&object).ok_or_else(|| format!("object {object} runs no behaviour tree"))?;
    match request {
        BehaviourRequest::Set { name, value } => agent.runner.set_value(&name, tree_val(value)?),
        BehaviourRequest::List { name, change } => agent.runner.change_list(&name, list_change(change)?),
        BehaviourRequest::Map { name, change } => agent.runner.change_map(&name, map_change(change)?),
        BehaviourRequest::Finish { succeeded } => {
            agent.runner.finish_task(succeeded);
            Ok(())
        }
    }
}

/// Tells the console a script's request to a tree was refused.
fn refused(session: &mut Session, by: StableId, object: StableId, error: &str) {
    let who = session.scene.name(by).unwrap_or("Object").to_owned();
    let target = session.scene.name(object).unwrap_or("Object").to_owned();
    session.say(Level::Error, crate::msg!("[{who}] cannot change the behaviour tree of {target}: {error}", who = who, target = target, error = error));
}

/// How many sounds and events are kept to be heard.
#[cfg(test)]
pub(crate) fn noises_kept(session: &Session) -> usize {
    session.play.as_ref().map_or(0, |p| p.behaviours.noises.len())
}

/// What scripts read of the trees in the next calls: each object's tree values.
fn script_view(b: &mut Behaviours) -> bayleaf_script::BehaviourView {
    let mut view = bayleaf_script::BehaviourView::default();
    for (id, agent) in &mut b.agents {
        let Agent { runner, lists, .. } = agent;
        let values = runner
            .tree()
            .values
            .iter()
            .filter_map(|decl| {
                let value = runner.value_ref(&decl.name)?;
                let revision = runner.revision(&decl.name)?;
                Some((decl.name.clone(), tree_value(lists, &decl.name, value, revision)))
            })
            .collect();
        view.objects.insert(*id, values);
    }
    view
}
