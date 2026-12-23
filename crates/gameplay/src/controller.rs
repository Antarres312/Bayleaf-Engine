//! Player Control: the player steers a Character with the project's input actions.
//!
//! A following camera keeps its own heading, turned by the look actions; walking directions come
//! from that heading, so walking sideways goes sideways instead of circling the camera. An object
//! with a Character 2D walks along X and jumps along Y, and the camera slides with it.

use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, DVec3, EulerRot, Vec3};
use bayleaf_scene::Scene;
use bayleaf_scene::components::{CameraFollow, CharacterBody, CharacterBody2d, PlayerControl, Transform};

/// The actions Player Control reads.
pub const MOVE_FORWARD: &str = "MoveForward";
pub const MOVE_BACK: &str = "MoveBack";
pub const MOVE_LEFT: &str = "MoveLeft";
pub const MOVE_RIGHT: &str = "MoveRight";
pub const JUMP: &str = "Jump";
/// The actions that turn a following camera.
pub const LOOK_LEFT: &str = "LookLeft";
pub const LOOK_RIGHT: &str = "LookRight";

/// Degrees a second a look action held all the way turns the camera.
pub const LOOK_SPEED: f32 = 150.0;
/// Degrees the camera turns as the pointer crosses half the game view (one pointer unit).
pub const MOUSE_LOOK: f32 = 90.0;
/// How quickly a character turns to face its walk: the share of the turn left that it makes is
/// `1 - e^(-TURN_RATE * dt)`.
pub const TURN_RATE: f32 = 12.0;

/// What Player Control asks of one object this step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Command {
    pub object: StableId,
    /// Walking velocity, world units per second.
    pub walk: [f32; 3],
    /// Jump with this upward speed.
    pub jump: Option<f32>,
    /// Turn about Y to this angle in degrees (on its way to face where it walks).
    pub facing: Option<f32>,
}

/// Which kind of Character an object has, if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    Ground,
    Flat,
}

/// The Character Player Control moves on `object`: a Character, or a Character 2D (which wins
/// when it has both).
pub fn body(scene: &Scene, object: StableId) -> Option<Body> {
    if scene.get::<CharacterBody2d>(object).is_some() { Some(Body::Flat) } else { scene.get::<CharacterBody>(object).map(|_| Body::Ground) }
}

/// Commands for every object switched on with Player Control. `value` gives an action's value (0 to 1) for an
/// object and `pressed` whether it went down this step: each player may read its own Input Map.
/// `heading` is the following camera's (degrees about Y, 0 looking down -Z); without one,
/// directions follow where the scene's first camera looks, flattened onto the ground, and without
/// a camera forward is -Z. `dt` paces the turn to face the walk.
pub fn drive(scene: &Scene, heading: Option<f32>, dt: f32, value: &dyn Fn(StableId, &str) -> f32, pressed: &dyn Fn(StableId, &str) -> bool) -> Vec<Command> {
    // Asked each step, as is `followed`: a scene without Player Controls is not walked.
    if !scene.any_has::<PlayerControl>() {
        return Vec::new();
    }
    let forward = heading.map_or_else(|| camera_forward(scene), heading_forward);
    let right = Vec3::new(-forward.z, 0.0, forward.x);
    scene
        .active_world_matrices()
        .into_iter()
        .filter_map(|(id, _)| {
            let control = scene.get::<PlayerControl>(id)?;
            let (x, z) = (value(id, MOVE_RIGHT) - value(id, MOVE_LEFT), value(id, MOVE_FORWARD) - value(id, MOVE_BACK));
            let jump = pressed(id, JUMP).then_some(control.jump_speed);
            if body(scene, id) == Some(Body::Flat) {
                // In a 2D world left and right walk along X; jumping goes up Y.
                return Some(Command { object: id, walk: [x.clamp(-1.0, 1.0) * control.speed, 0.0, 0.0], jump, facing: None });
            }
            let mut direction = right * x + forward * z;
            if direction.length() > 1.0 {
                direction = direction.normalize();
            }
            let walk = (direction * control.speed).to_array();
            let facing = (control.turn_to_move && direction.length_squared() > 1e-4).then(|| {
                let target = (-direction.x).atan2(-direction.z).to_degrees();
                let now = scene.get::<Transform>(id).map_or(target, |t| t.rotation[1]);
                turned_toward(now, target, dt)
            });
            Some(Command { object: id, walk, jump, facing })
        })
        .collect()
}

