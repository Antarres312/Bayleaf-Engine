use std::collections::HashMap;
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_graph::{Graph, Link, PinRef, VariableType};
use serde_json::{Value, json};

use crate::catalog::item_value;
use crate::{Action, Answer, CATALOG, Find, HearingSpec, Runner, SightSpec, Status, Steer, Tree, Val, World, compile};

const ME: StableId = StableId::from_u128(1);
const OTHER: StableId = StableId::from_u128(2);

/// A world of a few objects on the ground. It moves the tree's object as the engine would: towards
/// its steering goal at its speed, each step.
#[derive(Default)]
struct Fake {
    at: HashMap<StableId, [f32; 3]>,
    yaw: f32,
    tags: HashMap<StableId, String>,
    seen: Option<(StableId, [f32; 3])>,
    heard: Option<(Option<StableId>, [f32; 3])>,
    steer: Option<Steer>,
    acts: Vec<Action>,
    spawned: u128,
    /// The scripts answer a call by keeping twice the tree's `hits` in `result`, and finishing.
    doubles: bool,
}

impl World for Fake {
    fn position(&self, object: StableId) -> Option<[f32; 3]> {
        self.at.get(&object).copied()
    }

    fn yaw(&self, _: StableId) -> Option<f32> {
        Some(self.yaw)
    }

    fn find(&mut self, me: StableId, find: &Find) -> Option<StableId> {
        let Find::Tag(tag) = find else { return None };
        self.tags.iter().find(|(id, t)| **id != me && *t == tag).map(|(id, _)| *id)
    }

    fn sight(&mut self, _: StableId, _: &SightSpec) -> Option<(StableId, [f32; 3])> {
        self.seen
    }

    fn hearing(&mut self, _: StableId, _: &HearingSpec, _: f64) -> Option<(Option<StableId>, [f32; 3])> {
        self.heard
    }

    fn act(&mut self, _: StableId, action: Action) -> Result<Option<StableId>, String> {
        let made = match &action {
            Action::Steer(steer) => {
                self.steer = *steer;
                None
            }
            Action::Face(Some(face)) if face.speed == 0.0 => {
                self.yaw = face.yaw;
                None
            }
            Action::Spawn { prefab, position } => {
                if prefab.contains("missing") {
                    return Err(format!("there is no {prefab}"));
                }
                self.spawned += 1;
                let id = StableId::from_u128(100 + self.spawned);
                self.at.insert(id, *position);
                Some(id)
            }
            _ => None,
        };
        self.acts.push(action);
        Ok(made)
    }

    fn call(&mut self, me: StableId, function: &str, values: &[(String, Val)]) -> Result<Vec<Answer>, String> {
        self.act(me, Action::Call { function: function.to_owned() })?;
        if !self.doubles {
            return Ok(Vec::new());
        }
        let hits = values.iter().find(|(n, _)| n == "hits").map_or(0.0, |(_, v)| v.number());
        Ok(vec![Answer::Set("result".to_owned(), Val::Number(hits * 2.0)), Answer::Finish(true)])
    }
}

impl Fake {
    fn with_me() -> Self {
        let mut world = Fake::default();
        world.at.insert(ME, [0.0; 3]);
        world
    }

    /// Moves ME as the engine steers it, for `dt` seconds.
    fn advance(&mut self, dt: f32) {
        let Some(steer) = self.steer else { return };
        let Some(at) = self.at.get_mut(&ME) else { return };
        let (dx, dz) = (steer.goal[0] - at[0], steer.goal[2] - at[2]);
        let distance = dx.hypot(dz);
        let step = (steer.speed * dt).min(distance);
        if distance > 0.0 {
            at[0] += dx / distance * step;
            at[2] += dz / distance * step;
        }
    }

    fn events(&self) -> Vec<String> {
        self.acts.iter().filter_map(|a| if let Action::Event { name, .. } = a { Some(name.clone()) } else { None }).collect()
    }
}

/// Builds a behaviour graph: nodes placed top to bottom in the order they are added.
struct Build {
    graph: Graph,
    next_y: f32,
}

impl Build {
    fn new() -> Self {
        Self { graph: Graph::empty(&CATALOG), next_y: 0.0 }
    }

