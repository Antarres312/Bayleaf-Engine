//! A [`Runner`] runs a compiled [`Tree`] for one object: each [`tick`](Runner::tick) walks down
//! from the Root to the nodes running, as the public descriptions of behaviour trees put it. It
//! reads the world and acts on it through a [`World`] the engine gives it, so it knows nothing of
//! scenes, physics or scripts.

use std::collections::BTreeMap;
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_graph::VariableType;
use serde_json::{Value, json};

use crate::tree::{
    Data, Expr, Find, HearingSpec, Kind, ListChange, MAX_ITEMS, MAX_TEXT, MapChange, SightSpec, Test, TextTest, Tree, TreeNode, Val, close, start_values,
};

/// What a node gave the last time it ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Running,
    Succeeded,
    Failed,
}

impl Status {
    pub fn word(self) -> &'static str {
        match self {
            Status::Running => "running",
            Status::Succeeded => "succeeded",
            Status::Failed => "failed",
        }
    }
}

/// Where Move To steers the object: the engine moves it there at `speed` each step until told
/// otherwise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steer {
    pub goal: [f32; 3],
    pub speed: f32,
    /// Stop within this distance of the goal (on the ground).
    pub within: f32,
}

/// Where Look At turns the object: to `yaw` degrees about its up axis (0 looking down -Z), at
/// `speed` degrees a second (0: at once).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub yaw: f32,
    pub speed: f32,
}

/// What a tree asks of the world.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Move towards a place each step; `None` stops moving.
    Steer(Option<Steer>),
    /// Turn each step; `None` stops turning.
    Face(Option<Face>),
    /// Play a clip (or go to a state of the object's animation states).
    Animation { state: bool, name: String, fade: f32, looping: bool },
    /// Play a sound file from the object (empty: its Audio Source), heard within `heard`.
    Sound { sound: String, volume: f32, heard: f32 },
    /// Send a script message to the scripts of `to`, heard within `heard`.
    Event { to: StableId, name: String, value: f32, heard: f32 },
    /// Place a prefab; the world answers with the new object.
    Spawn { prefab: String, position: [f32; 3] },
    /// Call a function of the object's scripts.
    Call { function: String },
}

/// A tree value lent to a function the tree calls (Run Function): its name, what it holds now,
/// and its revision, which changes whenever the value does (0: as the tree started), so what
/// was worked out from it can be kept until then.
#[derive(Clone, Copy, Debug)]
pub struct Held<'a> {
    pub name: &'a str,
    pub value: &'a Val,
    pub revision: u64,
}

/// What a script said back while running a function the tree called (Run Function).
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// Keep a value in a tree value: a function's output.
    Set(String, Val),
    /// Change a list tree value.
    List(String, ListChange),
    /// Change a map tree value.
    Map(String, MapChange),
    /// Finish the Run Function waiting for it, with success or failure.
    Finish(bool),
}

/// What the tree sees of the world, and how it acts on it.
pub trait World {
    /// Where an object is, in the world; `None` when it is gone.
    fn position(&self, object: StableId) -> Option<[f32; 3]>;
    /// Which way an object faces: degrees about its up axis, 0 looking down -Z.
    fn yaw(&self, object: StableId) -> Option<f32>;
    /// The nearest object to `me` that matches (never `me`).
    fn find(&mut self, me: StableId, find: &Find) -> Option<StableId>;
    /// The nearest object `me` sees: in range, inside the cone ahead of it, with no wall between.
    fn sight(&mut self, me: StableId, spec: &SightSpec) -> Option<(StableId, [f32; 3])>;
    /// The latest sound or event `me` heard after `since` (seconds of play): who made it and where.
    fn hearing(&mut self, me: StableId, spec: &HearingSpec, since: f64) -> Option<(Option<StableId>, [f32; 3])>;
    /// Does what the tree asks; a spawn answers with the new object. An error fails the task.
    fn act(&mut self, me: StableId, action: Action) -> Result<Option<StableId>, String>;
    /// Calls a function of `me`'s scripts (Run Function), which read the tree's `values` as they
    /// are now; gives what the scripts said back while it ran. By default it asks
    /// [`act`](World::act) for [`Action::Call`] and hears nothing back.
    fn call(&mut self, me: StableId, function: &str, values: &[Held<'_>]) -> Result<Vec<Answer>, String> {
        let _ = values;
        self.act(me, Action::Call { function: function.to_owned() }).map(|_| Vec::new())
    }

    /// Whether the tree must stop at once, in the middle of its tick: the world it ran in went
    /// (another scene took its place). Then no further node runs this tick.
    fn stopped(&self) -> bool {
        false
    }
}

/// Most node runs in one tick, so a tree whose tasks all finish at once cannot hold up the step.
const RUNS_PER_TICK: u32 = 10_000;
/// How near Look At must turn, in degrees, to have faced.
const FACING: f32 = 1.0;

#[derive(Clone, Debug, Default)]
struct NodeState {
    running: bool,
    last: Option<Status>,
    /// The child running (Sequence, Selector), or the one picked (Random and Weighted Choice).
    index: usize,
    /// Runs counted (Repeat, Retry).
    count: u32,
    /// When a Wait ends, a Time Limit runs out or a Cooldown is over.
    until: f64,
    /// Run Once: what its child gave.
    done: Option<Status>,
    /// Parallel: what each child gave this run.
    results: Vec<Option<Status>>,
    /// Condition: whether When held when last looked at.
    held: Option<bool>,
}

type Outputs = Vec<(&'static str, Val)>;

/// A tree value now, and when it last changed (by [`Runner::revision`]).
#[derive(Clone, Debug)]
struct Kept {
    value: Val,
    revision: u64,
}

struct Cx<'w> {
    me: StableId,
    world: &'w mut dyn World,
    now: f64,
    since: f64,
    budget: u32,
}

/// Runs one object's tree.
pub struct Runner {
    tree: Arc<Tree>,
    states: Vec<NodeState>,
    values: BTreeMap<String, Kept>,
    /// The revision the next change of a value gets.
    next_revision: u64,
    rng: u64,
    /// What a script said of the Run Function waiting for it.
    told: Option<bool>,
    last_tick: Option<f64>,
    cache: Vec<Option<Outputs>>,
    /// By data node: whether it reads a tree value, itself or through its inputs, so setting a
    /// value computes it again.
    reads_values: Vec<bool>,
    messages: Vec<String>,
}

impl Runner {
    /// A runner of `tree`; `seed` picks its random choices (the same seed, the same choices).
    pub fn new(tree: Arc<Tree>, seed: u64) -> Self {
        let values = start_values(&tree).into_iter().map(|(name, value)| (name, Kept { value, revision: 0 })).collect();
        let states = vec![NodeState::default(); tree.nodes.len()];
        let reads_values = reads_values(&tree);
        Self { states, values, next_revision: 1, rng: seed | 1, told: None, last_tick: None, cache: Vec::new(), reads_values, messages: Vec::new(), tree }
    }

