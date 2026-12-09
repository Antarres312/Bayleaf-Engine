//! A [`Runner`] runs a compiled [`Tree`] for one object: each [`tick`](Runner::tick) walks down
//! from the Root to the nodes running, as the public descriptions of behaviour trees put it. It
//! reads the world and acts on it through a [`World`] the engine gives it, so it knows nothing of
//! scenes, physics or scripts.

use std::collections::BTreeMap;
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_graph::VariableType;
use serde_json::{Value, json};

use crate::tree::{Data, Expr, Find, HearingSpec, Kind, SightSpec, Test, Tree, TreeNode, Val, start_values};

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

/// What a script said back while running a function the tree called (Run Function).
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// Keep a value in a tree value: a function's output.
    Set(String, Val),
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
    fn call(&mut self, me: StableId, function: &str, values: &[(String, Val)]) -> Result<Vec<Answer>, String> {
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
    values: BTreeMap<String, Val>,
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
        let values = start_values(&tree);
        let states = vec![NodeState::default(); tree.nodes.len()];
        let reads_values = reads_values(&tree);
        Self { states, values, rng: seed | 1, told: None, last_tick: None, cache: Vec::new(), reads_values, messages: Vec::new(), tree }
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

    /// A tree value by name.
    pub fn value(&self, name: &str) -> Option<Val> {
        self.values.get(name).copied()
    }

    /// Sets a tree value, as its declared type holds it.
    pub fn set_value(&mut self, name: &str, value: Val) -> Result<(), String> {
        let ty = self.tree.value(name).map(|v| v.ty).ok_or_else(|| format!("the tree has no value {name}"))?;
        if ty == VariableType::Object && !matches!(value, Val::Object(_)) {
            return Err(format!("{name} holds an object"));
        }
        if ty != VariableType::Object && matches!(value, Val::Object(_)) {
            return Err(format!("{name} holds a {}, not an object", ty.label().to_lowercase()));
        }
        self.values.insert(name.to_owned(), value.as_type(ty));
        // What was worked out from the values this tick is worked out again when next read.
        for (slot, reads) in self.cache.iter_mut().zip(&self.reads_values) {
            if *reads {
                *slot = None;
            }
        }
        Ok(())
    }

    /// A script finished the Run Function waiting for it, with success or failure.
    pub fn finish_task(&mut self, succeeded: bool) {
        self.told = Some(succeeded);
    }

    /// Why tasks failed since this was last asked (a prefab that cannot be placed), for the console.
    pub fn take_messages(&mut self) -> Vec<String> {
        std::mem::take(&mut self.messages)
    }

    /// The nodes running now and what each gave the last time it ran, by graph node id, and the
    /// tree values: `{nodes: [{node, result, running}], values: {name: value}}`.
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
        let values: serde_json::Map<String, Value> = self.values.iter().map(|(k, v)| (k.clone(), v.to_json())).collect();
        json!({ "nodes": nodes, "values": values })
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
            Kind::PlaySound { sound, volume, heard } => {
                let volume = self.eval(volume, cx).number().clamp(0.0, 10.0) as f32;
                self.task(cx, Action::Sound { sound: sound.clone(), volume, heard: *heard })
            }
            Kind::SetValue { name, value } => {
                let value = self.eval(value, cx);
                match self.set_value(name, value) {
                    Ok(()) => Status::Succeeded,
                    Err(error) => {
                        self.messages.push(error);
                        Status::Failed
                    }
                }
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
            Kind::Spawn { prefab, position, keep } => {
                let position = match position {
                    Expr::Unset => cx.world.position(cx.me).unwrap_or([0.0; 3]),
                    other => self.eval(other, cx).vector(),
                };
                match cx.world.act(cx.me, Action::Spawn { prefab: prefab.clone(), position }) {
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
                    let values: Vec<(String, Val)> = self.values.iter().map(|(k, v)| (k.clone(), *v)).collect();
                    match cx.world.call(cx.me, function, &values) {
                        Ok(answers) => {
                            for answer in answers {
                                match answer {
                                    Answer::Set(name, value) => {
                                        if let Err(error) = self.set_value(&name, value) {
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
            Expr::Const(v) => *v,
            Expr::Unset => Val::Number(0.0),
            Expr::Out { node, pin } => {
                let outputs = self.outputs(*node, cx);
                outputs.iter().find(|(name, _)| name == pin).map_or(Val::Number(0.0), |(_, v)| *v)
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
                let value = self.values.get(name).copied().unwrap_or(Val::Number(0.0));
                vec![("value", value), ("found", Val::Bool(value.object().is_some()))]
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
                let close = (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0);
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
            Data::PositionOf(a) | Data::Not(a) => vec![a],
            Data::Distance(a, b) | Data::Compare(a, _, b) | Data::And(a, b) | Data::Or(a, b) => vec![a, b],
            Data::Value(_) | Data::ThisObject | Data::Find(_) | Data::Sight { .. } | Data::Hearing { .. } => Vec::new(),
        };
        exprs.into_iter().filter_map(|e| if let Expr::Out { node, .. } = e { Some(*node) } else { None }).collect()
    };
    let mut reads: Vec<bool> = tree.data.iter().map(|d| matches!(d.data, Data::Value(_))).collect();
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

/// The shortest turn from `from` to `to`, in degrees (-180 to 180).
pub fn turn_between(from: f32, to: f32) -> f32 {
    (to - from + 540.0).rem_euclid(360.0) - 180.0
}