    fn node(&mut self, kind: &str, values: Value) -> u32 {
        self.next_y += 100.0;
        let id = self.graph.add_node(&CATALOG, kind, [0.0, self.next_y]).unwrap();
        for (name, value) in values.as_object().unwrap() {
            self.graph.set_value(&CATALOG, id, name, value.clone()).unwrap();
        }
        id
    }

    /// A Tree Value or Set Value node of the declared value `name`.
    fn named(&mut self, kind: &str, name: &str, values: Value) -> u32 {
        let ty = self.graph.variable(name).unwrap().ty;
        let id = self.node(kind, json!({ "name": name, "item": item_value(ty) }));
        for (key, value) in values.as_object().unwrap() {
            self.graph.set_value(&CATALOG, id, key, value.clone()).unwrap();
        }
        id
    }

    fn link(&mut self, from: u32, out: &str, to: u32, input: &str) {
        self.graph.connect(&CATALOG, Link { from: PinRef::new(from, out), to: PinRef::new(to, input) }).unwrap();
    }

    /// Links `children` under `parent`'s Children (or Child) output.
    fn under(&mut self, parent: u32, children: &[u32]) {
        let pin = if CATALOG.get(&self.graph.node(parent).unwrap().kind).unwrap().output("child").is_some() { "child" } else { "children" };
        for child in children {
            self.link(parent, pin, *child, "parent");
        }
    }

    fn value(&mut self, name: &str, ty: VariableType, start: Option<Value>) {
        self.graph.add_variable(name, ty, start).unwrap();
    }

    fn tree(&self) -> Arc<Tree> {
        Arc::new(compile(&self.graph).unwrap_or_else(|p| panic!("{p:?}")))
    }
}

fn ticks(runner: &mut Runner, world: &mut Fake, from: f64, count: usize, dt: f64) -> f64 {
    let mut now = from;
    for _ in 0..count {
        runner.tick(ME, world, now);
        world.advance(dt as f32);
        now += dt;
    }
    now
}

/// A tree with every node kind: guards on its senses and values pick between chasing what it
/// sees, going to where it heard something, and wandering between random waits.
fn every_node() -> Build {
    let mut b = Build::new();
    b.value("target", VariableType::Object, None);
    b.value("lastSeen", VariableType::Vector, None);
    b.value("alert", VariableType::TrueFalse, None);
    b.value("count", VariableType::WholeNumber, None);
    b.value("calm", VariableType::Number, Some(json!(2.0)));
    let root = b.node("root", json!({}));
    let top = b.node("selector", json!({}));
    b.under(root, &[top]);

    // Chase: while it sees a target (or is alert and the target is near), move to it and look at it.
    let chase = b.node("condition", json!({ "stops": "Both" }));
    let sight = b.node("sight", json!({ "keepObject": "target", "keepPlace": "lastSeen" }));
    let alert = b.named("value", "alert", json!({}));
    let near = b.node("compare", json!({ "test": "Less", "b": 10.0 }));
    let distance = b.node("distance", json!({}));
    let me = b.node("thisObject", json!({}));
    let target = b.named("value", "target", json!({}));
    let target_at = b.node("positionOf", json!({}));
    let (and, or, not) = (b.node("and", json!({})), b.node("or", json!({})), b.node("not", json!({})));
    b.link(target, "value", target_at, "object");
    b.link(me, "position", distance, "a");
    b.link(target_at, "position", distance, "b");
    b.link(distance, "distance", near, "a");
    b.link(alert, "value", and, "a");
    b.link(near, "result", and, "b");
    b.link(sight, "found", or, "a");
    b.link(and, "result", or, "b");
    b.link(or, "result", chase, "when");
    b.link(target_at, "found", not, "in");
    let attack = b.node("parallel", json!({ "succeed": "All" }));
    b.under(chase, &[attack]);
    let (move_to, look) = (b.node("moveTo", json!({ "within": 1.0 })), b.node("lookAt", json!({ "turnSpeed": 0.0 })));
    b.link(target, "value", move_to, "target");
    b.link(target, "value", look, "target");
    let limit = b.node("timeLimit", json!({ "seconds": 30.0 }));
    b.under(attack, &[move_to, look, limit]);
    let call = b.node("runFunction", json!({ "function": "attack" }));
    b.under(limit, &[call]);

    // Heard something: go there once, then shout.
    let heard = b.node("condition", json!({ "stops": "Lower Branches" }));
    let hearing = b.node("hearing", json!({ "keepPlace": "lastSeen" }));
    b.link(hearing, "found", heard, "when");
    let investigate = b.node("sequence", json!({}));
    b.under(heard, &[investigate]);
    let go = b.node("moveTo", json!({}));
    let last = b.named("value", "lastSeen", json!({}));
    b.link(last, "value", go, "position");
    let set_alert = b.named("setValue", "alert", json!({ "value": true }));
    let once = b.node("runOnce", json!({}));
    let shout = b.node("sendEvent", json!({ "event": "shout", "heard": 30.0 }));
    b.under(once, &[shout]);
    let invert = b.node("invert", json!({}));
    let fails = b.node("spawn", json!({ "prefab": "missing.bprefab" }));
    b.under(invert, &[fails]);
    b.under(investigate, &[go, set_alert, once, invert]);

    // Wander: a random or weighted pick of short tasks, cooled down, repeated and retried.
    let cool = b.node("cooldown", json!({ "seconds": 0.0 }));
    let repeat = b.node("repeat", json!({ "times": 2.0 }));
    b.under(cool, &[repeat]);
    let retry = b.node("retry", json!({ "tries": 2.0 }));
    b.under(repeat, &[retry]);
    let random = b.node("random", json!({}));
    b.under(retry, &[random]);
    let wait = b.node("wait", json!({ "seconds": 0.2, "random": 0.1 }));
    let calm = b.named("value", "calm", json!({}));
    b.link(calm, "value", wait, "seconds");
    let weighted = b.node("weighted", json!({ "weights": "1, 2" }));
    b.under(random, &[wait, weighted]);
    let anim = b.node("playAnimation", json!({ "name": "Idle" }));
    let sound = b.node("playSound", json!({}));
    b.under(weighted, &[anim, sound]);
    let spawn = b.node("spawn", json!({ "prefab": "crumb.bprefab", "keep": "target" }));
    let count = b.named("setValue", "count", json!({ "value": 3 }));
    let find = b.node("findObject", json!({ "what": "Player" }));
    let send = b.node("sendEvent", json!({ "event": "found" }));
    b.link(find, "object", send, "to");
    let wander = b.node("sequence", json!({}));
    b.under(wander, &[cool, spawn, count, send]);
    b.under(top, &[chase, heard, wander]);
    let _ = not;
    b
}