    pub fn tree(&self) -> &Arc<Tree> {
        &self.tree
    }

    /// Runs the tree once, at `now` seconds of play. A Root whose child finished runs it again on
    /// the next tick.
    pub fn tick(&mut self, me: StableId, world: &mut dyn World, now: f64) {
        self.cache.clear();
        self.cache.resize(self.tree.data.len(), None);
        let since = self.last_tick.unwrap_or(now - 1.0);
        let mut cx = Cx { me, world, now, since, budget: RUNS_PER_TICK };
        if let Some(root) = self.tree.root {
            self.run(root, &mut cx);
        }
        self.last_tick = Some(now);
    }

    /// Stops every running node, as when the object stops running its tree.
    pub fn stop(&mut self, me: StableId, world: &mut dyn World, now: f64) {
        let mut cx = Cx { me, world, now, since: now, budget: RUNS_PER_TICK };
        if let Some(root) = self.tree.root {
            self.halt(root, &mut cx);
        }
    }

    /// A tree value by name (a list or text shared, not copied).
    pub fn value(&self, name: &str) -> Option<Val> {
        self.values.get(name).map(|k| k.value.clone())
    }

    /// A tree value by name, to read in place.
    pub fn value_ref(&self, name: &str) -> Option<&Val> {
        self.values.get(name).map(|k| &k.value)
    }

    /// When the tree value `name` last changed: a number that grows with each change of any of the
    /// runner's values, 0 while it holds what it started at. What was worked out from a value
    /// (the list scripts read) need not be worked out again while it stays the same.
    pub fn revision(&self, name: &str) -> Option<u64> {
        self.values.get(name).map(|k| k.revision)
    }

    /// Sets a tree value, as its declared type holds it; a list's items each so.
    pub fn set_value(&mut self, name: &str, value: Val) -> Result<(), String> {
        let decl = self.tree.value(name).ok_or_else(|| format!("the tree has no value {name}"))?;
        let value = value.fit_shaped(decl.ty, decl.shape).map_err(|why| format!("{name} holds a {}: {why}", decl_label(decl.ty, decl.shape)))?;
        self.forget_reads();
        let revision = self.bump();
        self.values.insert(name.to_owned(), Kept { value, revision });
        Ok(())
    }

    /// Changes the list tree value `name`: an item in, out, or every item out. A list that is
    /// not shared changes in place.
    pub fn change_list(&mut self, name: &str, change: ListChange) -> Result<(), String> {
        let decl = self.tree.value(name).ok_or_else(|| format!("the tree has no value {name}"))?;
        let (ty, shape) = (decl.ty, decl.shape);
        if shape != bayleaf_graph::Shape::List {
            return Err(format!("{name} is a {} value, not a list", ty.label().to_lowercase()));
        }
        let fit = |value: &Val| value.fit(ty).map_err(|why| format!("{name} holds a {}: {why}", decl_label(ty, shape)));
        // What was worked out from the values (a Tree Value's output holding this list) lets go
        // of it first, so the list changes in place.
        self.forget_reads();
        let revision = self.bump();
        let Some(kept) = self.values.get_mut(name) else { return Err(format!("the tree has no value {name}")) };
        let Val::List(items) = &mut kept.value else { return Err(format!("{name} is not a list")) };
        let len = items.len();
        let past = |index: usize| format!("{name} has no item {index} (it holds {len})");
        match change {
            ListChange::Add(_) | ListChange::Insert(..) if len >= MAX_ITEMS => return Err(format!("{name} is full: a list holds at most {MAX_ITEMS} items")),
            ListChange::Add(value) => {
                let value = fit(&value)?;
                Arc::make_mut(items).push(value);
            }
            ListChange::Insert(index, value) => {
                let value = fit(&value)?;
                if index > len {
                    return Err(past(index));
                }
                Arc::make_mut(items).insert(index, value);
            }
            ListChange::Replace(index, value) => {
                let value = fit(&value)?;
                let slot = Arc::make_mut(items).get_mut(index).ok_or_else(|| past(index))?;
                *slot = value;
            }
            ListChange::Remove(index) => {
                if index >= len {
                    return Err(past(index));
                }
                Arc::make_mut(items).remove(index);
            }
            ListChange::Clear => {
                if len > 0 {
                    *items = Arc::new(Vec::new());
                }
            }
        }
        kept.revision = revision;
        Ok(())
    }