/// `now` turned part of the way to `target` (degrees), the short way round.
fn turned_toward(now: f32, target: f32, dt: f32) -> f32 {
    let left = (target - now + 180.0).rem_euclid(360.0) - 180.0;
    let share = 1.0 - (-TURN_RATE * dt.max(0.0)).exp();
    let turned = now + left * share;
    if turned.is_finite() { turned } else { target }
}

/// The ground direction a heading looks along (unit length).
fn heading_forward(heading: f32) -> Vec3 {
    let h = heading.to_radians();
    Vec3::new(-h.sin(), 0.0, -h.cos())
}

/// Where the scene's first camera switched on (not one drawing into a Camera Picture) looks, on the ground plane (unit length).
fn camera_forward(scene: &Scene) -> Vec3 {
    let world = scene.active_world_matrices().into_iter().find(|(id, _)| bayleaf_scene::components::screen_camera(scene, *id)).map(|(_, m)| m);
    let forward = world.map_or(DVec3::NEG_Z, |m| m.transform_vector3(DVec3::NEG_Z)).as_vec3();
    Vec3::new(forward.x, 0.0, forward.z).try_normalize().unwrap_or(Vec3::NEG_Z)
}

/// The first object switched on with Player Control set to have the camera follow it.
pub fn followed(scene: &Scene) -> Option<StableId> {
    if !scene.any_has::<PlayerControl>() {
        return None;
    }
    scene.active_world_matrices().into_iter().map(|(id, _)| id).find(|id| scene.get::<PlayerControl>(*id).is_some_and(|c| c.camera == CameraFollow::Follow))
}

/// The heading a following camera starts with: looking from where the scene's first camera is
/// toward the followed object, or where that camera looks when it stands right above it.
pub fn start_heading(scene: &Scene) -> f32 {
    let all = scene.active_world_matrices();
    let camera = all.iter().find(|(id, _)| bayleaf_scene::components::screen_camera(scene, *id)).map(|(_, m)| *m);
    let target = followed(scene).and_then(|id| all.iter().find(|(o, _)| *o == id)).map(|(_, m)| m.w_axis.truncate());
    let away = match (camera, target) {
        (Some(camera), Some(target)) => Some(camera.w_axis.truncate() - target),
        _ => None,
    }
    .filter(|a| a.x.hypot(a.z) > 1e-6);
    let forward = camera_forward(scene);
    let degrees = match away {
        Some(away) => away.x.atan2(away.z).to_degrees() as f32,
        None => (-forward.x).atan2(-forward.z).to_degrees(),
    };
    if degrees.is_finite() { degrees } else { 0.0 }
}

/// A heading turned by look actions this step: `held` is how far LookLeft is pressed less
/// LookRight (keys and sticks, which turn at a rate), `moved` how far the pointer went by LookLeft
/// less LookRight (which turns at once). Kept within -180 to 180.
pub fn look(heading: f32, held: f32, moved: f32, dt: f32) -> f32 {
    let turned = heading + held.clamp(-1.0, 1.0) * LOOK_SPEED * dt.max(0.0) + moved * MOUSE_LOOK;
    if turned.is_finite() { (turned + 180.0).rem_euclid(360.0) - 180.0 } else { heading }
}