#[test]
fn a_tree_with_every_node_kind_compiles_and_runs() {
    let b = every_node();
    for def in CATALOG.nodes {
        assert!(b.graph.nodes.iter().any(|n| n.kind == def.kind), "the test graph lacks {}", def.kind);
    }
    let tree = b.tree();
    let mut world = Fake::with_me();
    world.tags.insert(OTHER, "Player".to_owned());
    world.at.insert(OTHER, [20.0, 0.0, 0.0]);
    let mut runner = Runner::new(Arc::clone(&tree), 7);
    let now = ticks(&mut runner, &mut world, 0.0, 30, 0.1);
    assert!(world.events().contains(&"found".to_owned()), "wandering ends by telling the Player: {:?}", world.acts);
    assert_eq!(runner.value("count"), Some(Val::Whole(3)));
    assert!(runner.value("target").and_then(Val::object).is_some(), "Spawn keeps the crumb it placed");

    // A sound to the east: it goes there, raises the alarm and shouts once.
    world.heard = Some((None, [6.0, 0.0, 0.0]));
    let now = ticks(&mut runner, &mut world, now, 1, 0.1);
    world.heard = None;
    assert_eq!(runner.value("lastSeen"), Some(Val::Vector([6.0, 0.0, 0.0])), "Hearing keeps where it heard it");
    let now = ticks(&mut runner, &mut world, now, 60, 0.1);
    assert_eq!(runner.value("alert"), Some(Val::Bool(true)));
    assert_eq!(world.events().iter().filter(|e| *e == "shout").count(), 1, "Run Once shouts only the first time");

    // It sees the player: it chases, faces it, and calls attack.
    world.seen = Some((OTHER, [20.0, 0.0, 0.0]));
    ticks(&mut runner, &mut world, now, 3, 0.1);
    assert_eq!(runner.value("target"), Some(Val::Object(Some(OTHER))), "Sight keeps what it sees");
    assert!(world.acts.contains(&Action::Call { function: "attack".to_owned() }));
    assert!(matches!(world.steer, Some(s) if s.goal == [20.0, 0.0, 0.0]), "Move To steers to the target: {:?}", world.steer);
    let report = runner.report();
    assert!(report["nodes"].as_array().unwrap().iter().any(|n| n["running"] == true), "{report}");
}

