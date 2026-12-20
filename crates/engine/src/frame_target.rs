//! The Frame Target: an object (a camera, most often) that turns to keep a target in frame. In
//! play mode it catches up over its damping each step; a cutscene's pose in the editor turns it at
//! once.

use bayleaf_core::StableId;
use bayleaf_core::math::{DMat3, DMat4, DQuat, DVec3};
use bayleaf_scene::Scene;
use bayleaf_scene::components::{Camera, FrameTarget, Projection, Transform};

/// How wide a picture framing reckons across with, for a perspective camera (16:9).
const ASPECT: f64 = 16.0 / 9.0;

/// The objects switched on with a Frame Target that names a target.
pub(crate) fn framers(scene: &Scene) -> Vec<StableId> {
    if !scene.any_has::<FrameTarget>() {
        return Vec::new();
    }
    scene
        .active_world_matrices()
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| scene.get::<FrameTarget>(*id).is_some_and(|f| !f.target.trim().is_empty()))
        .collect()
}

/// Turns every Frame Target's object toward its target: by `dt` seconds of catching up, or at once
/// (`None`).
pub(crate) fn aim_all(scene: &mut Scene, dt: Option<f32>) {
    for id in framers(scene) {
        aim(scene, id, dt);
    }
}

/// The first object named `name` (in hierarchy order).
fn named(scene: &Scene, name: &str) -> Option<StableId> {
    scene.world_matrices().into_iter().map(|(id, _)| id).find(|id| scene.name(*id) == Some(name))
}

/// The turn that makes −Z point along `direction` with +Y up, if it is not straight up or down.
fn look_along(direction: DVec3) -> Option<DQuat> {
    let back = -direction.normalize_or_zero();
    let side = DVec3::Y.cross(back).normalize_or_zero();
    if back == DVec3::ZERO || side == DVec3::ZERO {
        return None;
    }
    Some(DQuat::from_mat3(&DMat3::from_cols(side, back.cross(side), back)))
}

/// The turn that puts what lies along `direction` at `framing` on the camera's picture.
fn framed_turn(direction: DVec3, framing: [f32; 2], camera: Option<&Camera>) -> Option<DQuat> {
    let look = look_along(direction)?;
    let Some(camera) = camera.filter(|c| c.projection == Projection::Perspective) else { return Some(look) };
    if framing == [0.0, 0.0] {
        return Some(look);
    }
    // Where the framed point lies seen from the camera, and the turn that brings −Z there.
    let half = (f64::from(camera.fov).to_radians() / 2.0).tan();
    let seen = DVec3::new(f64::from(framing[0]) * half * ASPECT, f64::from(framing[1]) * half, -1.0).normalize();
    let offset = DQuat::from_rotation_arc(DVec3::NEG_Z, seen);
    Some(look * offset.inverse())
}

/// Turns object `id` toward its Frame Target's target, by `dt` seconds of catching up or at once.
pub(crate) fn aim(scene: &mut Scene, id: StableId, dt: Option<f32>) {
    let Some(settings) = scene.get::<FrameTarget>(id).cloned() else { return };
    let Some(target) = named(scene, settings.target.trim()).filter(|t| *t != id) else { return };
    let (Some(world), Some(target_world)) = (scene.world_matrix(id), scene.world_matrix(target)) else { return };
    let (scale, rotation, position) = world.to_scale_rotation_translation();
    let point = target_world.w_axis.truncate() + DVec3::from(settings.offset.map(f64::from));
    let Some(wanted) = framed_turn(point - position, settings.framing, scene.get::<Camera>(id)) else { return };
    let turn = match dt {
        Some(dt) if settings.damping > 0.0 => {
            // Most of the way (95%) in `damping` seconds.
            let amount = 1.0 - (-3.0 * f64::from(dt) / f64::from(settings.damping)).exp();
            rotation.slerp(wanted, amount.clamp(0.0, 1.0))
        }
        _ => wanted,
    };
    let placed = DMat4::from_scale_rotation_translation(scale, turn, position);
    let local = match scene.parent(id).and_then(|p| scene.world_matrix(p)) {
        Some(parent) if parent.determinant().abs() > 1e-12 => parent.inverse() * placed,
        _ => placed,
    };
    let Some(current) = scene.get::<Transform>(id).cloned() else { return };
    let turned = Transform::from_matrix(local);
    let _ = scene.set(id, Transform { position: current.position, scale: current.scale, ..turned });
}

#[cfg(test)]
mod tests {
    use bayleaf_scene::Scene;
    use bayleaf_scene::components::{Camera, FrameTarget, Transform};

    use super::*;

    fn forward(scene: &Scene, id: StableId) -> DVec3 {
        let world = scene.world_matrix(id).unwrap();
        world.transform_vector3(DVec3::NEG_Z).normalize()
    }

    #[test]
    fn a_framer_turns_toward_its_target_at_once_or_catching_up() {
        let mut scene = Scene::new();
        let hero = scene.create_object(None, "Hero").unwrap();
        scene.set(hero, Transform { position: [10.0, 0.0, 0.0], ..Transform::default() }).unwrap();
        let camera = scene.create_object(None, "Camera").unwrap();
        scene.set(camera, Camera::default()).unwrap();
        scene.set(camera, FrameTarget { target: "Hero".to_owned(), damping: 1.0, ..FrameTarget::default() }).unwrap();
        aim(&mut scene, camera, Some(0.05));
        let partly = forward(&scene, camera).dot(DVec3::X);
        assert!(partly > 0.0 && partly < 0.99, "damped, it turns part of the way at first: {partly}");
        aim_all(&mut scene, None);
        assert!(forward(&scene, camera).dot(DVec3::X) > 0.999, "at once it looks straight at the target");
        // Framed on the left of the picture, the target lies left of where the camera looks.
        scene.set(camera, FrameTarget { target: "Hero".to_owned(), framing: [-0.5, 0.0], damping: 0.0, ..FrameTarget::default() }).unwrap();
        aim(&mut scene, camera, Some(0.1));
        let look = forward(&scene, camera);
        assert!(look.dot(DVec3::X) < 0.99, "it no longer looks straight at the target");
        assert!(look.cross(DVec3::X).y > 0.0, "the target is to the camera's left");
    }
}
