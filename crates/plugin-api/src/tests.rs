use bayleaf_ecs::{Entity, World};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Component, Ctx, Host, Object, Plugin, Transform, guest, wire};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Spin {
    speed: f64,
    turns: f64,
}

impl Component for Spin {
    const NAME: &'static str = "spin";
}

fn spin(ctx: &mut Ctx<'_>) {
    let dt = ctx.delta();
    ctx.each_moving::<Spin>(|_, spin, transform| {
        // Kept in f64 on purpose: 1/3 of a turn has no short decimal form.
        spin.turns += spin.speed * dt / 3.0;
        transform.position[0] += spin.turns;
        transform.rotation[1] = (transform.rotation[1] + (spin.speed * dt) as f32) % 360.0;
    });
}

fn double(ctx: &mut Ctx<'_>, params: &serde_json::Value) -> Result<serde_json::Value, String> {
    let object = params["id"].as_str().and_then(|h| Object::parse_hex(h).ok()).ok_or("give an id")?;
    let speed = ctx.get_mut::<Spin>(object).ok_or("no Spin")?;
    speed.speed *= 2.0;
    let speed = speed.speed;
    ctx.log(format!("now {speed}"));
    Ok(json!({ "speed": speed }))
}

/// `{under}`: makes two objects under `under`, one with a Spin, and takes `under` away.
fn plant(ctx: &mut Ctx<'_>, params: &serde_json::Value) -> Result<serde_json::Value, String> {
    let under = params["under"].as_str().and_then(|h| Object::parse_hex(h).ok()).ok_or("give under")?;
    let a = ctx.spawn(crate::NewObject::named("A").under(under).with(Spin { speed: 3.0, turns: 0.0 }))?;
    let b = ctx.spawn(crate::NewObject::named("B").under(a).with_other("mesh", json!({})))?;
    ctx.despawn(under);
    ctx.rebuild(under);
    Ok(json!({ "made": [a, b] }))
}

/// A triangle as tall as the Spin's speed.
fn shape(ctx: &mut Ctx<'_>, object: Object) -> Result<crate::Geometry, String> {
    let speed = ctx.get::<Spin>(object).ok_or("no Spin")?.speed as f32;
    let mesh = crate::geometry::Mesh { positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, speed, 0.0]], indices: vec![0, 1, 2], ..Default::default() };
    Ok(crate::Geometry { mesh: Some(mesh), collider: None })
}

fn plugin() -> Plugin {
    Plugin::new("test.spinner")
        .component::<Spin>()
        .system("spin", spin)
        .command("double", "Double", "{id}", true, double)
        .command("plant", "Plant", "{under}", true, plant)
        .geometry::<Spin>(shape)
}

struct NoHost;

impl Host for NoHost {
    fn read_file(&mut self, _: &str) -> Result<Vec<u8>, String> {
        Err("no files".to_owned())
    }
    fn other(&self, _: &World, _: Entity, _: &str) -> Option<serde_json::Value> {
        None
    }
    fn set_other(&mut self, _: &mut World, _: Entity, _: &str, _: serde_json::Value) -> Result<(), String> {
        Err("no".to_owned())
    }
}

/// A world of three objects: two spinning at odd speeds, one that does not spin.
fn world() -> (World, Vec<Object>) {
    let mut world = World::new();
    let mut ids = Vec::new();
    for (n, speed) in [(1u8, Some(37.123_456_789)), (2, Some(-0.1)), (3, None)] {
        let entity = world.spawn().unwrap();
        let id = Object::from_u128(u128::from(n) * 0x0101_0101);
        world.insert(entity, id).unwrap();
        world.insert(entity, Transform::default()).unwrap();
        if let Some(speed) = speed {
            world.insert(entity, Spin { speed, turns: 0.0 }).unwrap();
        }
        ids.push(id);
    }
    (world, ids)
}

/// What the engine sends an isolated plugin for `world`'s objects with a Spin.
fn sent(world: &World) -> Vec<serde_json::Value> {
    world
        .query::<Spin>()
        .map(|(entity, spin)| {
            json!({"id": world.get::<Object>(entity).unwrap().to_hex(), "components": {"transform": world.get::<Transform>(entity).unwrap(), "test.spinner.spin": spin}})
        })
        .collect()
}

/// Runs the call across the wire form, as an isolated plugin does.
fn across(input: serde_json::Value) -> serde_json::Value {
    let bytes = wire::encode(&input);
    let answer = guest::call(&plugin(), &wire::decode(&bytes).unwrap(), &mut |_| Err("no files".to_owned()));
    wire::decode(&wire::encode(&answer)).unwrap()
}