#[test]
fn a_condition_that_stops_lower_branches_takes_over_a_running_wait() {
    let mut b = Build::new();
    b.value("alarm", VariableType::TrueFalse, None);
    let root = b.node("root", json!({}));
    let selector = b.node("selector", json!({}));
    b.under(root, &[selector]);
    let guard = b.node("condition", json!({ "stops": "Lower Branches" }));
    let alarm = b.named("value", "alarm", json!({}));
    b.link(alarm, "value", guard, "when");
    let shout = b.node("sendEvent", json!({ "event": "shout" }));
    b.under(guard, &[shout]);
    let idle = b.node("wait", json!({ "seconds": 100.0 }));
    b.under(selector, &[guard, idle]);
    let tree = b.tree();
    let mut runner = Runner::new(tree, 1);
    let mut world = Fake::with_me();
    let now = ticks(&mut runner, &mut world, 0.0, 3, 0.1);
    assert_eq!(runner.status_of(idle), Some((Status::Running, true)), "with no alarm it idles");
    runner.set_value("alarm", Val::Bool(true)).unwrap();
    ticks(&mut runner, &mut world, now, 1, 0.1);
    assert_eq!(world.events(), vec!["shout".to_owned()], "the alarm stops the wait at once");
    assert_eq!(runner.status_of(idle).map(|s| s.1), Some(false), "the wait no longer runs");
}

#[test]
fn a_condition_that_stops_its_branch_stops_a_move_when_it_turns_false() {
    let mut b = Build::new();
    b.value("chasing", VariableType::TrueFalse, Some(json!(true)));
    let root = b.node("root", json!({}));
    let guard = b.node("condition", json!({ "stops": "This Branch" }));
    b.under(root, &[guard]);
    let chasing = b.named("value", "chasing", json!({}));
    b.link(chasing, "value", guard, "when");
    let go = b.node("moveTo", json!({ "position": [50.0, 0.0, 0.0] }));
    b.under(guard, &[go]);
    let mut runner = Runner::new(b.tree(), 1);
    let mut world = Fake::with_me();
    let now = ticks(&mut runner, &mut world, 0.0, 5, 0.1);
    assert!(world.steer.is_some() && world.at[&ME][0] > 0.5, "it walks: {:?}", world.at[&ME]);
    runner.set_value("chasing", Val::Bool(false)).unwrap();
    ticks(&mut runner, &mut world, now, 1, 0.1);
    assert_eq!(world.steer, None, "the branch stopped, and the walk with it");
    assert_eq!(runner.status_of(go), Some((Status::Failed, false)));
}

#[test]
fn move_to_arrives_and_fails_when_its_target_is_gone() {
    let mut b = Build::new();
    b.value("target", VariableType::Object, None);
    let root = b.node("root", json!({}));
    let go = b.node("moveTo", json!({ "speed": 5.0, "within": 0.5 }));
    b.under(root, &[go]);
    let target = b.named("value", "target", json!({}));
    b.link(target, "value", go, "target");
    let mut runner = Runner::new(b.tree(), 1);
    runner.set_value("target", Val::Object(Some(OTHER))).unwrap();
    let mut world = Fake::with_me();
    world.at.insert(OTHER, [3.0, 0.0, 4.0]);
    let now = ticks(&mut runner, &mut world, 0.0, 9, 0.1);
    assert_eq!(runner.status_of(go).map(|s| s.0), Some(Status::Running), "5 away at 5 a second takes about a second");
    let now = ticks(&mut runner, &mut world, now, 3, 0.1);
    assert_eq!(runner.status_of(go).map(|s| s.0), Some(Status::Succeeded), "{:?}", world.at[&ME]);
    assert_eq!(world.steer, None, "arriving stops the walk");
    world.at.remove(&OTHER);
    ticks(&mut runner, &mut world, now, 1, 0.1);
    assert_eq!(runner.status_of(go), Some((Status::Failed, false)), "a target that is gone fails the move");
}