    /// Changes the map tree value `name`: a key's value set or taken out, or every key out. A map
    /// that is not shared changes in place.
    pub fn change_map(&mut self, name: &str, change: MapChange) -> Result<(), String> {
        let decl = self.tree.value(name).ok_or_else(|| format!("the tree has no value {name}"))?;
        let (ty, shape) = (decl.ty, decl.shape);
        if shape != bayleaf_graph::Shape::Map {
            return Err(format!("{name} is a {} value, not a map", decl_label(ty, shape)));
        }
        let fit = |value: &Val| value.fit(ty).map_err(|why| format!("{name} holds a {}: {why}", decl_label(ty, shape)));
        if let MapChange::Set(key, _) = &change
            && key.len() > MAX_TEXT
        {
            return Err(format!("a key of {name} is at most {MAX_TEXT} bytes"));
        }
        self.forget_reads();
        let revision = self.bump();
        let Some(kept) = self.values.get_mut(name) else { return Err(format!("the tree has no value {name}")) };
        let Val::Map(entries) = &mut kept.value else { return Err(format!("{name} is not a map")) };
        match change {
            MapChange::Set(key, value) => {
                let value = fit(&value)?;
                if entries.len() >= MAX_ITEMS && !entries.contains_key(&key) {
                    return Err(format!("{name} is full: a map holds at most {MAX_ITEMS} keys"));
                }
                Arc::make_mut(entries).insert(key, value);
            }
            MapChange::Remove(key) => {
                if !entries.contains_key(&key) {
                    return Err(format!("{name} has no key {key}"));
                }
                Arc::make_mut(entries).remove(&key);
            }
            MapChange::Clear => {
                if !entries.is_empty() {
                    *entries = Arc::new(BTreeMap::new());
                }
            }
        }
        kept.revision = revision;
        Ok(())
    }

    /// What was worked out from the values this tick is worked out again when next read.
    fn forget_reads(&mut self) {
        for (slot, reads) in self.cache.iter_mut().zip(&self.reads_values) {
            if *reads {
                *slot = None;
            }
        }
    }

    fn bump(&mut self) -> u64 {
        let revision = self.next_revision;
        self.next_revision = self.next_revision.saturating_add(1);
        revision
    }

    /// A script finished the Run Function waiting for it, with success or failure.
    pub fn finish_task(&mut self, succeeded: bool) {
        self.told = Some(succeeded);
    }

    /// Why tasks failed since this was last asked (a prefab that cannot be placed), for the console.
    pub fn take_messages(&mut self) -> Vec<String> {
        std::mem::take(&mut self.messages)
    }

    /// The nodes running now and what each gave the last time it ran, by graph node id, the tree
    /// values and their types: `{nodes: [{node, result, running}], values: {name: value}, types:
    /// {name: "number" | "list:text" | ...}}`.
    pub fn report(&self) -> Value {
        let mut nodes: Vec<Value> = self
            .tree
            .nodes
            .iter()
            .zip(&self.states)
            .filter(|(_, s)| s.last.is_some())
            .map(|(n, s)| json!({ "node": n.id, "result": s.last.map(Status::word), "running": s.running }))
            .collect();
        if let (Some(id), Some(root)) = (self.tree.root_id, self.tree.root) {
            let child = self.states.get(root);
            let running = child.is_some_and(|s| s.running);
            if let Some(last) = child.and_then(|s| s.last) {
                nodes.push(json!({ "node": id, "result": last.word(), "running": running }));
            }
        }
        nodes.sort_by_key(|n| n["node"].as_u64());
        let values: serde_json::Map<String, Value> = self.values.iter().map(|(k, v)| (k.clone(), v.value.to_json())).collect();
        let types: serde_json::Map<String, Value> = self.tree.values.iter().map(|d| (d.name.clone(), Value::from(d.code()))).collect();
        json!({ "nodes": nodes, "values": values, "types": types })
    }

    /// What graph node `id` gave the last time it ran, and whether it runs now.
    pub fn status_of(&self, id: u32) -> Option<(Status, bool)> {
        let at = self.tree.nodes.iter().position(|n| n.id == id)?;
        let state = self.states.get(at)?;
        state.last.map(|s| (s, state.running))
    }