/// The scene's first camera, moved to trail the first object with Player Control set to follow:
/// behind it along `heading`, `cameraDistance` away on the ground and `cameraHeight` up, looking at
/// the object. One following a Character 2D slides with it across X and Y and keeps its depth and
/// turn. `None` when nothing follows or there is no camera (or the camera has a parent).
pub fn follow_camera(scene: &Scene, heading: f32) -> Option<(StableId, Transform)> {
    let target_id = followed(scene)?;
    let control = scene.get::<PlayerControl>(target_id)?.clone();
    let target = scene.world_matrix(target_id)?.w_axis.truncate();
    let camera = scene.active_world_matrices().into_iter().map(|(id, _)| id).find(|id| bayleaf_scene::components::screen_camera(scene, *id))?;
    if scene.parent(camera).is_some() {
        return None;
    }
    let now = scene.get::<Transform>(camera).cloned().unwrap_or_default();
    if body(scene, target_id) == Some(Body::Flat) {
        let position = [target.x, target.y, now.position[2]];
        let transform = Transform { position, ..now };
        return transform.is_finite().then_some((camera, transform));
    }
    let h = f64::from(heading).to_radians();
    let behind = DVec3::new(h.sin(), 0.0, h.cos());
    let eye = target + behind * f64::from(control.camera_distance) + DVec3::Y * f64::from(control.camera_height);
    let look = DMat4::look_at_rh(eye, target, DVec3::Y).inverse();
    let (_, rotation, _) = look.to_scale_rotation_translation();
    let (rx, ry, rz) = rotation.to_euler(EulerRot::XYZ);
    let transform = Transform { position: eye.to_array(), rotation: [rx, ry, rz].map(|a| a.to_degrees() as f32), scale: now.scale };
    transform.is_finite().then_some((camera, transform))
}

#[cfg(test)]
mod tests {
    use super::{drive, follow_camera, look, start_heading};
    use bayleaf_core::math::DVec3;
    use bayleaf_scene::Scene;
    use bayleaf_scene::components::Transform;
    use serde_json::json;

    fn scene_with_camera(camera_rotation_y: f32) -> (Scene, bayleaf_core::StableId) {
        let mut scene = Scene::new();
        let hero = scene.create_object(None, "Hero").unwrap();
        scene.add_component(hero, "playerControl").unwrap();
        let camera = scene.create_object(None, "Camera").unwrap();
        scene.add_component(camera, "camera").unwrap();
        scene.set_component(camera, "camera", json!({"projection": "perspective", "fov": 60, "size": 5, "near": 0.1, "far": 100})).unwrap();
        scene.set(camera, Transform { position: [0.0, 3.0, 6.0], rotation: [0.0, camera_rotation_y, 0.0], scale: [1.0; 3] }).unwrap();
        (scene, hero)
    }