#[test]
fn decorators_count_runs_time_limits_and_cooldowns() {
    // Repeat 3 of a send: three sends, then it succeeds.
    let mut b = Build::new();
    let root = b.node("root", json!({}));
    let once = b.node("runOnce", json!({}));
    b.under(root, &[once]);
    let repeat = b.node("repeat", json!({ "times": 3.0 }));
    b.under(once, &[repeat]);
    let ping = b.node("sendEvent", json!({ "event": "ping" }));
    b.under(repeat, &[ping]);
    let mut runner = Runner::new(b.tree(), 1);
    let mut world = Fake::with_me();
    ticks(&mut runner, &mut world, 0.0, 10, 0.1);
    assert_eq!(world.events().len(), 3, "Repeat runs its child three times, and Run Once keeps it at that");
    assert_eq!(runner.status_of(repeat).map(|s| s.0), Some(Status::Succeeded));

    // Retry 2 of a failing spawn, inverted: two tries, then the Invert succeeds.
    let mut b = Build::new();
    let root = b.node("root", json!({}));
    let cool = b.node("cooldown", json!({ "seconds": 1.0 }));
    b.under(root, &[cool]);
    let invert = b.node("invert", json!({}));
    b.under(cool, &[invert]);
    let retry = b.node("retry", json!({ "tries": 2.0 }));
    b.under(invert, &[retry]);
    let spawn = b.node("spawn", json!({ "prefab": "missing.bprefab" }));
    b.under(retry, &[spawn]);
    let mut runner = Runner::new(b.tree(), 1);
    let mut world = Fake::with_me();
    ticks(&mut runner, &mut world, 0.0, 2, 0.1);
    assert_eq!(runner.status_of(invert).map(|s| s.0), Some(Status::Succeeded));
    assert_eq!(runner.take_messages().len(), 2, "two tries, each saying why it failed");
    ticks(&mut runner, &mut world, 0.2, 5, 0.1);
    assert_eq!(runner.status_of(cool).map(|s| s.0), Some(Status::Failed), "cooling down, it fails without running");
    assert!(runner.take_messages().is_empty());
    ticks(&mut runner, &mut world, 1.3, 1, 0.1);
    assert_eq!(runner.take_messages().len(), 1, "after a second it runs again");

    // A wait longer than its time limit fails when time runs out.
    let mut b = Build::new();
    let root = b.node("root", json!({}));
    let limit = b.node("timeLimit", json!({ "seconds": 0.5 }));
    b.under(root, &[limit]);
    let wait = b.node("wait", json!({ "seconds": 3.0 }));
    b.under(limit, &[wait]);
    let mut runner = Runner::new(b.tree(), 1);
    let mut world = Fake::with_me();
    ticks(&mut runner, &mut world, 0.0, 4, 0.1);
    assert_eq!(runner.status_of(limit).map(|s| s.0), Some(Status::Running));
    ticks(&mut runner, &mut world, 0.4, 2, 0.1);
    assert_eq!(runner.status_of(limit).map(|s| s.0), Some(Status::Failed));
    assert_eq!(runner.status_of(wait), Some((Status::Failed, false)), "the wait was stopped");
}

#[test]
fn parallel_and_choices_follow_their_settings() {
    let build = |succeed: &str| {
        let mut b = Build::new();
        let root = b.node("root", json!({}));
        let both = b.node("parallel", json!({ "succeed": succeed }));
        b.under(root, &[both]);
        let quick = b.node("sendEvent", json!({ "event": "quick" }));
        let slow = b.node("wait", json!({ "seconds": 10.0 }));
        b.under(both, &[quick, slow]);
        (b.tree(), both, slow)
    };
    let (tree, both, slow) = build("One");
    let mut runner = Runner::new(tree, 1);
    let mut world = Fake::with_me();
    ticks(&mut runner, &mut world, 0.0, 1, 0.1);
    assert_eq!(runner.status_of(both).map(|s| s.0), Some(Status::Succeeded), "one succeeding is enough");
    assert_eq!(runner.status_of(slow), Some((Status::Failed, false)), "and stops the other");
    let (tree, both, _) = build("All");
    let mut runner = Runner::new(tree, 1);
    ticks(&mut runner, &mut world, 0.0, 3, 0.1);
    assert_eq!(runner.status_of(both).map(|s| s.0), Some(Status::Running), "all must succeed");

    let mut b = Build::new();
    let root = b.node("root", json!({}));
    let weighted = b.node("weighted", json!({ "weights": "0, 1" }));
    b.under(root, &[weighted]);
    let (a, c) = (b.node("sendEvent", json!({ "event": "a" })), b.node("sendEvent", json!({ "event": "b" })));
    b.under(weighted, &[a, c]);
    let mut runner = Runner::new(b.tree(), 3);
    let mut world = Fake::with_me();
    ticks(&mut runner, &mut world, 0.0, 20, 0.1);
    assert!(world.events().iter().all(|e| e == "b"), "a child of weight 0 is never picked");

    let mut b = Build::new();
    let root = b.node("root", json!({}));
    let random = b.node("random", json!({}));
    b.under(root, &[random]);
    let (a, c) = (b.node("sendEvent", json!({ "event": "a" })), b.node("sendEvent", json!({ "event": "b" })));
    b.under(random, &[a, c]);
    let mut runner = Runner::new(b.tree(), 3);
    let mut world = Fake::with_me();
    ticks(&mut runner, &mut world, 0.0, 40, 0.1);
    let events = world.events();
    assert!(events.contains(&"a".to_owned()) && events.contains(&"b".to_owned()), "both get picked: {events:?}");
}