    fn random(&mut self) -> f64 {
        // xorshift64*
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn run(&mut self, i: usize, cx: &mut Cx<'_>) -> Status {
        if cx.budget == 0 || cx.world.stopped() {
            cx.budget = 0;
            return Status::Running;
        }
        cx.budget -= 1;
        let entering = !self.states.get(i).is_some_and(|s| s.running);
        if entering {
            self.enter(i, cx);
        }
        let status = self.step(i, cx, entering);
        if let Some(state) = self.states.get_mut(i) {
            state.running = status == Status::Running;
            state.last = Some(status);
        }
        status
    }

    /// Stops node `i` and every node running under it.
    fn halt(&mut self, i: usize, cx: &mut Cx<'_>) {
        if !self.states.get(i).is_some_and(|s| s.running) {
            return;
        }
        let tree = Arc::clone(&self.tree);
        let Some(node) = tree.nodes.get(i) else { return };
        for child in &node.children {
            self.halt(*child, cx);
        }
        match node.kind {
            Kind::MoveTo { .. } => self.act(cx, Action::Steer(None)),
            Kind::LookAt { .. } => self.act(cx, Action::Face(None)),
            _ => {}
        }
        if let Some(state) = self.states.get_mut(i) {
            state.running = false;
            state.last = Some(Status::Failed);
        }
    }

    fn act(&mut self, cx: &mut Cx<'_>, action: Action) {
        if let Err(error) = cx.world.act(cx.me, action) {
            self.messages.push(error);
        }
    }

    fn enter(&mut self, i: usize, cx: &mut Cx<'_>) {
        let tree = Arc::clone(&self.tree);
        let Some(node) = tree.nodes.get(i) else { return };
        let count = node.children.len();
        let pick = match &node.kind {
            Kind::Random => Some((self.random() * count as f64) as usize),
            Kind::Weighted(weights) => {
                let total: f64 = weights.iter().map(|w| f64::from(*w)).sum();
                let mut at = self.random() * total;
                let mut pick = count.saturating_sub(1);
                for (index, weight) in weights.iter().enumerate() {
                    if at < f64::from(*weight) {
                        pick = index;
                        break;
                    }
                    at -= f64::from(*weight);
                }
                Some(pick)
            }
            _ => None,
        };
        let extra = match &node.kind {
            Kind::Wait { seconds, random } => {
                let (seconds, random) = (self.eval(seconds, cx).number().max(0.0), self.eval(random, cx).number().max(0.0));
                Some(seconds + random * self.random())
            }
            Kind::TimeLimit(seconds) => Some(self.eval(seconds, cx).number().max(0.0)),
            _ => None,
        };
        let Some(state) = self.states.get_mut(i) else { return };
        state.index = pick.unwrap_or(0).min(count.saturating_sub(1));
        state.count = 0;
        state.results = vec![None; count];
        if let Some(extra) = extra {
            state.until = cx.now + extra;
        }
    }

    fn state(&mut self, i: usize) -> &mut NodeState {
        if self.states.len() <= i {
            self.states.resize(i + 1, NodeState::default());
        }
        &mut self.states[i]
    }

    fn step(&mut self, i: usize, cx: &mut Cx<'_>, entering: bool) -> Status {
        let tree = Arc::clone(&self.tree);
        let Some(node) = tree.nodes.get(i) else { return Status::Failed };
        if node.kind.is_task() {
            self.step_task(i, &node.kind, cx, entering)
        } else if matches!(node.kind, Kind::Sequence | Kind::Selector | Kind::Parallel { .. } | Kind::Random | Kind::Weighted(_)) {
            self.step_flow(i, node, cx, entering)
        } else {
            self.step_decorator(i, node, cx, entering)
        }
    }

    fn step_flow(&mut self, i: usize, node: &TreeNode, cx: &mut Cx<'_>, entering: bool) -> Status {
        let children = &node.children;
        match &node.kind {
            Kind::Sequence | Kind::Selector => {
                let selector = node.kind == Kind::Selector;
                if selector && !entering {
                    self.stop_lower(i, children, cx);
                }
                loop {
                    let index = self.state(i).index;
                    let Some(child) = children.get(index).copied() else { return Status::Failed };
                    match self.run(child, cx) {
                        Status::Running => return Status::Running,
                        // A Sequence goes on while children succeed, a Selector while they fail.
                        status if (status == Status::Succeeded) != selector => {
                            if index + 1 >= children.len() {
                                self.state(i).index = 0;
                                return status;
                            }
                            self.state(i).index = index + 1;
                        }
                        status => {
                            self.state(i).index = 0;
                            return status;
                        }
                    }
                }
            }
            Kind::Parallel { all } => {
                for (k, child) in children.iter().enumerate() {
                    if self.state(i).results.get(k).copied().flatten().is_none() {
                        let status = self.run(*child, cx);
                        if status != Status::Running
                            && let Some(slot) = self.state(i).results.get_mut(k)
                        {
                            *slot = Some(status);
                        }
                    }
                }
                let results = &self.state(i).results;
                let succeeded = results.iter().filter(|r| **r == Some(Status::Succeeded)).count();
                let failed = results.iter().filter(|r| **r == Some(Status::Failed)).count();
                let n = children.len();
                let outcome = if *all {
                    if failed > 0 {
                        Some(Status::Failed)
                    } else if succeeded == n {
                        Some(Status::Succeeded)
                    } else {
                        None
                    }
                } else if succeeded > 0 {
                    Some(Status::Succeeded)
                } else if failed == n {
                    Some(Status::Failed)
                } else {
                    None
                };
                match outcome {
                    Some(status) => {
                        for child in children {
                            self.halt(*child, cx);
                        }
                        status
                    }
                    None => Status::Running,
                }
            }
            Kind::Random | Kind::Weighted(_) => {
                let index = self.state(i).index;
                children.get(index).map_or(Status::Failed, |c| self.run(*c, cx))
            }
            _ => Status::Failed,
        }
    }

    fn step_decorator(&mut self, i: usize, node: &TreeNode, cx: &mut Cx<'_>, entering: bool) -> Status {
        let first = node.children.first().copied();
        match &node.kind {
            Kind::Invert => match first.map(|c| self.run(c, cx)) {
                Some(Status::Succeeded) => Status::Failed,
                Some(Status::Failed) | None => Status::Succeeded,
                Some(Status::Running) => Status::Running,
            },
            Kind::Repeat(times) => match first.map_or(Status::Failed, |c| self.run(c, cx)) {
                Status::Succeeded => {
                    let state = self.state(i);
                    state.count = state.count.saturating_add(1);
                    if *times > 0 && state.count >= *times { Status::Succeeded } else { Status::Running }
                }
                other => other,
            },
            Kind::Retry(tries) => match first.map_or(Status::Failed, |c| self.run(c, cx)) {
                Status::Failed => {
                    let state = self.state(i);
                    state.count = state.count.saturating_add(1);
                    if state.count >= *tries { Status::Failed } else { Status::Running }
                }
                other => other,
            },
            Kind::Cooldown(seconds) => {
                if entering && cx.now < self.state(i).until {
                    return Status::Failed;
                }
                let status = first.map_or(Status::Failed, |c| self.run(c, cx));
                if status != Status::Running {
                    let wait = self.eval(seconds, cx).number().max(0.0);
                    self.state(i).until = cx.now + wait;
                }
                status
            }
            Kind::TimeLimit(_) => {
                if cx.now >= self.state(i).until {
                    if let Some(child) = first {
                        self.halt(child, cx);
                    }
                    return Status::Failed;
                }
                first.map_or(Status::Failed, |c| self.run(c, cx))
            }
            Kind::RunOnce => {
                if let Some(done) = self.state(i).done {
                    return done;
                }
                let status = first.map_or(Status::Failed, |c| self.run(c, cx));
                if status != Status::Running {
                    self.state(i).done = Some(status);
                }
                status
            }
            Kind::Condition { when, stops } => {
                let holds = self.eval(when, cx).truth();
                self.state(i).held = Some(holds);
                if !holds && (entering || stops.this_branch) {
                    if let Some(child) = first {
                        self.halt(child, cx);
                    }
                    return Status::Failed;
                }
                first.map_or(Status::Failed, |c| self.run(c, cx))
            }
            _ => Status::Failed,
        }
    }

    fn step_task(&mut self, i: usize, kind: &Kind, cx: &mut Cx<'_>, entering: bool) -> Status {
        match kind {
            Kind::Wait { .. } => {
                if cx.now >= self.state(i).until {
                    Status::Succeeded
                } else {
                    Status::Running
                }
            }
            Kind::MoveTo { target, position, speed, within } => {
                let Some(goal) = self.place(target, position, cx) else {
                    self.act(cx, Action::Steer(None));
                    return Status::Failed;
                };
                let Some(at) = cx.world.position(cx.me) else { return Status::Failed };
                let within = self.eval(within, cx).number().max(0.0) as f32;
                let ground = ((goal[0] - at[0]).powi(2) + (goal[2] - at[2]).powi(2)).sqrt();
                if ground <= within {
                    self.act(cx, Action::Steer(None));
                    return Status::Succeeded;
                }
                let speed = self.eval(speed, cx).number().max(0.0) as f32;
                self.act(cx, Action::Steer(Some(Steer { goal, speed, within })));
                Status::Running
            }
            Kind::LookAt { target, position, turn_speed } => {
                let Some(goal) = self.place(target, position, cx) else {
                    self.act(cx, Action::Face(None));
                    return Status::Failed;
                };
                let (Some(at), Some(yaw)) = (cx.world.position(cx.me), cx.world.yaw(cx.me)) else { return Status::Failed };
                let (dx, dz) = (goal[0] - at[0], goal[2] - at[2]);
                if dx.hypot(dz) < 1e-4 {
                    return Status::Succeeded;
                }
                let want = (-dx).atan2(-dz).to_degrees();
                if turn_between(yaw, want).abs() <= FACING {
                    self.act(cx, Action::Face(None));
                    return Status::Succeeded;
                }
                let speed = self.eval(turn_speed, cx).number().max(0.0) as f32;
                self.act(cx, Action::Face(Some(Face { yaw: want, speed })));
                if speed == 0.0 { Status::Succeeded } else { Status::Running }
            }
            Kind::PlayAnimation { state, name, fade, looping } => {
                self.task(cx, Action::Animation { state: *state, name: name.clone(), fade: *fade, looping: *looping })
            }
            Kind::PlaySound { sound, from, volume, heard } => {
                let volume = self.eval(volume, cx).number().clamp(0.0, 10.0) as f32;
                let sound = match from {
                    Expr::Unset => sound.clone(),
                    other => self.eval(other, cx).text().to_owned(),
                };
                self.task(cx, Action::Sound { sound, volume, heard: *heard })
            }
            Kind::SetValue { name, value } => {
                let value = self.eval(value, cx);
                let done = self.set_value(name, value);
                self.done(done)
            }
            Kind::ListAdd { name, value } => {
                let value = self.eval(value, cx);
                let done = self.change_list(name, ListChange::Add(value));
                self.done(done)
            }
            Kind::ListRemove { name, index } => {
                let index = self.eval(index, cx).number();
                let len = self.values.get(name).map_or(0, |k| if let Val::List(items) = &k.value { items.len() } else { 0 });
                // Past the end (or before the start) it fails, as a normal outcome: nothing to say.
                if !(index >= 0.0 && index < len as f64) {
                    return Status::Failed;
                }
                let done = self.change_list(name, ListChange::Remove(index as usize));
                self.done(done)
            }
            Kind::ListRemoveValue { name, value } => {
                let value = self.eval(value, cx);
                match self.find_in(name, &value) {
                    Some(index) => {
                        let done = self.change_list(name, ListChange::Remove(index));
                        self.done(done)
                    }
                    None => Status::Failed,
                }
            }
            Kind::ListClear(name) => {
                let done = self.change_list(name, ListChange::Clear);
                self.done(done)
            }
            Kind::MapSet { name, key, value } => {
                let key = self.eval(key, cx).text().to_owned();
                let value = self.eval(value, cx);
                let done = self.change_map(name, MapChange::Set(key, value));
                self.done(done)
            }
            Kind::MapRemove { name, key } => {
                let key = self.eval(key, cx).text().to_owned();
                let held = matches!(self.values.get(name).map(|k| &k.value), Some(Val::Map(entries)) if entries.contains_key(&key));
                // A key the map does not hold fails, as a normal outcome: nothing to say.
                if !held {
                    return Status::Failed;
                }
                let done = self.change_map(name, MapChange::Remove(key));
                self.done(done)
            }
            Kind::MapClear(name) => {
                let done = self.change_map(name, MapChange::Clear);
                self.done(done)
            }
            Kind::SendEvent { event, to, value, heard } => {
                let to = match to {
                    Expr::Unset => Some(cx.me),
                    other => self.eval(other, cx).object(),
                };
                let Some(to) = to else { return Status::Failed };
                let value = self.eval(value, cx).number() as f32;
                self.task(cx, Action::Event { to, name: event.clone(), value, heard: *heard })
            }
            Kind::Spawn { prefab, from, position, keep } => {
                let position = match position {
                    Expr::Unset => cx.world.position(cx.me).unwrap_or([0.0; 3]),
                    other => self.eval(other, cx).vector(),
                };
                let prefab = match from {
                    Expr::Unset => prefab.clone(),
                    other => self.eval(other, cx).text().to_owned(),
                };
                if prefab.is_empty() {
                    self.messages.push("Spawn has no prefab: its Prefab Value is empty".to_owned());
                    return Status::Failed;
                }
                match cx.world.act(cx.me, Action::Spawn { prefab, position }) {
                    Ok(made) => {
                        if let Some(keep) = keep {
                            let _ = self.set_value(keep, Val::Object(made));
                        }
                        Status::Succeeded
                    }
                    Err(error) => {
                        self.messages.push(error);
                        Status::Failed
                    }
                }
            }
            Kind::RunFunction { function, wait } => {
                if entering {
                    self.told = None;
                    // Lent, not copied: the answers then change the values in place.
                    let values: Vec<Held<'_>> = self.values.iter().map(|(k, v)| Held { name: k, value: &v.value, revision: v.revision }).collect();
                    let called = cx.world.call(cx.me, function, &values);
                    drop(values);
                    match called {
                        Ok(answers) => {
                            for answer in answers {
                                match answer {
                                    Answer::Set(name, value) => {
                                        if let Err(error) = self.set_value(&name, value) {
                                            self.messages.push(error);
                                        }
                                    }
                                    Answer::List(name, change) => {
                                        if let Err(error) = self.change_list(&name, change) {
                                            self.messages.push(error);
                                        }
                                    }
                                    Answer::Map(name, change) => {
                                        if let Err(error) = self.change_map(&name, change) {
                                            self.messages.push(error);
                                        }
                                    }
                                    Answer::Finish(succeeded) => self.told = Some(succeeded),
                                }
                            }
                        }
                        Err(error) => {
                            self.messages.push(error);
                            return Status::Failed;
                        }
                    }
                    if !wait {
                        return Status::Succeeded;
                    }
                }
                match self.told.take() {
                    Some(true) => Status::Succeeded,
                    Some(false) => Status::Failed,
                    None => Status::Running,
                }
            }
            _ => Status::Failed,
        }
    }

    /// A task that changed a value: it succeeds, or fails saying why.
    fn done(&mut self, done: Result<(), String>) -> Status {
        match done {
            Ok(()) => Status::Succeeded,
            Err(error) => {
                self.messages.push(error);
                Status::Failed
            }
        }
    }

    /// Where the list value `name` first holds `value` (as its items' type holds it).
    fn find_in(&self, name: &str, value: &Val) -> Option<usize> {
        let ty = self.tree.value(name)?.ty;
        let Val::List(items) = &self.values.get(name)?.value else { return None };
        let value = value.fit(ty).ok()?;
        items.iter().position(|item| item.same(&value))
    }

    /// A task that acts once and succeeds, or fails when the world refuses.
    fn task(&mut self, cx: &mut Cx<'_>, action: Action) -> Status {
        match cx.world.act(cx.me, action) {
            Ok(_) => Status::Succeeded,
            Err(error) => {
                self.messages.push(error);
                Status::Failed
            }
        }
    }

    /// Under a Selector running child `index`: an earlier child that is a Condition stopping lower
    /// branches, whose When turned true since it was last looked at, stops the running child and
    /// runs next.
    fn stop_lower(&mut self, i: usize, children: &[usize], cx: &mut Cx<'_>) {
        let index = self.state(i).index;
        let tree = Arc::clone(&self.tree);
        for (j, child) in children.iter().enumerate().take(index) {
            let Some(Kind::Condition { when, stops }) = tree.nodes.get(*child).map(|n| &n.kind) else { continue };
            if !stops.lower {
                continue;
            }
            let holds = self.eval(when, cx).truth();
            let held = self.state(*child).held.replace(holds);
            if holds && held != Some(true) {
                if let Some(running) = children.get(index) {
                    self.halt(*running, cx);
                }
                self.state(i).index = j;
                return;
            }
        }
    }

    /// Where a task goes: its Target's place when linked (`None` when that object is gone), else
    /// its Position.
    fn place(&mut self, target: &Expr, position: &Expr, cx: &mut Cx<'_>) -> Option<[f32; 3]> {
        match target {
            Expr::Unset => Some(self.eval(position, cx).vector()),
            other => {
                let object = self.eval(other, cx).object()?;
                cx.world.position(object)
            }
        }
    }

    fn eval(&mut self, expr: &Expr, cx: &mut Cx<'_>) -> Val {
        match expr {
            Expr::Const(v) => v.clone(),
            Expr::Unset => Val::Number(0.0),
            Expr::Out { node, pin } => {
                let outputs = self.outputs(*node, cx);
                outputs.into_iter().find(|(name, _)| name == pin).map_or(Val::Number(0.0), |(_, v)| v)
            }
        }
    }

    fn outputs(&mut self, index: usize, cx: &mut Cx<'_>) -> Outputs {
        if let Some(Some(cached)) = self.cache.get(index) {
            return cached.clone();
        }
        let tree = Arc::clone(&self.tree);
        let Some(node) = tree.data.get(index) else { return Vec::new() };
        let outputs = match &node.data {
            Data::Value(name) => {
                let value = self.values.get(name).map_or(Val::Number(0.0), |k| k.value.clone());
                let found = Val::Bool(value.object().is_some());
                vec![("value", value), ("found", found)]
            }
            Data::ListItem { name, index } => {
                let index = self.eval(index, cx).number();
                let item = self.tree.value(name).map_or(Val::Number(0.0), |d| Val::zero(d.ty));
                let found = match self.values.get(name).map(|k| &k.value) {
                    Some(Val::List(items)) if index >= 0.0 && index < items.len() as f64 => items.get(index as usize).cloned(),
                    _ => None,
                };
                let at = Val::Bool(found.is_some());
                vec![("value", found.unwrap_or(item)), ("found", at)]
            }
            Data::ListLength(name) => {
                let len = match self.values.get(name).map(|k| &k.value) {
                    Some(Val::List(items)) => items.len(),
                    _ => 0,
                };
                vec![("length", Val::Whole(i32::try_from(len).unwrap_or(i32::MAX)))]
            }
            Data::ListContains { name, value } => {
                let value = self.eval(value, cx);
                let at = self.find_in(name, &value);
                vec![("result", Val::Bool(at.is_some())), ("index", Val::Whole(at.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1)))]
            }
            Data::MapValue { name, key } => {
                let key = self.eval(key, cx);
                let empty = self.tree.value(name).map_or(Val::Number(0.0), |d| Val::zero(d.ty));
                let found = match self.values.get(name).map(|k| &k.value) {
                    Some(Val::Map(entries)) => entries.get(key.text()).cloned(),
                    _ => None,
                };
                let held = Val::Bool(found.is_some());
                vec![("value", found.unwrap_or(empty)), ("found", held)]
            }
            Data::MapCount(name) => {
                let count = match self.values.get(name).map(|k| &k.value) {
                    Some(Val::Map(entries)) => entries.len(),
                    _ => 0,
                };
                vec![("count", Val::Whole(i32::try_from(count).unwrap_or(i32::MAX)))]
            }
            Data::MapKeys(name) => {
                let keys = match self.values.get(name).map(|k| &k.value) {
                    Some(Val::Map(entries)) => entries.keys().map(|k| Val::Text(k.as_str().into())).collect(),
                    _ => Vec::new(),
                };
                vec![("keys", Val::List(Arc::new(keys)))]
            }
            Data::CompareText { a, test, b, fold } => {
                let (a, b) = (self.eval(a, cx), self.eval(b, cx));
                let (a, b) = if *fold { (a.text().to_lowercase(), b.text().to_lowercase()) } else { (a.text().to_owned(), b.text().to_owned()) };
                let result = match test {
                    TextTest::Same => a == b,
                    TextTest::NotSame => a != b,
                    TextTest::Contains => a.contains(&b),
                    TextTest::StartsWith => a.starts_with(&b),
                    TextTest::EndsWith => a.ends_with(&b),
                };
                vec![("result", Val::Bool(result))]
            }
            Data::ThisObject => {
                let at = cx.world.position(cx.me).unwrap_or([0.0; 3]);
                vec![("object", Val::Object(Some(cx.me))), ("position", Val::Vector(at))]
            }
            Data::Find(find) => {
                let found = cx.world.find(cx.me, find);
                vec![("object", Val::Object(found)), ("found", Val::Bool(found.is_some()))]
            }
            Data::PositionOf(object) => {
                let at = self.eval(object, cx).object().and_then(|o| cx.world.position(o));
                vec![("position", Val::Vector(at.unwrap_or([0.0; 3]))), ("found", Val::Bool(at.is_some()))]
            }
            Data::Distance(a, b) => {
                let (a, b) = (self.eval(a, cx).vector(), self.eval(b, cx).vector());
                let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
                vec![("distance", Val::Number(f64::from(d)))]
            }
            Data::Compare(a, test, b) => {
                let (a, b) = (self.eval(a, cx).number(), self.eval(b, cx).number());
                let close = close(a, b);
                let result = match test {
                    Test::Greater => a > b,
                    Test::Less => a < b,
                    Test::AtLeast => a >= b || close,
                    Test::AtMost => a <= b || close,
                    Test::Equal => close,
                    Test::NotEqual => !close,
                };
                vec![("result", Val::Bool(result))]
            }
            Data::And(a, b) => {
                let result = self.eval(a, cx).truth() && self.eval(b, cx).truth();
                vec![("result", Val::Bool(result))]
            }
            Data::Or(a, b) => {
                let result = self.eval(a, cx).truth() || self.eval(b, cx).truth();
                vec![("result", Val::Bool(result))]
            }
            Data::Not(a) => vec![("result", Val::Bool(!self.eval(a, cx).truth()))],
            Data::Sight { spec, keep_object, keep_place } => {
                let seen = cx.world.sight(cx.me, spec);
                self.sensed(seen.map(|(o, at)| (Some(o), at)), keep_object, keep_place)
            }
            Data::Hearing { spec, keep_object, keep_place } => {
                let heard = cx.world.hearing(cx.me, spec, cx.since);
                self.sensed(heard, keep_object, keep_place)
            }
        };
        if let Some(slot) = self.cache.get_mut(index) {
            *slot = Some(outputs.clone());
        }
        outputs
    }