#[test]
fn a_system_gives_the_same_results_built_in_and_across_the_sandbox() {
    let (mut native, ids) = world();
    let (mut isolated, _) = world();
    let p = plugin();
    for frame in 0..50 {
        let dt = 1.0 / 60.0 + f64::from(frame) * 1e-4;
        let mut host = NoHost;
        let mut ctx = Ctx::new(&mut native, &mut host, dt, 0.0);
        (p.systems()[0].run)(&mut ctx);
        let done = ctx.finish();
        assert_eq!(done.moved, ids[..2].to_vec(), "only the spinning objects moved");

        let answer = across(json!({"call": "system", "name": "spin", "delta": dt, "time": 0.0, "objects": sent(&isolated)}));
        assert!(guest::failure(&answer).is_none(), "{answer}");
        for change in answer["changes"].as_array().unwrap() {
            let id = Object::parse_hex(change["id"].as_str().unwrap()).unwrap();
            let entity = isolated.query::<Object>().find(|(_, o)| **o == id).unwrap().0;
            match change["component"].as_str().unwrap() {
                "transform" => isolated.insert(entity, serde_json::from_value::<Transform>(change["value"].clone()).unwrap()).unwrap(),
                _ => isolated.insert(entity, serde_json::from_value::<Spin>(change["value"].clone()).unwrap()).unwrap(),
            }
        }
    }
    let state =
        |world: &World| world.query::<Object>().map(|(e, id)| (*id, world.get::<Transform>(e).cloned(), world.get::<Spin>(e).cloned())).collect::<Vec<_>>();
    assert_eq!(state(&native), state(&isolated), "every bit the same");
    assert!(state(&native).iter().any(|(_, t, _)| t.as_ref().is_some_and(|t| t.position[0] > 1.0)), "and they did move");
}

#[test]
fn a_command_answers_and_says_only_what_it_changed() {
    let (world, ids) = world();
    let answer = across(json!({"call": "command", "name": "double", "params": {"id": ids[0].to_hex()}, "objects": sent(&world)}));
    assert_eq!(answer["result"]["speed"], json!(37.123_456_789 * 2.0));
    assert_eq!(answer["log"], json!(["now 74.246913578"]));
    let changes = answer["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0]["component"], "test.spinner.spin");
    let refused = across(json!({"call": "command", "name": "double", "params": {}, "objects": []}));
    assert_eq!(guest::failure(&refused).as_deref(), Some("give an id"));
    let unknown = across(json!({"call": "command", "name": "triple", "objects": []}));
    assert!(guest::failure(&unknown).is_some_and(|e| e.contains("triple")));
    let hostile =
        across(json!({"call": "system", "name": "spin", "objects": [{"id": ids[0].to_hex(), "components": {"test.spinner.spin": {"speed": "fast"}}}]}));
    assert!(guest::failure(&hostile).is_some(), "a value that does not read is refused, not a panic");
}

#[test]
fn a_plugin_describes_its_parts_and_the_api_it_was_built_with() {
    let described = plugin().describe();
    assert_eq!(described["api"], crate::API_VERSION);
    assert_eq!(described["components"], json!(["spin"]));
    assert_eq!(described["systems"], json!(["spin"]));
    assert_eq!(described["commands"][0]["name"], "double");
    assert!(plugin().component_type("test.spinner.spin").is_some() && plugin().component_type("other.spinner.spin").is_none());
}

#[test]
fn objects_made_and_taken_away_are_answered_with_the_ids_the_engine_gave() {
    let (world, ids) = world();
    let fresh = Object::from_u128(0xabc0);
    let answer = across(json!({"call": "command", "name": "plant", "params": {"under": ids[0].to_hex()}, "fresh": fresh.to_hex(), "objects": sent(&world)}));
    assert!(guest::failure(&answer).is_none(), "{answer}");
    let made = answer["made"].as_array().unwrap();
    assert_eq!(made.len(), 2);
    assert_eq!(made[0]["id"], fresh.to_hex(), "the first takes the id the engine sent");
    assert_eq!(made[1]["id"], Object::from_u128(0xabc1).to_hex(), "the next the one after it");
    assert_eq!((made[0]["parent"].as_str(), made[1]["parent"].as_str()), (Some(ids[0].to_hex().as_str()), Some(fresh.to_hex().as_str())));
    assert_eq!(made[0]["components"]["spin"]["speed"], 3.0, "the plugin's own components by name");
    assert_eq!(made[1]["others"], json!({"mesh": {}}));
    assert_eq!((answer["removed"].clone(), answer["rebuild"].clone()), (json!([ids[0].to_hex()]), json!([ids[0].to_hex()])));
    assert_eq!(answer["result"]["made"], json!([fresh.to_hex(), Object::from_u128(0xabc1).to_hex()]));
    // Without ids from the engine, a call makes nothing.
    let refused = across(json!({"call": "command", "name": "plant", "params": {"under": ids[0].to_hex()}, "objects": sent(&world)}));
    assert!(guest::failure(&refused).is_some_and(|e| e.contains("cannot make objects")), "{refused}");
    assert_eq!(refused["made"], json!([]));
}

#[test]
fn geometry_is_made_for_an_object_by_its_component() {
    let (world, ids) = world();
    let answer = across(json!({"call": "geometry", "name": "spin", "object": ids[0].to_hex(), "objects": sent(&world)}));
    assert!(guest::failure(&answer).is_none(), "{answer}");
    let made = crate::Geometry::from_json(&answer["result"]).unwrap();
    let mesh = made.mesh.unwrap();
    assert!((f64::from(mesh.positions[2][1]) - 37.123_456_789).abs() < 1e-4, "made from the component's value: {:?}", mesh.positions);
    assert_eq!(plugin().describe()["geometry"], json!(["spin"]));
    let other = across(json!({"call": "geometry", "name": "other", "object": ids[0].to_hex(), "objects": sent(&world)}));
    assert!(guest::failure(&other).is_some_and(|e| e.contains("other")));
    let missing = across(json!({"call": "geometry", "name": "spin", "object": ids[2].to_hex(), "objects": sent(&world)}));
    assert!(guest::failure(&missing).is_some_and(|e| e.contains("no Spin")), "an object without the component: {missing}");
}
