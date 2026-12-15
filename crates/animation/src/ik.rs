//! Inverse kinematics on a pose: a limb of two joints reaching for a place (a leg putting its foot
//! on the ground, an arm putting its hand on a target), a joint turned by a turn of the model (a
//! foot laid flat on a slope), a joint moved (the hips lowered so both feet reach), and joints posed
//! by where they stand in the model (bodies of a skeleton that has fallen limp).
//!
//! Everything here is in the model's own space before its import scale and axes (what
//! [`Skeleton::world`] gives); callers move places and directions into it from the world. The
//! two-joint reach is solved exactly by the triangle its two bones and the line to the place make:
//! the upper joint turns so the middle joint lands on that triangle, bent toward the pole, and the
//! middle joint turns so the end lands on the place, or as near as the bones reach.

use bayleaf_assets::skeleton::{Pose, Skeleton, Transform};
use bayleaf_core::math::{Mat4, Quat, Vec3};

/// Lengths and distances shorter than this count as none.
const TINY: f32 = 1e-5;

/// The node's place in the model, in `world` (from [`Skeleton::world`]).
fn place(world: &[Mat4], node: usize) -> Vec3 {
    world.get(node).map_or(Vec3::ZERO, |m| m.w_axis.truncate())
}

/// The turn of the node's parent in the model; none for a node without one.
fn parent_turn(skeleton: &Skeleton, world: &[Mat4], node: usize) -> Quat {
    let parent = skeleton.nodes.get(node).and_then(|n| n.parent);
    parent.and_then(|p| world.get(p)).map_or(Quat::IDENTITY, |m| m.to_scale_rotation_translation().1.normalize())
}

/// Turns `node` by `by`, a turn in the model's space about the node's own place; the nodes under it
/// turn with it.
pub fn turn_in_model(skeleton: &Skeleton, pose: &mut Pose, node: usize, by: Quat) {
    let world = skeleton.world(pose);
    let parent = parent_turn(skeleton, &world, node);
    let Some(local) = pose.locals.get_mut(node) else { return };
    let turned = (parent.inverse() * by * parent * local.rotation).normalize();
    if turned.is_finite() {
        local.rotation = turned;
    }
}

/// Moves `node` by `by`, a move in the model's space; the nodes under it move with it.
pub fn move_in_model(skeleton: &Skeleton, pose: &mut Pose, node: usize, by: Vec3) {
    let world = skeleton.world(pose);
    let parent = skeleton.nodes.get(node).and_then(|n| n.parent).and_then(|p| world.get(p)).copied().unwrap_or(Mat4::IDENTITY);
    let into_parent = parent.inverse();
    if !into_parent.is_finite() {
        return;
    }
    let moved = into_parent.transform_vector3(by);
    if let Some(local) = pose.locals.get_mut(node)
        && moved.is_finite()
    {
        local.translation += moved;
    }
}

/// Turns `node` by `weight` (0 to 1) of the turn that takes direction `from` to direction `to`,
/// both in the model's space: a foot's up turned to the ground's normal.
pub fn face(skeleton: &Skeleton, pose: &mut Pose, node: usize, from: Vec3, to: Vec3, weight: f32) {
    let (Some(from), Some(to)) = (from.try_normalize(), to.try_normalize()) else { return };
    let by = Quat::IDENTITY.slerp(Quat::from_rotation_arc(from, to), weight.clamp(0.0, 1.0));
    turn_in_model(skeleton, pose, node, by);
}

/// Bends the two joints above `end` (its parent, the middle joint, and that one's parent, the top)
/// so that `end` reaches `target`, or as near as the bones reach, with the middle joint bending
/// toward `pole` (a direction: the way a knee or elbow points), by `weight` from 0 (as posed) to 1
/// (reaching). Places and directions are in the model's space. False when `end` has no two
/// joints above it or its bones have no length; the pose is then unchanged.
pub fn reach(skeleton: &Skeleton, pose: &mut Pose, end: usize, target: Vec3, pole: Vec3, weight: f32) -> bool {
    let weight = if weight.is_finite() { weight.clamp(0.0, 1.0) } else { 0.0 };
    let parent = |n: usize| skeleton.nodes.get(n).and_then(|n| n.parent);
    let (Some(mid), true) = (parent(end), target.is_finite() && pole.is_finite()) else { return false };
    let Some(top) = parent(mid) else { return false };
    let (Some(top_before), Some(mid_before)) = (pose.locals.get(top).copied(), pose.locals.get(mid).copied()) else { return false };
    let world = skeleton.world(pose);
    let (a, b, c) = (place(&world, top), place(&world, mid), place(&world, end));
    let (upper, lower) = ((b - a).length(), (c - b).length());
    let to_target = target - a;
    let Some(along) = to_target.try_normalize() else { return false };
    if upper < TINY || lower < TINY || weight <= 0.0 {
        return false;
    }
    // As far as the bones reach, and no nearer than their difference.
    let distance = to_target.length().clamp((upper - lower).abs() + TINY, upper + lower - TINY);
    // The plane it bends in: along the line to the place and toward the pole, else as it bends now.
    let off = |v: Vec3| v - along * v.dot(along);
    let bend = off(pole).try_normalize().or_else(|| off(b - a).try_normalize()).unwrap_or_else(|| along.any_orthonormal_vector());
    let cos = ((upper * upper + distance * distance - lower * lower) / (2.0 * upper * distance)).clamp(-1.0, 1.0);
    let sin = (1.0 - cos * cos).max(0.0).sqrt();
    let knee = a + along * (upper * cos) + bend * (upper * sin);
    if let (Some(now), Some(wanted)) = ((b - a).try_normalize(), (knee - a).try_normalize()) {
        turn_in_model(skeleton, pose, top, Quat::from_rotation_arc(now, wanted));
    }
    let world = skeleton.world(pose);
    let (b, c) = (place(&world, mid), place(&world, end));
    let goal = a + along * distance;
    if let (Some(now), Some(wanted)) = ((c - b).try_normalize(), (goal - b).try_normalize()) {
        turn_in_model(skeleton, pose, mid, Quat::from_rotation_arc(now, wanted));
    }
    if weight < 1.0 {
        for (node, before) in [(top, top_before), (mid, mid_before)] {
            if let Some(local) = pose.locals.get_mut(node) {
                *local = before.mix(local, weight);
            }
        }
    }
    true
}

/// Poses the nodes `placed` names so each stands where its matrix puts it in the model (before the
/// import scale and axes): each one's place against its parent is worked out again. Nodes not
/// named keep their place against their parents, so they follow.
pub fn pose_by_places(skeleton: &Skeleton, pose: &mut Pose, placed: &[(usize, Mat4)]) {
    let mut world = vec![Mat4::IDENTITY; skeleton.nodes.len()];
    for &i in &skeleton.order {
        let parent = skeleton.nodes.get(i).and_then(|n| n.parent).and_then(|p| world.get(p)).copied().unwrap_or(Mat4::IDENTITY);
        let own = match placed.iter().find(|(n, _)| *n == i) {
            Some((_, at)) => {
                let local = parent.inverse() * *at;
                let (scale, rotation, translation) = local.to_scale_rotation_translation();
                if let Some(slot) = pose.locals.get_mut(i)
                    && local.is_finite()
                {
                    *slot = Transform { translation, rotation: rotation.normalize(), scale };
                }
                *at
            }
            None => parent * pose.locals.get(i).map_or(Mat4::IDENTITY, Transform::matrix),
        };
        if let Some(slot) = world.get_mut(i) {
            *slot = own;
        }
    }
}