    /// A sense's outputs; what it found goes into the values it keeps them in.
    fn sensed(&mut self, found: Option<(Option<StableId>, [f32; 3])>, keep_object: &Option<String>, keep_place: &Option<String>) -> Outputs {
        if let Some((object, at)) = found {
            if let (Some(name), Some(object)) = (keep_object, object) {
                let _ = self.set_value(name, Val::Object(Some(object)));
            }
            if let Some(name) = keep_place {
                let _ = self.set_value(name, Val::Vector(at));
            }
        }
        let (object, at) = found.unwrap_or((None, [0.0; 3]));
        vec![("found", Val::Bool(found.is_some())), ("object", Val::Object(object)), ("at", Val::Vector(at))]
    }
}

/// By data node of `tree`: whether it reads a tree value, itself or through its inputs.
fn reads_values(tree: &Tree) -> Vec<bool> {
    let inputs = |data: &Data| -> Vec<usize> {
        let exprs: Vec<&Expr> = match data {
            Data::PositionOf(a) | Data::Not(a) | Data::ListItem { index: a, .. } | Data::ListContains { value: a, .. } | Data::MapValue { key: a, .. } => {
                vec![a]
            }
            Data::Distance(a, b) | Data::Compare(a, _, b) | Data::And(a, b) | Data::Or(a, b) | Data::CompareText { a, b, .. } => vec![a, b],
            Data::Value(_)
            | Data::ListLength(_)
            | Data::MapCount(_)
            | Data::MapKeys(_)
            | Data::ThisObject
            | Data::Find(_)
            | Data::Sight { .. }
            | Data::Hearing { .. } => Vec::new(),
        };
        exprs.into_iter().filter_map(|e| if let Expr::Out { node, .. } = e { Some(*node) } else { None }).collect()
    };
    let mut reads: Vec<bool> = tree
        .data
        .iter()
        .map(|d| {
            matches!(
                d.data,
                Data::Value(_)
                    | Data::ListItem { .. }
                    | Data::ListLength(_)
                    | Data::ListContains { .. }
                    | Data::MapValue { .. }
                    | Data::MapCount(_)
                    | Data::MapKeys(_)
            )
        })
        .collect();
    // Spreads to the nodes that read them until nothing changes; each pass marks one more level.
    for _ in 0..tree.data.len() {
        let mut changed = false;
        for (i, node) in tree.data.iter().enumerate() {
            if reads.get(i) == Some(&false) && inputs(&node.data).into_iter().any(|j| reads.get(j) == Some(&true)) {
                if let Some(slot) = reads.get_mut(i) {
                    *slot = true;
                }
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    reads
}

/// A type and shape as messages name it: `number`, `list of text`, `map from text to number`.
fn decl_label(ty: VariableType, shape: bayleaf_graph::Shape) -> String {
    crate::tree::shaped_label((ty, shape))
}

/// The shortest turn from `from` to `to`, in degrees (-180 to 180).
pub fn turn_between(from: f32, to: f32) -> f32 {
    (to - from + 540.0).rem_euclid(360.0) - 180.0
}