    fn held(names: &'static [&'static str]) -> impl Fn(bayleaf_core::StableId, &str) -> f32 {
        move |_, name| if names.contains(&name) { 1.0 } else { 0.0 }
    }

    #[test]
    fn forward_follows_the_camera_and_the_hero_turns_to_walk() {
        let (scene, hero) = scene_with_camera(0.0);
        let commands = drive(&scene, None, 1.0, &held(&["MoveForward"]), &|_, _| false);
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].object, hero);
        assert!(commands[0].walk[2] < -4.9, "the camera looks down -Z, so forward is -Z at 5 m/s: {:?}", commands[0].walk);
        assert!(commands[0].facing.unwrap().abs() < 1e-3, "facing -Z is no turn");
        assert!(commands[0].jump.is_none());

        // The camera turned 90° to the left looks down -X; forward goes there too.
        let (scene, _) = scene_with_camera(90.0);
        let commands = drive(&scene, None, 1.0, &held(&["MoveForward"]), &|_, name| name == "Jump");
        assert!(commands[0].walk[0] < -4.9, "{:?}", commands[0].walk);
        assert_eq!(commands[0].jump, Some(5.0));
        let w = drive(&scene, None, 1.0, &held(&["MoveForward", "MoveRight"]), &|_, _| false)[0].walk;
        assert!(((w[0] * w[0] + w[2] * w[2]).sqrt() - 5.0).abs() < 1e-3, "diagonals are not faster: {w:?}");
    }

    #[test]
    fn sideways_walks_across_the_heading_and_the_turn_to_face_it_is_gradual() {
        // The heading wins over where the camera happens to look (down -X here): 0° looks down -Z.
        let (scene, _) = scene_with_camera(90.0);
        let right = drive(&scene, Some(0.0), 1.0 / 60.0, &held(&["MoveRight"]), &|_, _| false)[0];
        let forward = drive(&scene, Some(0.0), 1.0 / 60.0, &held(&["MoveForward"]), &|_, _| false)[0];
        let (r, f) = (DVec3::from(right.walk.map(f64::from)), DVec3::from(forward.walk.map(f64::from)));
        assert!(f.z < -4.9, "forward is down the heading: {f:?}");
        assert!(r.dot(f).abs() < 1e-3 && r.length() > 4.9, "right is across it: {r:?}");
        assert!(r.cross(f).y > 0.0, "and to the right of it, not the left: {r:?}");
        // Facing turns toward the walk a little each step, never past it.
        let facing = right.facing.unwrap();
        let target = (-r.x).atan2(-r.z).to_degrees() as f32;
        assert!(facing.abs() > 1e-3 && facing.abs() < target.abs(), "{facing} on the way from 0 to {target}");
        let longer = drive(&scene, Some(0.0), 0.5, &held(&["MoveRight"]), &|_, _| false)[0].facing.unwrap();
        assert!(longer.abs() > facing.abs() && longer.abs() <= target.abs() + 1e-3, "a longer step turns further: {longer}");
    }

    #[test]
    fn the_camera_trails_the_hero_along_its_heading_and_looks_at_it() {
        let (mut scene, hero) = scene_with_camera(0.0);
        scene.set(hero, Transform { position: [10.0, 0.0, -20.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
        let heading = start_heading(&scene);
        let hero_at = DVec3::new(10.0, 0.0, -20.0);
        let place = |scene: &mut Scene, heading| {
            let (camera, placed) = follow_camera(scene, heading).unwrap();
            scene.set(camera, placed.clone()).unwrap();
            let eye = DVec3::from(placed.position);
            let looks = scene.world_matrix(camera).unwrap().transform_vector3(DVec3::NEG_Z).normalize();
            (eye, looks)
        };
        let (eye, looks) = place(&mut scene, heading);
        let flat = DVec3::new(eye.x - hero_at.x, 0.0, eye.z - hero_at.z).length();
        assert!((flat - 6.0).abs() < 1e-6 && (eye.y - 3.0).abs() < 1e-6, "6 m away and 3 m up: {eye:?}");
        assert!(looks.dot((hero_at - eye).normalize()) > 0.999, "it looks at the hero");
        let first = eye;
        // The hero walking sideways does not swing the camera round: it keeps its heading.
        scene.set(hero, Transform { position: [14.0, 0.0, -20.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
        let (eye, _) = place(&mut scene, heading);
        assert!(((eye - first) - DVec3::new(4.0, 0.0, 0.0)).length() < 1e-6, "it slid along with the hero: {eye:?} from {first:?}");
        // Looking left turns the heading, and the camera goes round with it.
        let turned = look(heading, 1.0, 0.0, 0.5);
        assert!(turned > heading, "left turns the heading up: {turned} from {heading}");
        let (eye, looks) = place(&mut scene, turned);
        assert!(looks.dot((DVec3::new(14.0, 0.0, -20.0) - eye).normalize()) > 0.999, "it still looks at the hero");
        assert!(look(heading, 0.0, -0.5, 0.0) < heading, "pointer movement to the right turns it the other way");
        assert!(look(179.0, 1.0, 0.0, 1.0) < 0.0, "it stays within half a turn either way");
    }

    #[test]
    fn a_character_2d_walks_along_x_jumps_and_the_camera_slides_with_it() {
        let (mut scene, hero) = scene_with_camera(0.0);
        scene.add_component(hero, "characterBody2d").unwrap();
        scene.set(hero, Transform { position: [3.0, 2.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
        // The heading has no say in 2D: right is +X.
        let c = drive(&scene, Some(90.0), 1.0, &held(&["MoveRight", "MoveForward"]), &|_, name| name == "Jump")[0];
        assert!(c.walk[0] > 4.9 && c.walk[1] == 0.0 && c.walk[2] == 0.0, "{:?}", c.walk);
        assert_eq!(c.jump, Some(5.0));
        assert!(c.facing.is_none(), "it does not turn about Y");
        let left = drive(&scene, None, 1.0, &held(&["MoveLeft"]), &|_, _| false)[0];
        assert!(left.walk[0] < -4.9, "{:?}", left.walk);
        let (_, placed) = follow_camera(&scene, 90.0).unwrap();
        assert_eq!(placed.position, [3.0, 2.0, 6.0], "over the hero, at its own depth");
        assert_eq!(placed.rotation, [0.0; 3], "and not turned");
    }
}