#[test]
fn children_run_in_the_order_they_sit_top_to_bottom() {
    let mut b = Build::new();
    let root = b.node("root", json!({}));
    let sequence = b.node("sequence", json!({}));
    b.under(root, &[sequence]);
    let (first, second) = (b.node("sendEvent", json!({ "event": "first" })), b.node("sendEvent", json!({ "event": "second" })));
    b.under(sequence, &[first, second]);
    // Moving the first below the second changes the order.
    b.graph.move_node(first, [0.0, 10_000.0]).unwrap();
    let mut runner = Runner::new(b.tree(), 1);
    let mut world = Fake::with_me();
    ticks(&mut runner, &mut world, 0.0, 1, 0.1);
    assert_eq!(world.events(), vec!["second".to_owned(), "first".to_owned()]);
}

#[test]
fn run_function_waits_for_the_script_to_finish_it() {
    let mut b = Build::new();
    let root = b.node("root", json!({}));
    let call = b.node("runFunction", json!({ "function": "dig", "finish": "When the Script Says" }));
    b.under(root, &[call]);
    let mut runner = Runner::new(b.tree(), 1);
    let mut world = Fake::with_me();
    ticks(&mut runner, &mut world, 0.0, 3, 0.1);
    assert_eq!(world.acts, vec![Action::Call { function: "dig".to_owned() }], "called once, then waiting");
    assert_eq!(runner.status_of(call), Some((Status::Running, true)));
    runner.finish_task(false);
    ticks(&mut runner, &mut world, 0.3, 1, 0.1);
    assert_eq!(runner.status_of(call), Some((Status::Failed, false)), "the script said it failed");
}

/// A function's inputs are the tree's values as they are when it is called, and what the script
/// keeps and says while it runs counts at once: a Sequence goes on in the same tick.
#[test]
fn run_function_reads_the_values_now_and_its_outputs_count_at_once() {
    let mut b = Build::new();
    b.value("hits", VariableType::WholeNumber, Some(json!(1)));
    b.value("result", VariableType::Number, None);
    let root = b.node("root", json!({}));
    let sequence = b.node("sequence", json!({}));
    b.under(root, &[sequence]);
    let set = b.named("setValue", "hits", json!({ "value": 3 }));
    let call = b.node("runFunction", json!({ "function": "double", "finish": "When the Script Says" }));
    let after = b.node("sendEvent", json!({ "event": "after" }));
    b.under(sequence, &[set, call, after]);
    let mut runner = Runner::new(b.tree(), 1);
    let mut world = Fake { doubles: true, ..Fake::with_me() };
    ticks(&mut runner, &mut world, 0.0, 1, 0.1);
    assert_eq!(runner.value("result"), Some(Val::Number(6.0)), "the function saw hits as Set Value left it");
    assert_eq!(runner.status_of(call), Some((Status::Succeeded, false)), "finished while it was called");
    assert_eq!(world.events(), vec!["after".to_owned()], "the Sequence went on in the same tick");
}

