use std::collections::HashMap;
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_graph::{Graph, Link, PinRef, Shape, VariableType};
use serde_json::{Value, json};

use crate::catalog::shaped_item_value;
use crate::{Action, Answer, CATALOG, Find, HearingSpec, ListChange, MAX_ITEMS, MapChange, Runner, SightSpec, Status, Steer, Tree, Val, World, compile};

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
    /// The scripts answer a call by adding "z" to the tree's list `names`; where that list was
    /// and its revision, as lent to the call.
    adds: bool,
    lent: Option<(usize, u64)>,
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

    fn call(&mut self, me: StableId, function: &str, values: &[crate::Held<'_>]) -> Result<Vec<Answer>, String> {
        self.act(me, Action::Call { function: function.to_owned() })?;
        if self.adds {
            let names = values.iter().find(|v| v.name == "names");
            self.lent = names.and_then(|v| if let Val::List(items) = v.value { Some((Arc::as_ptr(items) as usize, v.revision)) } else { None });
            return Ok(vec![Answer::List("names".to_owned(), ListChange::Add(Val::Text("z".into())))]);
        }
        if !self.doubles {
            return Ok(Vec::new());
        }
        let hits = values.iter().find(|v| v.name == "hits").map_or(0.0, |v| v.value.number());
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

    /// A Tree Value, Set Value or list node of the declared value `name`.
    fn named(&mut self, kind: &str, name: &str, values: Value) -> u32 {
        let declared = self.graph.variable(name).unwrap();
        let id = self.node(kind, json!({ "name": name, "item": shaped_item_value(declared.ty, declared.shape) }));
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

    /// Declares a list value of `ty`, starting with `items`.
    fn list(&mut self, name: &str, ty: VariableType, items: Value) {
        self.graph.add_variable(name, ty, None).unwrap();
        self.graph.retype_variable(name, ty, Shape::List, VariableType::Text).unwrap();
        self.graph.set_variable(name, None, Some(items), &[]).unwrap();
    }

    /// Declares a map value of `ty` by text keys, starting with `entries`.
    fn map(&mut self, name: &str, ty: VariableType, entries: Value) {
        self.graph.add_variable(name, ty, None).unwrap();
        self.graph.retype_variable(name, ty, Shape::Map, VariableType::Text).unwrap();
        self.graph.set_variable(name, None, Some(entries), &[]).unwrap();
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
    b.value("mood", VariableType::Text, None);
    b.value("crumbFile", VariableType::Prefab, Some(json!("crumb.bprefab")));
    b.value("tally", VariableType::WholeNumber, None);
    b.list("names", VariableType::Text, json!([]));
    b.list("spots", VariableType::Vector, json!([]));
    b.map("scores", VariableType::WholeNumber, json!({ "start": 1 }));
    b.map("spare", VariableType::Text, json!({}));
    b.list("keys", VariableType::Text, json!([]));
    b.value("scored", VariableType::WholeNumber, None);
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
    // Lists and text: note the crumb and this place, count the names, then take them out again.
    let lists = b.node("sequence", json!({}));
    let add_name = b.named("listAdd", "names", json!({ "value": "crumb" }));
    let add_spot = b.named("listAdd", "spots", json!({}));
    b.link(me, "position", add_spot, "value");
    let set_mood = b.named("setValue", "mood", json!({ "value": "Calm" }));
    let length = b.named("listLength", "names", json!({}));
    let tally = b.named("setValue", "tally", json!({}));
    b.link(length, "length", tally, "value");
    let first = b.named("listItem", "names", json!({ "index": 0 }));
    let same = b.node("compareText", json!({ "b": "CRUMB", "case": "Ignored" }));
    b.link(first, "value", same, "a");
    let holds = b.named("listContains", "names", json!({ "value": "crumb" }));
    let both = b.node("and", json!({}));
    b.link(same, "result", both, "a");
    b.link(holds, "result", both, "b");
    let checked = b.node("condition", json!({}));
    b.link(both, "result", checked, "when");
    let forget = b.named("listRemoveValue", "names", json!({ "value": "crumb" }));
    b.under(checked, &[forget]);
    let drop_spot = b.named("listRemove", "spots", json!({ "index": 0 }));
    let clear = b.named("listClear", "names", json!({}));
    // Maps: score the crumb by the names counted, note the keys and how many, then take it out again.
    let score = b.named("mapSet", "scores", json!({ "key": "crumb" }));
    b.link(length, "length", score, "value");
    let counted = b.named("mapCount", "scores", json!({}));
    let scored = b.named("setValue", "scored", json!({}));
    b.link(counted, "count", scored, "value");
    let keys = b.named("mapKeys", "scores", json!({}));
    let keep_keys = b.named("setValue", "keys", json!({}));
    b.link(keys, "keys", keep_keys, "value");
    let held = b.named("mapValue", "scores", json!({ "key": "crumb" }));
    let has_score = b.node("condition", json!({}));
    b.link(held, "found", has_score, "when");
    let unscore = b.named("mapRemove", "scores", json!({ "key": "crumb" }));
    b.under(has_score, &[unscore]);
    let clear_spare = b.named("mapClear", "spare", json!({}));
    b.under(lists, &[add_name, add_spot, set_mood, tally, score, scored, keep_keys, has_score, clear_spare, checked, drop_spot, clear]);
    let wander = b.node("sequence", json!({}));
    b.under(wander, &[cool, spawn, count, lists, send]);
    b.under(top, &[chase, heard, wander]);
    let _ = not;
    b
}

#[test]
fn a_tree_with_every_node_kind_compiles_and_runs() {
    let b = every_node();
    for def in CATALOG.nodes.iter() {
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
    assert!(runner.value("target").and_then(|v| v.object()).is_some(), "Spawn keeps the crumb it placed");
    assert_eq!(runner.value("tally"), Some(Val::Whole(1)), "List Length counted the name added");
    assert_eq!(runner.value("mood"), Some(Val::Text("Calm".into())), "Set Value keeps text");
    assert_eq!(runner.value("names"), Some(Val::List(Arc::new(Vec::new()))), "the name was found, taken out and the list cleared");
    assert_eq!(runner.value("spots"), Some(Val::List(Arc::new(Vec::new()))), "the place was added and taken out again");
    assert_eq!(runner.value("crumbFile"), Some(Val::Text("crumb.bprefab".into())), "a file value starts at its path");
    let text = |items: &[&str]| Some(Val::List(Arc::new(items.iter().map(|t| Val::Text((*t).into())).collect())));
    assert_eq!(runner.value("keys"), text(&["crumb", "start"]), "Map Keys gives the keys in order, the crumb's set by Set Map Value");
    assert_eq!(runner.value("scored"), Some(Val::Whole(2)), "Map Count counted both keys");
    assert_eq!(runner.value("scores").map(|v| v.to_json()), Some(json!({ "start": 1 })), "Map Value found the crumb's, and it was taken out");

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
    b.graph.retype_variable("label", VariableType::Text, Shape::Map, VariableType::WholeNumber).unwrap();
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
    assert!(problems.iter().any(|p| p.node.is_none() && p.message.contains("label")), "a map tree value by whole numbers");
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

/// A runner of a tree that only waits, with the values `b` declares.
fn idle(mut b: Build) -> Runner {
    let root = b.node("root", json!({}));
    let wait = b.node("wait", json!({}));
    b.under(root, &[wait]);
    Runner::new(b.tree(), 1)
}

#[test]
fn text_and_file_values_hold_only_what_fits() {
    let mut b = Build::new();
    b.value("label", VariableType::Text, Some(json!("Guard")));
    b.value("loot", VariableType::Prefab, None);
    b.value("hits", VariableType::Number, None);
    let mut runner = idle(b);
    assert_eq!(runner.value("label"), Some(Val::Text("Guard".into())), "text starts where declared");
    assert_eq!(runner.value("loot"), Some(Val::Text("".into())), "a file starts as none");
    runner.set_value("label", Val::Text("Captain".into())).unwrap();
    assert_eq!(runner.value("label"), Some(Val::Text("Captain".into())));
    runner.set_value("loot", Val::Text("items/Coin.BPREFAB".into())).unwrap();
    assert!(runner.set_value("loot", Val::Text("coin.wav".into())).is_err(), "a prefab value holds only a prefab's path");
    assert_eq!(runner.value("loot"), Some(Val::Text("items/Coin.BPREFAB".into())), "a refused value leaves it as it was");
    runner.set_value("loot", Val::Text("".into())).unwrap();
    assert!(runner.set_value("label", Val::Number(1.0)).is_err(), "a number is not text");
    assert!(runner.set_value("hits", Val::Text("3".into())).is_err(), "text is not a number");
    assert!(runner.set_value("label", Val::Text("x".repeat(crate::MAX_TEXT + 1).into())).is_err(), "text has a limit");
    let report = runner.report();
    assert_eq!(report["values"]["label"], json!("Captain"));
    assert_eq!(report["types"]["loot"], json!("prefab"), "the report says each value's type: {report}");
}

#[test]
fn lists_change_item_by_item_and_keep_their_item_type() {
    let mut b = Build::new();
    b.list("hits", VariableType::WholeNumber, json!([1, 2]));
    b.list("foes", VariableType::Object, json!([]));
    b.value("one", VariableType::Number, None);
    let mut runner = idle(b);
    let whole = |items: &[i32]| Some(Val::List(Arc::new(items.iter().map(|n| Val::Whole(*n)).collect())));
    assert_eq!(runner.value("hits"), whole(&[1, 2]), "a list starts with its items");
    runner.change_list("hits", ListChange::Add(Val::Number(2.6))).unwrap();
    assert_eq!(runner.value("hits"), whole(&[1, 2, 3]), "an item takes the list's type: a number rounds");
    runner.change_list("hits", ListChange::Insert(0, Val::Whole(0))).unwrap();
    runner.change_list("hits", ListChange::Replace(3, Val::Whole(9))).unwrap();
    runner.change_list("hits", ListChange::Remove(1)).unwrap();
    assert_eq!(runner.value("hits"), whole(&[0, 2, 9]));
    assert!(runner.change_list("hits", ListChange::Remove(3)).is_err(), "past the end");
    assert!(runner.change_list("hits", ListChange::Insert(4, Val::Whole(1))).is_err(), "past the end");
    assert!(runner.change_list("hits", ListChange::Add(Val::Object(Some(OTHER)))).is_err(), "an object is no whole number");
    assert!(runner.change_list("one", ListChange::Clear).is_err(), "one value is not a list");
    runner.change_list("foes", ListChange::Add(Val::Object(Some(OTHER)))).unwrap();
    assert!(runner.change_list("foes", ListChange::Add(Val::Number(1.0))).is_err(), "a list of objects holds only objects");
    assert!(runner.set_value("hits", Val::Number(1.0)).is_err(), "a list is set only to a list");
    runner.set_value("hits", Val::List(Arc::new(vec![Val::Number(4.4)]))).unwrap();
    assert_eq!(runner.value("hits"), whole(&[4]), "a whole list is set, each item as the list's type holds it");
    runner.change_list("hits", ListChange::Clear).unwrap();
    for n in 0..MAX_ITEMS {
        runner.change_list("hits", ListChange::Add(Val::Whole(n as i32))).unwrap();
    }
    assert!(runner.change_list("hits", ListChange::Add(Val::Whole(0))).is_err(), "a list holds at most {MAX_ITEMS} items");
    assert_eq!(runner.report()["types"]["foes"], json!("list:object"));
}

/// The list nodes: Remove from List fails past the end, Remove Value from List when the list does
/// not hold the value; List Item gives Found and List Contains the index.
#[test]
fn list_nodes_fail_when_there_is_nothing_to_take_out() {
    let mut b = Build::new();
    b.list("route", VariableType::Vector, json!([[1, 0, 0], [2, 0, 0]]));
    b.value("next", VariableType::Vector, None);
    b.value("at", VariableType::WholeNumber, None);
    let root = b.node("root", json!({}));
    let sequence = b.node("sequence", json!({}));
    b.under(root, &[sequence]);
    let item = b.named("listItem", "route", json!({ "index": 1 }));
    let keep = b.named("setValue", "next", json!({}));
    b.link(item, "value", keep, "value");
    let contains = b.named("listContains", "route", json!({ "value": [2, 0, 0] }));
    let at = b.named("setValue", "at", json!({}));
    b.link(contains, "index", at, "value");
    let take = b.named("listRemoveValue", "route", json!({ "value": [1, 0, 0] }));
    let drop = b.named("listRemove", "route", json!({ "index": 1 }));
    b.under(sequence, &[keep, at, take, drop]);
    let mut runner = Runner::new(b.tree(), 1);
    let mut world = Fake::with_me();
    ticks(&mut runner, &mut world, 0.0, 1, 0.1);
    assert_eq!(runner.value("next"), Some(Val::Vector([2.0, 0.0, 0.0])), "List Item gives the item at its index");
    assert_eq!(runner.value("at"), Some(Val::Whole(1)), "List Contains gives where the value is");
    assert_eq!(runner.status_of(take), Some((Status::Succeeded, false)), "the value was there");
    assert_eq!(runner.status_of(drop), Some((Status::Failed, false)), "index 1 is past the end once one item went");
    assert_eq!(runner.value("route"), Some(Val::List(Arc::new(vec![Val::Vector([2.0, 0.0, 0.0])]))));
    assert!(runner.take_messages().is_empty(), "nothing to take out is a plain failure, not a problem");
    ticks(&mut runner, &mut world, 0.1, 1, 0.1);
    assert_eq!(runner.value("at"), Some(Val::Whole(0)), "it moved up");
    assert_eq!(runner.status_of(take), Some((Status::Failed, false)), "the value is gone now");
}

/// Whether Compare Text gives true for `a` against `b` with `test` and `case`.
fn compare_text(a: &str, test: &str, b: &str, case: &str) -> bool {
    let mut g = Build::new();
    g.value("held", VariableType::TrueFalse, None);
    let root = g.node("root", json!({}));
    let set = g.named("setValue", "held", json!({}));
    g.under(root, &[set]);
    let compare = g.node("compareText", json!({ "a": a, "b": b, "test": test, "case": case }));
    g.link(compare, "result", set, "value");
    let mut runner = Runner::new(g.tree(), 1);
    ticks(&mut runner, &mut Fake::with_me(), 0.0, 1, 0.1);
    runner.value("held") == Some(Val::Bool(true))
}

#[test]
fn compare_text_tests_text_with_or_without_case() {
    assert!(compare_text("Guard", "Same", "Guard", "Matters"));
    assert!(!compare_text("Guard", "Same", "guard", "Matters"), "case matters unless ignored");
    assert!(compare_text("Guard", "Same", "guard", "Ignored"));
    assert!(compare_text("Guard", "Not Same", "Guards", "Matters"));
    assert!(compare_text("Night Guard", "Contains", "GUARD", "Ignored"));
    assert!(!compare_text("Night Guard", "Contains", "Day", "Ignored"));
    assert!(compare_text("Night Guard", "Starts With", "Night", "Matters"));
    assert!(!compare_text("Night Guard", "Starts With", "Guard", "Matters"));
    assert!(compare_text("Night Guard", "Ends With", "guard", "Ignored"));
}

/// A list that nothing else holds changes in place, not as a copy; one another value shares is
/// copied, so each keeps what it had. (Each runner starts with the tree's own start list, so its
/// first change copies that.)
#[test]
fn a_list_changes_in_place_unless_another_value_shares_it() {
    let mut b = Build::new();
    b.list("names", VariableType::Text, json!(["a"]));
    b.list("copy", VariableType::Text, json!([]));
    let root = b.node("root", json!({}));
    let add = b.named("listAdd", "names", json!({ "value": "b" }));
    b.under(root, &[add]);
    let mut runner = Runner::new(b.tree(), 1);
    let place = |runner: &Runner| match runner.value_ref("names") {
        Some(Val::List(items)) => Arc::as_ptr(items),
        _ => std::ptr::null(),
    };
    let mut world = Fake::with_me();
    ticks(&mut runner, &mut world, 0.0, 1, 0.1);
    let before = place(&runner);
    ticks(&mut runner, &mut world, 0.1, 1, 0.1);
    assert_eq!(runner.value_ref("names").map(|v| v.to_json()), Some(json!(["a", "b", "b"])));
    assert_eq!(place(&runner), before, "the list grew where it was, not as a copy");

    // Shared with another value, the next change copies it.
    let shared = runner.value("names").unwrap();
    runner.set_value("copy", shared).unwrap();
    let revision = runner.revision("names");
    runner.change_list("names", ListChange::Add(Val::Text("c".into()))).unwrap();
    assert_eq!(runner.value_ref("copy").map(|v| v.to_json()), Some(json!(["a", "b", "b"])), "the copy keeps what it had");
    assert_eq!(runner.value_ref("names").map(|v| v.to_json()), Some(json!(["a", "b", "b", "c"])));
    assert!(runner.revision("names") > revision, "a change gives the value a new revision");
}

/// A function the tree calls reads its lists where they are and changes them there: the tree
/// lends its values, with revisions that tell a change.
#[test]
fn a_function_the_tree_calls_changes_a_list_in_place() {
    let mut b = Build::new();
    b.list("names", VariableType::Text, json!(["a"]));
    let root = b.node("root", json!({}));
    let sequence = b.node("sequence", json!({}));
    b.under(root, &[sequence]);
    let add = b.named("listAdd", "names", json!({ "value": "b" }));
    let call = b.node("runFunction", json!({ "function": "more" }));
    b.under(sequence, &[add, call]);
    let mut runner = Runner::new(b.tree(), 1);
    let mut world = Fake { adds: true, ..Fake::with_me() };
    ticks(&mut runner, &mut world, 0.0, 1, 0.1);
    assert_eq!(runner.value_ref("names").map(|v| v.to_json()), Some(json!(["a", "b", "z"])), "the answer changed the list");
    let (at, revision) = world.lent.unwrap();
    let now = match runner.value_ref("names") {
        Some(Val::List(items)) => Arc::as_ptr(items) as usize,
        _ => 0,
    };
    assert_eq!(now, at, "the function's change went where the list was, not into a copy");
    assert!(runner.revision("names").unwrap() > revision, "and gave the list a new revision");
}

#[test]
fn list_nodes_name_a_list_of_their_type() {
    let mut b = Build::new();
    b.value("one", VariableType::Number, None);
    b.list("many", VariableType::Text, json!(["x"]));
    let root = b.node("root", json!({}));
    let sequence = b.node("sequence", json!({}));
    b.under(root, &[sequence]);
    let single = b.named("listAdd", "one", json!({}));
    let mistyped = b.node("listClear", json!({ "name": "many", "item": shaped_item_value(VariableType::Number, Shape::List) }));
    b.under(sequence, &[single, mistyped]);
    let problems = compile(&b.graph).unwrap_err();
    assert!(problems.iter().any(|p| p.node == Some(single) && p.message.contains("not a list")), "{problems:?}");
    assert!(problems.iter().any(|p| p.node == Some(mistyped) && p.message.contains("list of text")), "{problems:?}");
    // A list of text's nodes have text pins: a list value only from a link, items as text.
    let get = b.named("value", "many", json!({}));
    let def = CATALOG.def_of(b.graph.node(get).unwrap()).unwrap();
    assert_eq!(def.output("value").unwrap().ty, bayleaf_graph::PinType::List(VariableType::Text));
    let item = b.named("listItem", "many", json!({}));
    let def = CATALOG.def_of(b.graph.node(item).unwrap()).unwrap();
    assert_eq!(def.output("value").unwrap().ty, bayleaf_graph::PinType::Text);
}

#[test]
fn maps_keep_values_by_text_key_and_refuse_what_does_not_fit() {
    let mut b = Build::new();
    b.map("ammo", VariableType::WholeNumber, json!({ "pistol": 6 }));
    b.list("hits", VariableType::WholeNumber, json!([]));
    let mut runner = idle(b);
    let ammo = |runner: &Runner| runner.value("ammo").map(|v| v.to_json());
    assert_eq!(ammo(&runner), Some(json!({ "pistol": 6 })), "a map starts with its values");
    runner.change_map("ammo", MapChange::Set("rifle".to_owned(), Val::Number(29.6))).unwrap();
    runner.change_map("ammo", MapChange::Set("pistol".to_owned(), Val::Whole(2))).unwrap();
    assert_eq!(ammo(&runner), Some(json!({ "pistol": 2, "rifle": 30 })), "a value takes the map's type and replaces what the key held");
    assert!(runner.change_map("ammo", MapChange::Remove("bow".to_owned())).is_err(), "a key the map does not hold");
    assert!(runner.change_map("ammo", MapChange::Set("bow".to_owned(), Val::Text("x".into()))).is_err(), "text is no whole number");
    assert!(runner.change_map("ammo", MapChange::Set("k".repeat(crate::MAX_TEXT + 1), Val::Whole(1))).is_err(), "a key is short text");
    assert!(runner.change_map("hits", MapChange::Clear).is_err(), "a list is not a map");
    runner.change_map("ammo", MapChange::Remove("pistol".to_owned())).unwrap();
    assert_eq!(ammo(&runner), Some(json!({ "rifle": 30 })));
    assert!(runner.set_value("ammo", Val::List(Arc::new(Vec::new()))).is_err(), "a map is set only to a map");
    let whole = Val::Map(Arc::new([("a".to_owned(), Val::Number(1.4))].into_iter().collect()));
    runner.set_value("ammo", whole).unwrap();
    assert_eq!(ammo(&runner), Some(json!({ "a": 1 })), "a whole map is set, each value as the map's type holds it");
    runner.change_map("ammo", MapChange::Clear).unwrap();
    for n in 0..MAX_ITEMS {
        runner.change_map("ammo", MapChange::Set(n.to_string(), Val::Whole(1))).unwrap();
    }
    assert!(runner.change_map("ammo", MapChange::Set("one more".to_owned(), Val::Whole(1))).is_err(), "a map holds at most {MAX_ITEMS} keys");
    runner.change_map("ammo", MapChange::Set("0".to_owned(), Val::Whole(5))).unwrap();
    assert_eq!(runner.report()["types"]["ammo"], json!("map:text:whole"));
}

#[test]
fn map_nodes_name_a_map_by_text_of_their_type() {
    let mut b = Build::new();
    b.list("many", VariableType::Text, json!([]));
    b.add_by_number();
    let root = b.node("root", json!({}));
    let sequence = b.node("sequence", json!({}));
    b.under(root, &[sequence]);
    let on_list = b.named("mapClear", "many", json!({}));
    b.under(sequence, &[on_list]);
    let problems = compile(&b.graph).unwrap_err();
    assert!(problems.iter().any(|p| p.node == Some(on_list) && p.message.contains("not a map")), "{problems:?}");
    assert!(problems.iter().any(|p| p.node.is_none() && p.message.contains("text keys")), "a map by numbers is refused: {problems:?}");
    // A map of vectors: its Map Value gives a vector, Set Map Value takes one, a Tree Value the map.
    b.map("spots", VariableType::Vector, json!({}));
    let item = b.named("mapValue", "spots", json!({}));
    let def = CATALOG.def_of(b.graph.node(item).unwrap()).unwrap();
    assert_eq!(def.output("value").unwrap().ty, bayleaf_graph::PinType::Vec3);
    let get = b.named("value", "spots", json!({}));
    let def = CATALOG.def_of(b.graph.node(get).unwrap()).unwrap();
    assert_eq!(def.output("value").unwrap().ty, bayleaf_graph::PinType::Map(VariableType::Text, VariableType::Vector));
}

impl Build {
    /// Declares `byNumber`, a map by whole numbers: not what a tree holds.
    fn add_by_number(&mut self) {
        self.graph.add_variable("byNumber", VariableType::Number, None).unwrap();
        self.graph.retype_variable("byNumber", VariableType::Number, Shape::Map, VariableType::WholeNumber).unwrap();
    }
}

#[test]
fn spawn_and_play_sound_take_their_file_from_a_linked_value() {
    let mut b = Build::new();
    b.value("crumbFile", VariableType::Prefab, Some(json!("crumb.bprefab")));
    b.value("chime", VariableType::Sound, Some(json!("chime.ogg")));
    let root = b.node("root", json!({}));
    let sequence = b.node("sequence", json!({}));
    b.under(root, &[sequence]);
    // No prefab chosen on the node itself: the linked value says which.
    let spawn = b.node("spawn", json!({}));
    let crumb = b.named("value", "crumbFile", json!({}));
    b.link(crumb, "value", spawn, "prefabValue");
    let sound = b.node("playSound", json!({ "sound": "other.ogg" }));
    let chime = b.named("value", "chime", json!({}));
    b.link(chime, "value", sound, "soundValue");
    let empty = b.named("setValue", "crumbFile", json!({ "value": "" }));
    let again = b.node("spawn", json!({}));
    b.link(crumb, "value", again, "prefabValue");
    b.under(sequence, &[spawn, sound, empty, again]);
    let mut runner = Runner::new(b.tree(), 1);
    let mut world = Fake::with_me();
    runner.tick(ME, &mut world, 0.0);
    assert!(world.acts.iter().any(|a| matches!(a, Action::Spawn { prefab, .. } if prefab == "crumb.bprefab")), "{:?}", world.acts);
    assert!(
        world.acts.iter().any(|a| matches!(a, Action::Sound { sound, .. } if sound == "chime.ogg")),
        "the value plays in place of the node's file: {:?}",
        world.acts
    );
    assert_eq!(world.acts.iter().filter(|a| matches!(a, Action::Spawn { .. })).count(), 1, "an empty prefab value spawns nothing");
    assert!(runner.take_messages().iter().any(|m| m.contains("Prefab Value")), "and says why");

    // Unlinked and with no prefab of its own, Spawn names its problem.
    let mut b = Build::new();
    let root = b.node("root", json!({}));
    let spawn = b.node("spawn", json!({}));
    b.under(root, &[spawn]);
    let problems = compile(&b.graph).unwrap_err();
    assert!(problems.iter().any(|p| p.node == Some(spawn) && p.message.contains("Prefab Value")), "{problems:?}");
}