#[test]
fn values_keep_their_types_and_refuse_what_does_not_fit() {
    let mut b = Build::new();
    b.value("hits", VariableType::WholeNumber, Some(json!(4)));
    b.value("goal", VariableType::Vector, None);
    b.value("foe", VariableType::Object, None);
    let root = b.node("root", json!({}));
    let wait = b.node("wait", json!({}));
    b.under(root, &[wait]);
    let mut runner = Runner::new(b.tree(), 1);
    assert_eq!(runner.value("hits"), Some(Val::Whole(4)), "it starts where declared");
    runner.set_value("hits", Val::Number(6.6)).unwrap();
    assert_eq!(runner.value("hits"), Some(Val::Whole(7)), "a whole number value rounds");
    runner.set_value("goal", Val::Number(2.0)).unwrap();
    assert_eq!(runner.value("goal"), Some(Val::Vector([2.0; 3])));
    assert!(runner.set_value("foe", Val::Number(1.0)).is_err());
    assert!(runner.set_value("hits", Val::Object(Some(OTHER))).is_err());
    assert!(runner.set_value("nothing", Val::Number(1.0)).is_err());
}

#[test]
fn broken_trees_name_their_problems_on_their_nodes() {
    let mut b = Build::new();
    b.value("label", VariableType::Text, None);
    let root = b.node("root", json!({}));
    let (one, two) = (b.node("sequence", json!({})), b.node("selector", json!({})));
    b.under(root, &[one, two]);
    let invert = b.node("invert", json!({}));
    b.under(one, &[invert]);
    let set = b.node("setValue", json!({ "name": "nothing" }));
    b.under(two, &[set]);
    let weighted = b.node("weighted", json!({ "weights": "1, x" }));
    let orphan = b.node("wait", json!({}));
    b.under(weighted, &[orphan]);
    let problems = compile(&b.graph).unwrap_err();
    let on = |node: u32| problems.iter().any(|p| p.node == Some(node));
    assert!(on(root), "a Root with two children: {problems:?}");
    assert!(on(invert), "a decorator without a child");
    assert!(on(set), "an undeclared value");
    assert!(on(weighted), "a weight that is no number, also off the Root's tree");
    assert!(problems.iter().any(|p| p.node.is_none() && p.message.contains("label")), "a text tree value");
    // A tree link goes only into a Parent input, and a node has one parent.
    let wait = b.node("wait", json!({}));
    assert!(b.graph.connect(&CATALOG, Link { from: PinRef::new(one, "children"), to: PinRef::new(wait, "seconds") }).is_err());
    b.link(two, "children", wait, "parent");
    b.link(one, "children", wait, "parent");
    assert_eq!(b.graph.links.iter().filter(|l| l.to == PinRef::new(wait, "parent")).count(), 1, "the new parent replaces the old");
    let empty = Graph::empty(&CATALOG);
    assert!(compile(&empty).unwrap_err().iter().any(|p| p.message.contains("Root")));
    // A new tree's Root with nothing under it would do nothing, so it says so.
    let fresh = Graph::new(&CATALOG);
    let root = fresh.nodes.iter().find(|n| n.kind == "root").unwrap().id;
    assert!(compile(&fresh).unwrap_err().iter().any(|p| p.node == Some(root)), "a Root without a child");
}

#[test]
fn a_value_read_after_set_value_in_the_same_tick_is_the_new_one() {
    let mut b = Build::new();
    b.value("alerted", VariableType::TrueFalse, None);
    let root = b.node("root", json!({}));
    let sequence = b.node("sequence", json!({}));
    b.under(root, &[sequence]);
    let first = b.node("condition", json!({}));
    let set = b.named("setValue", "alerted", json!({ "value": true }));
    b.under(first, &[set]);
    let second = b.node("condition", json!({}));
    let shout = b.node("sendEvent", json!({ "event": "shout" }));
    b.under(second, &[shout]);
    b.under(sequence, &[first, second]);
    // One Tree Value node feeds both: Not before the Set Value, the second Condition after it.
    let alerted = b.named("value", "alerted", json!({}));
    let not = b.node("not", json!({}));
    b.link(alerted, "value", not, "in");
    b.link(not, "result", first, "when");
    b.link(alerted, "value", second, "when");
    let mut runner = Runner::new(b.tree(), 1);
    let mut world = Fake::with_me();
    ticks(&mut runner, &mut world, 0.0, 1, 0.1);
    assert_eq!(world.events(), vec!["shout".to_owned()], "the second Condition reads what Set Value just set");
    assert_eq!(runner.status_of(sequence), Some((Status::Succeeded, false)));
}
