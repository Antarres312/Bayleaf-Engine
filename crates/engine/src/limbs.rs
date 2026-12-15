//! Limbs and bodies of an animated model in play mode (`docs/animation.md`): after an object's
//! player poses it, its Inverse Kinematics bends limbs (feet onto the ground below, hands onto
//! objects) and its Skeleton Bodies follow the pose, kinematic; once they are limp, they pose it
//! instead. Also the commands that make a model's bodies, turn them limp and change a limb.

use bayleaf_animation::ik;
use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, DVec3, Mat4, Quat, Vec3};
use bayleaf_render::assets::skeleton::{Pose, Skeleton};
use bayleaf_scene::Scene;
use bayleaf_scene::components::{
    BodyKind, BoneBody, Collider, ColliderShape, InverseKinematics, Joint, JointKind, LimbGoal, RigidBody, SkeletonBodies, Transform,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// Longest joint or object name, in bytes.
const MAX_NAME: usize = 256;
/// A bone shorter than this share of the model's longest one gets no body (fingers, toes).
const SHORTEST_BONE: f32 = 0.1;
/// How far a limp skeleton's ball joints turn each way, in degrees, at a joint its name says
/// nothing of.
const BALL_LIMIT: f32 = 40.0;
/// The most a body's joint may turn each way, in degrees.
const MOST_LIMIT: f32 = 180.0;

/// How far a body's ball joint turns each way, in degrees, as its joint's name says what it is:
/// the spine little, the neck and the wrists and ankles a little more, knees and elbows more, the
/// hips and shoulders most; [`BALL_LIMIT`] when the name says nothing. A starting point, changed
/// per joint in the Inspector or by `skeleton.bodies.limit.set`.
fn limit_by_name(joint: &str) -> f32 {
    let name: String = joint.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if any(&["head", "neck"]) {
        30.0
    } else if any(&["spine", "chest", "torso", "pelvis"]) {
        20.0
    } else if any(&["hand", "wrist", "foot", "ankle", "toe", "finger", "thumb"]) {
        30.0
    } else if any(&["forearm", "lowerarm", "elbow", "lowerleg", "shin", "calf", "knee"]) {
        50.0
    } else if any(&["upperarm", "shoulder", "clavicle", "arm"]) {
        80.0
    } else if any(&["upperleg", "thigh", "leg"]) {
        60.0
    } else {
        BALL_LIMIT
    }
}

/// What a body's joint keeps of its own: whether it is limited, and how far it turns.
#[derive(Clone, Copy)]
struct Limits {
    limited: bool,
    lower: f32,
    upper: f32,
}

/// The limits of the joints of object `id`'s skeleton bodies, by their joint's name.
fn kept_limits(scene: &Scene, id: StableId) -> std::collections::HashMap<String, Limits> {
    scene
        .children(Some(id))
        .iter()
        .filter_map(|c| {
            let joint = scene.get::<Joint>(*c)?;
            Some((scene.get::<BoneBody>(*c)?.joint.clone(), Limits { limited: joint.limited, lower: joint.lower, upper: joint.upper }))
        })
        .collect()
}

/// The first object other than `skip` called `name`, parents before children.
fn named(scene: &Scene, name: &str, skip: StableId) -> Option<StableId> {
    let mut stack: Vec<StableId> = scene.children(None).iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        if id != skip && scene.name(id) == Some(name) {
            return Some(id);
        }
        stack.extend(scene.children(Some(id)).iter().rev().copied());
    }
    None
}

/// The children of `id` that are bodies of its model's joints, each with its joint's node.
fn bone_bodies(scene: &Scene, id: StableId, skeleton: &Skeleton) -> Vec<(StableId, usize)> {
    scene.children(Some(id)).iter().filter_map(|c| Some((*c, skeleton.node_named(&scene.get::<BoneBody>(*c)?.joint)?))).collect()
}

/// The bone from `node` to the joint below it that its body spans: the farthest of its children
/// among `bones` (all its children when `bones` is empty); `None` for a joint with none.
fn bone_end(skeleton: &Skeleton, node: usize, bones: &[usize]) -> Option<usize> {
    let rest = skeleton.rest_pose();
    let length = |c: usize| rest.locals.get(c).map_or(0.0, |t| t.translation.length());
    (0..skeleton.nodes.len())
        .filter(|c| skeleton.nodes.get(*c).and_then(|n| n.parent) == Some(node) && (bones.is_empty() || bones.contains(c)))
        .max_by(|a, b| length(*a).total_cmp(&length(*b)))
}

/// The turn from `node`'s own axes to its body's, whose Y runs along the bone to `end`.
fn body_turn(skeleton: &Skeleton, end: Option<usize>) -> Quat {
    end.and_then(|e| skeleton.nodes.get(e)).and_then(|n| n.translation.try_normalize()).map_or(Quat::IDENTITY, |along| Quat::from_rotation_arc(Vec3::Y, along))
}

/// The joints of the skeleton that each get a body, with the joint below each that its bone runs
/// to: of the skin's joints and every node under them (else of every node), each whose bone is at
/// least [`SHORTEST_BONE`] of the longest.
fn bones(skeleton: &Skeleton) -> Vec<(usize, usize)> {
    let bound: Vec<usize> = skeleton.bindings.iter().map(|b| b.node).collect();
    // Up through at most every node, so a loop of parents in a broken file ends.
    let under_bound = |n: usize| {
        let mut at = Some(n);
        for _ in 0..=skeleton.nodes.len() {
            match at {
                Some(a) if bound.contains(&a) => return true,
                Some(a) => at = skeleton.nodes.get(a).and_then(|node| node.parent),
                None => return false,
            }
        }
        false
    };
    let mut joints: Vec<usize> = (0..skeleton.nodes.len()).filter(|n| under_bound(*n)).collect();
    if joints.is_empty() {
        joints = (0..skeleton.nodes.len()).collect();
    }
    let world = skeleton.world(&skeleton.rest_pose());
    let at = |n: usize| (skeleton.root * world.get(n).copied().unwrap_or(Mat4::IDENTITY)).w_axis.truncate();
    let spans: Vec<(usize, usize, f32)> =
        skeleton.order.iter().filter(|n| joints.contains(n)).filter_map(|&n| bone_end(skeleton, n, &joints).map(|e| (n, e, at(n).distance(at(e))))).collect();
    let longest = spans.iter().map(|s| s.2).fold(0.0f32, f32::max);
    spans.into_iter().filter(|s| longest > 0.0 && s.2 >= longest * SHORTEST_BONE).map(|(n, e, _)| (n, e)).collect()
}

/// Where the body of `node` stands in the object's own space when the model is posed by `world`
/// (from [`Skeleton::world`]): at the joint, its Y along the bone. No scale.
fn body_place(skeleton: &Skeleton, world: &[Mat4], node: usize, turn: Quat) -> DMat4 {
    let (_, rotation, translation) = (skeleton.root * world.get(node).copied().unwrap_or(Mat4::IDENTITY)).to_scale_rotation_translation();
    DMat4::from_rotation_translation((rotation * turn).normalize().as_dquat(), translation.as_dvec3())
}

/// Re-poses object `id` after its player stepped in play mode: the bodies of a limp skeleton pose
/// it; otherwise its Inverse Kinematics bends its limbs and its skeleton's bodies follow the pose.
pub(crate) fn after_step(session: &mut Session, id: StableId) {
    if !session.is_playing() {
        return;
    }
    let has_limbs = session.scene.get::<InverseKinematics>(id).is_some_and(|k| k.limbs.iter().any(|l| l.weight > 0.0));
    let limp = session.scene.get::<SkeletonBodies>(id).map(|b| b.limp);
    if !has_limbs && limp.is_none() {
        return;
    }
    let Some((skeleton, mut pose)) = crate::animation::posed_now(session, id) else { return };
    let bodies = if limp.is_some() { bone_bodies(&session.scene, id, &skeleton) } else { Vec::new() };
    let limp = limp.unwrap_or(false) && !bodies.is_empty();
    let changed = if limp {
        follow_bodies(session, id, &skeleton, &bodies);
        pose_from_bodies(&session.scene, &skeleton, &mut pose, &bodies)
    } else {
        match session.scene.get::<InverseKinematics>(id).cloned() {
            Some(limbs) if has_limbs => bend(session, id, &skeleton, &mut pose, &limbs),
            _ => false,
        }
    };
    if changed {
        crate::animation::show_pose(session, id, &skeleton, &pose);
    }
    if bodies.is_empty() {
        return;
    }
    let all = bones(&skeleton);
    let world = skeleton.world(&pose);
    for (body, node) in bodies {
        let wanted = if limp { BodyKind::Dynamic } else { BodyKind::Kinematic };
        if let Some(rigid) = session.scene.get::<RigidBody>(body).filter(|r| r.kind != wanted).cloned() {
            let _ = session.scene.set(body, RigidBody { kind: wanted, ..rigid });
        }
        if limp {
            continue;
        }
        // Kinematic bodies stand where the pose puts their joints, pushing what they meet.
        let end = all.iter().find(|(n, _)| *n == node).map(|(_, e)| *e);
        let place = body_place(&skeleton, &world, node, body_turn(&skeleton, end));
        let Some(own) = session.scene.get::<Transform>(body).cloned() else { continue };
        let mut placed = Transform::from_matrix(place);
        placed.scale = own.scale;
        if placed != own && placed.position.iter().all(|p| p.is_finite()) {
            let _ = session.scene.set(body, placed);
        }
    }
}

/// Moves object `id` along with its limp bodies: across the ground to where its root body (that
/// of the joint nearest the top of the skeleton, the hips) lies, less how far the rest pose stands
/// that joint from the object, and up or down to the ground found under it; its turn stays. The
/// bodies keep their places in the world, so the object and what else it holds follow them, and
/// when it follows its animation again it stands where it fell.
fn follow_bodies(session: &mut Session, id: StableId, skeleton: &Skeleton, bodies: &[(StableId, usize)]) {
    let rank = |node: usize| skeleton.order.iter().position(|n| *n == node).unwrap_or(usize::MAX);
    let Some(&(root, node)) = bodies.iter().min_by_key(|(_, n)| rank(*n)) else { return };
    let scene = &session.scene;
    let (Some(object), Some(lying)) = (scene.world_matrix(id), scene.world_matrix(root)) else { return };
    let rest = skeleton.world(&skeleton.rest_pose());
    let stands = (skeleton.root * rest.get(node).copied().unwrap_or(Mat4::IDENTITY)).w_axis.truncate().as_dvec3();
    // Where the root joint would stand at rest, with the object where it is.
    let standing = object.transform_point3(stands);
    let hips = lying.w_axis.truncate();
    let mut moved = DVec3::new(hips.x - standing.x, 0.0, hips.z - standing.z);
    if let Some(ground) = ground_below(session, id, hips) {
        moved.y = ground - object.w_axis.y;
    }
    // Less than a centimetre is left for later, so bodies coming to rest are not moved again.
    if !moved.is_finite() || moved.length_squared() < 1e-4 {
        return;
    }
    let held: Vec<(StableId, DMat4)> =
        scene.children(Some(id)).iter().filter(|c| scene.get::<BoneBody>(**c).is_some()).filter_map(|c| Some((*c, scene.world_matrix(*c)?))).collect();
    let into_parent = scene.parent(id).and_then(|p| scene.world_matrix(p)).map_or(DMat4::IDENTITY, |p| p.inverse());
    let Some(mut own) = scene.get::<Transform>(id).cloned() else { return };
    let by = into_parent.transform_vector3(moved);
    if !by.is_finite() {
        return;
    }
    for (place, step) in own.position.iter_mut().zip(by.to_array()) {
        *place += step;
    }
    if session.scene.set(id, own).is_err() {
        return;
    }
    let Some(into_object) = session.scene.world_matrix(id).map(|w| w.inverse()).filter(DMat4::is_finite) else { return };
    for (body, world) in held {
        let Some(scale) = session.scene.get::<Transform>(body).map(|t| t.scale) else { continue };
        let mut placed = Transform::from_matrix(into_object * world);
        placed.scale = scale;
        if placed.position.iter().all(|p| p.is_finite()) {
            let _ = session.scene.set(body, placed);
        }
    }
}

/// The height of the ground under `point`: where a ray down from it meets a collider (not object
/// `id`'s own, nor its children's) within `GROUND_BELOW`.
#[cfg(feature = "physics")]
fn ground_below(session: &Session, id: StableId, point: DVec3) -> Option<f64> {
    let physics = session.play.as_ref()?.physics.as_ref()?;
    physics
        .raycast_all(point, -DVec3::Y, GROUND_BELOW, bayleaf_physics::Filter::ALL, 8)
        .into_iter()
        .find(|h| h.object != id && !session.scene.is_inside(h.object, id))
        .map(|h| h.point.y)
}

/// Without physics there is no ground to find.
#[cfg(not(feature = "physics"))]
fn ground_below(_: &Session, _: StableId, _: DVec3) -> Option<f64> {
    None
}

/// How far below a limp model's root body its object looks for the ground, in world units.
#[cfg(feature = "physics")]
const GROUND_BELOW: f64 = 4.0;

/// Poses the model as its limp bodies lie: each body's joint where the body is, the joints
/// without bodies following their parents. True when any body was found.
fn pose_from_bodies(scene: &Scene, skeleton: &Skeleton, pose: &mut Pose, bodies: &[(StableId, usize)]) -> bool {
    let all = bones(skeleton);
    let world = skeleton.world(pose);
    let from_object = skeleton.root.inverse();
    if !from_object.is_finite() {
        return false;
    }
    let mut placed = Vec::with_capacity(bodies.len());
    for &(body, node) in bodies {
        let Some(transform) = scene.get::<Transform>(body) else { continue };
        let end = all.iter().find(|(n, _)| *n == node).map(|(_, e)| *e);
        let (_, rotation, translation) = transform.matrix().to_scale_rotation_translation();
        // The joint's own turn, back from the body's, and its size as posed.
        let turn = (rotation.as_quat() * body_turn(skeleton, end).inverse()).normalize();
        let scale = (skeleton.root * world.get(node).copied().unwrap_or(Mat4::IDENTITY)).to_scale_rotation_translation().0;
        let in_object = Mat4::from_scale_rotation_translation(scale, turn, translation.as_vec3());
        placed.push((node, from_object * in_object));
    }
    ik::pose_by_places(skeleton, pose, &placed);
    !placed.is_empty()
}

/// Bends the limbs of `limbs` on object `id`'s `pose`; true when any bent.
fn bend(session: &Session, id: StableId, skeleton: &Skeleton, pose: &mut Pose, limbs: &InverseKinematics) -> bool {
    let Some(object) = session.scene.world_matrix(id) else { return false };
    let model = object * skeleton.root.as_dmat4();
    let into = model.inverse();
    if !into.is_finite() {
        return false;
    }
    let point = |p: DVec3| into.transform_point3(p).as_vec3();
    let direction = |v: DVec3| into.transform_vector3(v).as_vec3();
    let from_object = skeleton.root.inverse();
    let up = DVec3::Y;
    let world = skeleton.world(pose);
    let at = |node: usize| model.transform_point3(world.get(node).map_or(Vec3::ZERO, |m| m.w_axis.truncate()).as_dvec3());
    // Where each limb reaches, and the ground's normal under a foot.
    let mut plans: Vec<(usize, DVec3, Option<DVec3>, f32, Vec3)> = Vec::new();
    for limb in limbs.limbs.iter().filter(|l| l.weight > 0.0) {
        let Some(node) = skeleton.node_named(&limb.joint) else { continue };
        let pole = from_object.transform_vector3(Vec3::from(limb.pole));
        match limb.goal {
            LimbGoal::Ground => {
                let foot = at(node);
                // How high the animation lifts the foot over the object's own ground.
                let lift = (foot - object.w_axis.truncate()).dot(up);
                if let Some((ground, normal)) = ground_under(session, id, foot, lift, f64::from(limbs.ground_search)) {
                    plans.push((node, ground + up * lift.max(0.0), Some(normal), limb.weight, pole));
                }
            }
            LimbGoal::Object => {
                let Some(target) = named(&session.scene, limb.target.trim(), id).and_then(|t| session.scene.world_matrix(t)) else { continue };
                plans.push((node, target.w_axis.truncate(), None, limb.weight, pole));
            }
        }
    }
    if plans.is_empty() {
        return false;
    }
    // The hips go down as far as the lowest foot needs, so it reaches its ground.
    if let Some(hips) = skeleton.node_named(&limbs.hips) {
        let drop = plans.iter().filter(|p| p.2.is_some()).map(|p| (p.1 - at(p.0)).dot(up) * f64::from(p.3)).fold(0.0f64, f64::min);
        if drop < 0.0 {
            ik::move_in_model(skeleton, pose, hips, direction(up * drop));
        }
    }
    let mut bent = false;
    for (node, target, normal, weight, pole) in plans {
        bent |= ik::reach(skeleton, pose, node, point(target), pole, weight);
        if let Some(normal) = normal {
            ik::face(skeleton, pose, node, direction(up), direction(normal), weight);
            bent = true;
        }
    }
    bent
}

/// The ground under a foot at `foot` that the animation lifts `lift` over the object's own ground:
/// where a ray from `search` above it meets a collider (not the object's own, nor its children's)
/// within `search` below its own ground, and the collider's normal there.
#[cfg(feature = "physics")]
fn ground_under(session: &Session, id: StableId, foot: DVec3, lift: f64, search: f64) -> Option<(DVec3, DVec3)> {
    let physics = session.play.as_ref()?.physics.as_ref()?;
    let from = foot + DVec3::Y * search;
    let length = 2.0 * search + lift.max(0.0);
    physics
        .raycast_all(from, -DVec3::Y, length, bayleaf_physics::Filter::ALL, 8)
        .into_iter()
        .find(|h| h.object != id && !session.scene.is_inside(h.object, id))
        .map(|h| (h.point, h.normal))
}

/// Without physics there is no ground to find.
#[cfg(not(feature = "physics"))]
fn ground_under(_: &Session, _: StableId, _: DVec3, _: f64, _: f64) -> Option<(DVec3, DVec3)> {
    None
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec =
        |id, label, params, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates: Mutates::Scene, enabled: always, run };
    vec![
        CommandSpec {
            enabled: crate::not_playing,
            ..spec(
                "skeleton.bodies.make",
                "Make Skeleton Bodies",
                "{id, mass?: kilograms (70), thickness?: each body's width as a share of its bone's length (0.3)}: makes a body for each bone of the object's model, a child object with a Bone Body, a kinematic Rigid Body, a capsule Collider along the bone and a ball Joint to its parent bone's body, in place of the bodies it had; gives the object Skeleton Bodies. Each joint keeps the limits its body had; a new one turns as far each way as its name suggests (spine 20 degrees, neck, head, hands and feet 30, knees and elbows 50, thighs 60, shoulders and arms 80, others 40). Bones shorter than a tenth of the longest get none. One undo step. Returns {ids, count}",
                make,
            )
        },
        spec(
            "skeleton.bodies.limit.set",
            "Set Skeleton Body Limits",
            "{id, joint, lower?: degrees, upper?: degrees, limited?: true/false}: how far the joint of the object's skeleton body for `joint` turns (-180 to 180 degrees, lower at most upper), and whether it stops there. Returns {joint, limited, lower, upper}",
            limit_set,
        ),
        CommandSpec {
            enabled: crate::play::playing,
            ..spec(
                "skeleton.bodies.limp",
                "Set Skeleton Bodies Limp",
                "{id, limp: true/false}: in play mode the object's skeleton bodies fall limp and the model follows them, or follow its animation again, kinematic. Returns the Skeleton Bodies",
                limp_set,
            )
        },
        spec(
            "animation.limb.set",
            "Set Limb",
            "{id, joint, weight?: 0 to 1, target?: an object's name, or \"\"}: changes the limb of the object's Inverse Kinematics that ends at `joint`: how much it reaches, and the object a limb reaching for an object reaches for. Returns the Inverse Kinematics",
            limb_set,
        ),
    ]
}

fn default_mass() -> f32 {
    70.0
}

fn default_thickness() -> f32 {
    0.3
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MakeParams {
    id: StableId,
    #[serde(default = "default_mass")]
    mass: f32,
    #[serde(default = "default_thickness")]
    thickness: f32,
}

fn make(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: MakeParams = parse(params)?;
    if !(p.mass.is_finite() && p.mass > 0.0 && p.mass <= 1.0e5) {
        return Err(CommandError::BadParams("mass must be more than 0 and at most 100000 kilograms".to_owned()));
    }
    if !(p.thickness.is_finite() && (0.01..=2.0).contains(&p.thickness)) {
        return Err(CommandError::BadParams("thickness must be from 0.01 to 2".to_owned()));
    }
    let (_, skeleton) = crate::animation::load_skeleton(session, p.id)?;
    let spans = bones(&skeleton);
    if spans.is_empty() {
        return Err(CommandError::Said(crate::msg!("the model of object {id} has no bones to make bodies for", id = p.id)));
    }
    let before = session.scene.to_doc();
    let made = make_bodies(session, p.id, &skeleton, &spans, p.mass, p.thickness);
    if made.is_err() {
        session.scene = Scene::from_doc(&before).map_err(|e| CommandError::Failed(e.to_string()))?;
    }
    let ids = made?;
    Ok(json!({ "count": ids.len(), "ids": ids }))
}

fn make_bodies(
    session: &mut Session,
    id: StableId,
    skeleton: &Skeleton,
    spans: &[(usize, usize)],
    mass: f32,
    thickness: f32,
) -> Result<Vec<StableId>, CommandError> {
    // Joints keep the limits their bodies had.
    let kept = kept_limits(&session.scene, id);
    let old: Vec<StableId> = session.scene.children(Some(id)).iter().filter(|c| session.scene.get::<BoneBody>(**c).is_some()).copied().collect();
    for body in old {
        session.scene.delete_object(body)?;
    }
    let world = skeleton.world(&skeleton.rest_pose());
    let at = |n: usize| (skeleton.root * world.get(n).copied().unwrap_or(Mat4::IDENTITY)).w_axis.truncate();
    let name_of = |n: usize| skeleton.names.get(n).cloned().unwrap_or_default();
    // Each bone's length and radius; mass is shared by their sizes.
    let sizes: Vec<(f32, f32)> = spans.iter().map(|(n, e)| (at(*n).distance(at(*e)), at(*n).distance(at(*e)) * thickness * 0.5)).collect();
    let volume: f32 = sizes.iter().map(|(l, r)| l * r * r).sum();
    let mut made = Vec::with_capacity(spans.len());
    for (&(node, end), &(length, radius)) in spans.iter().zip(&sizes) {
        let joint = name_of(node);
        let body = session.scene.create_object(Some(id), &format!("{joint} Body"))?;
        session.scene.set(body, Transform::from_matrix(body_place(skeleton, &world, node, body_turn(skeleton, Some(end)))))?;
        session.scene.set(body, BoneBody { joint: joint.clone() })?;
        let share = if volume > 0.0 { length * radius * radius / volume } else { 1.0 / spans.len() as f32 };
        session.scene.set(body, RigidBody { kind: BodyKind::Kinematic, mass: (mass * share).max(0.01), gravity_scale: 1.0, lock_rotation: false })?;
        let collider =
            Collider { shape: ColliderShape::Capsule, size: [radius * 2.0, length, radius * 2.0], offset: [0.0, length * 0.5, 0.0], ..Collider::default() };
        session.scene.set(body, collider)?;
        // Held at its joint to the body of the nearest joint above it that has one.
        let mut above = skeleton.nodes.get(node).and_then(|n| n.parent);
        while let Some(a) = above.filter(|a| !spans.iter().any(|(n, _)| n == a)) {
            above = skeleton.nodes.get(a).and_then(|n| n.parent);
        }
        if let Some(parent) = above {
            let by_name = limit_by_name(&joint);
            let limits = kept.get(&joint).copied().unwrap_or(Limits { limited: true, lower: -by_name, upper: by_name });
            let held = Joint {
                kind: JointKind::Ball,
                connected: format!("{} Body", name_of(parent)),
                limited: limits.limited,
                lower: limits.lower,
                upper: limits.upper,
                ..Joint::default()
            };
            session.scene.set(body, held)?;
        }
        made.push(body);
    }
    if session.scene.get::<SkeletonBodies>(id).is_none() {
        session.scene.set(id, SkeletonBodies::default())?;
    }
    Ok(made)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LimpParams {
    id: StableId,
    limp: bool,
}

fn limp_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LimpParams = parse(params)?;
    set_limp(session, p.id, p.limp)?;
    Ok(serde_json::to_value(session.scene.get::<SkeletonBodies>(p.id)).unwrap_or(Value::Null))
}

/// Turns object `id`'s skeleton bodies limp or back.
pub(crate) fn set_limp(session: &mut Session, id: StableId, limp: bool) -> Result<(), CommandError> {
    if !session.scene.contains(id) {
        return Err(CommandError::Said(crate::msg!("there is no object {id}", id = id)));
    }
    if session.scene.get::<SkeletonBodies>(id).is_none() {
        return Err(CommandError::Said(crate::msg!("object {id} has no Skeleton Bodies", id = id)));
    }
    session.scene.set(id, SkeletonBodies { limp }).map_err(CommandError::from)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitParams {
    id: StableId,
    joint: String,
    #[serde(default)]
    lower: Option<f32>,
    #[serde(default)]
    upper: Option<f32>,
    #[serde(default)]
    limited: Option<bool>,
}

fn limit_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LimitParams = parse(params)?;
    if p.joint.len() > MAX_NAME {
        return Err(CommandError::BadParams(format!("joint is at most {MAX_NAME} bytes")));
    }
    if [p.lower, p.upper].iter().flatten().any(|d| !(d.is_finite() && (-MOST_LIMIT..=MOST_LIMIT).contains(d))) {
        return Err(CommandError::BadParams(format!("lower and upper are degrees from -{MOST_LIMIT} to {MOST_LIMIT}")));
    }
    if !session.scene.contains(p.id) {
        return Err(CommandError::Said(crate::msg!("there is no object {id}", id = p.id)));
    }
    let scene = &session.scene;
    let bodies: Vec<StableId> = scene.children(Some(p.id)).iter().filter(|c| scene.get::<BoneBody>(**c).is_some()).copied().collect();
    let body = bodies.iter().copied().find(|b| scene.get::<BoneBody>(*b).is_some_and(|bone| bone.joint == p.joint) && scene.get::<Joint>(*b).is_some());
    let Some(body) = body else {
        let mut joined: Vec<String> =
            bodies.iter().filter(|b| scene.get::<Joint>(**b).is_some()).filter_map(|b| scene.get::<BoneBody>(*b).map(|bone| bone.joint.clone())).collect();
        joined.sort();
        return Err(CommandError::Said(crate::msg!(
            "object {id} has no skeleton body joined at \"{joint}\"; the joined bodies are {names}",
            id = p.id,
            joint = p.joint,
            names = if joined.is_empty() { "none".to_owned() } else { joined.join(", ") }
        )));
    };
    let mut joint = scene.get::<Joint>(body).cloned().unwrap_or_default();
    let (lower, upper) = (p.lower.unwrap_or(joint.lower), p.upper.unwrap_or(joint.upper));
    if lower > upper {
        return Err(CommandError::BadParams(format!("lower ({lower}) is more than upper ({upper})")));
    }
    joint.lower = lower;
    joint.upper = upper;
    if let Some(limited) = p.limited {
        joint.limited = limited;
    }
    let out = json!({ "joint": p.joint, "limited": joint.limited, "lower": joint.lower, "upper": joint.upper });
    session.scene.set(body, joint)?;
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LimbParams {
    id: StableId,
    joint: String,
    #[serde(default)]
    weight: Option<f32>,
    #[serde(default)]
    target: Option<String>,
}

fn limb_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LimbParams = parse(params)?;
    if p.joint.len() > MAX_NAME || p.target.as_ref().is_some_and(|t| t.len() > MAX_NAME) {
        return Err(CommandError::BadParams(format!("joint and target are at most {MAX_NAME} bytes")));
    }
    if p.weight.is_some_and(|w| !(w.is_finite() && (0.0..=1.0).contains(&w))) {
        return Err(CommandError::BadParams("weight must be from 0 to 1".to_owned()));
    }
    set_limb(session, p.id, &p.joint, p.weight, p.target)?;
    Ok(serde_json::to_value(session.scene.get::<InverseKinematics>(p.id)).unwrap_or(Value::Null))
}

/// Changes the limb of object `id`'s Inverse Kinematics that ends at `joint`: its weight and the
/// object it reaches for, as given.
pub(crate) fn set_limb(session: &mut Session, id: StableId, joint: &str, weight: Option<f32>, target: Option<String>) -> Result<(), CommandError> {
    let mut limbs =
        session.scene.get::<InverseKinematics>(id).cloned().ok_or_else(|| CommandError::Said(crate::msg!("object {id} has no Inverse Kinematics", id = id)))?;
    let names: Vec<String> = limbs.limbs.iter().map(|l| l.joint.clone()).collect();
    let limb = limbs.limbs.iter_mut().find(|l| l.joint == joint).ok_or_else(|| {
        CommandError::Said(crate::msg!(
            "no limb ends at \"{joint}\"; the limbs end at {names}",
            joint = joint,
            names = if names.is_empty() { "none".to_owned() } else { names.join(", ") }
        ))
    })?;
    if let Some(weight) = weight {
        limb.weight = weight.clamp(0.0, 1.0);
    }
    if let Some(target) = target {
        limb.target = target;
    }
    session.scene.set(id, limbs).map_err(CommandError::from)
}

#[cfg(test)]
mod tests {
    use bayleaf_core::math::DVec3;
    use serde_json::{Value, json};

    use crate::{CommandRegistry, Session};

    /// A saved scene in a new folder with the generated figure `figure.gltf` (legs 0.4 long, its
    /// clip Stand) shown by an object Figure, its Model Animation not playing, with `components`
    /// added; gives its id.
    fn figure_scene(name: &str, components: Value) -> (CommandRegistry, Session, String, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("bayleaf-limbs-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        bayleaf_render::assets::fixtures::skinned_figure(&dir, "figure", 0.4, "Stand").unwrap();
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("limbs.bscene")})).unwrap();
        let mut all = json!({
            "mesh": {"color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": "figure.gltf"},
            "modelAnimation": {"animation": "Stand", "playing": false, "looping": false, "speed": 1},
        });
        for (key, value) in components.as_object().unwrap() {
            all[key] = value.clone();
        }
        let created = registry.execute(&mut session, "scene.object.create", &json!({"name": "Figure", "components": all})).unwrap();
        (registry, session, created["id"].as_str().unwrap().to_owned(), dir)
    }

    /// Where the joint is in the world, as the last step posed the object.
    fn joint(registry: &CommandRegistry, session: &mut Session, id: &str, joint: &str) -> DVec3 {
        let got = registry.execute(session, "animation.joint.get", &json!({"id": id, "joint": joint})).unwrap();
        let p = |i: usize| got["position"][i].as_f64().unwrap();
        DVec3::new(p(0), p(1), p(2))
    }

    fn place(at: [f64; 3]) -> Value {
        json!({"position": at, "rotation": [0, 0, 0], "scale": [1, 1, 1]})
    }

    #[test]
    fn a_hand_reaches_for_its_object_as_far_as_its_weight_says() {
        let limbs = json!({"inverseKinematics": {"limbs": [{"joint": "Hand.L", "goal": "object", "target": "Ball"}]}});
        let (registry, mut session, id, dir) = figure_scene("reach", limbs);
        let ball = DVec3::new(0.5, 1.0, 0.2);
        registry.execute(&mut session, "scene.object.create", &json!({"name": "Ball", "components": {"transform": place(ball.to_array())}})).unwrap();
        registry.execute(&mut session, "play.start", &Value::Null).unwrap();
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.05})).unwrap();
        let hand = joint(&registry, &mut session, &id, "Hand.L");
        assert!(hand.distance(ball) < 0.02, "the hand is on the ball: {hand}");

        registry.execute(&mut session, "animation.limb.set", &json!({"id": id, "joint": "Hand.L", "weight": 0.5})).unwrap();
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.05})).unwrap();
        let half = joint(&registry, &mut session, &id, "Hand.L");
        let free = DVec3::new(0.9, 1.4, 0.0);
        assert!(half.distance(ball) > 0.05 && half.distance(free) > 0.05, "half way between the ball and the arm held out: {half}");

        registry.execute(&mut session, "animation.limb.set", &json!({"id": id, "joint": "Hand.L", "weight": 0})).unwrap();
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.05})).unwrap();
        let out = joint(&registry, &mut session, &id, "Hand.L");
        assert!(out.distance(free) < 0.02, "with no weight the arm is as animated: {out}");
        let missing = registry.execute(&mut session, "animation.limb.set", &json!({"id": id, "joint": "Foot.L", "weight": 1})).unwrap_err().to_string();
        assert!(missing.contains("Hand.L"), "a limb it lacks is refused, naming its limbs: {missing}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_model_plays_the_clips_of_another_of_its_skeleton_and_the_check_says_what_does_not_fit() {
        let shared = json!({"modelAnimation": {"animation": "Kick", "playing": true, "looping": false, "speed": 1, "clipsFrom": ["tall.gltf"]}});
        let (registry, mut session, id, dir) = figure_scene("shared", shared);
        bayleaf_render::assets::fixtures::skinned_figure(&dir, "tall", 0.5, "Kick").unwrap();
        bayleaf_render::assets::fixtures::skinned_arm(&dir).unwrap();
        let checked = registry.execute(&mut session, "animation.clips.check", &json!({"id": id, "model": "tall.gltf"})).unwrap();
        assert_eq!(checked["shared"], true, "{checked}");
        assert!(checked["clips"].as_array().unwrap().iter().any(|c| c == "Kick"), "{checked}");
        let arm = registry.execute(&mut session, "animation.clips.check", &json!({"id": id, "model": "arm.gltf"})).unwrap();
        assert_eq!(arm["shared"], false, "{arm}");
        assert!(!arm["missing"].as_array().unwrap().is_empty(), "the arm's joints are not the figure's: {arm}");

        registry.execute(&mut session, "play.start", &Value::Null).unwrap();
        registry.execute(&mut session, "play.step", &json!({"seconds": 1.0})).unwrap();
        let foot = joint(&registry, &mut session, &id, "Foot.L");
        assert!(foot.z.abs() > 0.2, "the tall model's Kick swings the figure's leg: {foot}");
        let hips = joint(&registry, &mut session, &id, "Hips");
        assert!(hips.y > 0.9 + 0.05 && hips.y < 0.9 + 0.1, "the hips lift by the figure's size: {hips}");
        registry.execute(&mut session, "play.stop", &Value::Null).unwrap();

        // A model outside the confinement is never read.
        let outside = dir.with_extension("outside");
        std::fs::create_dir_all(&outside).unwrap();
        bayleaf_render::assets::fixtures::skinned_figure(&outside, "away", 0.4, "Kick").unwrap();
        session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
        let away = format!("../{}/away.gltf", outside.file_name().unwrap().to_string_lossy());
        assert!(registry.execute(&mut session, "animation.clips.check", &json!({"id": id, "model": away})).is_err());
        assert!(registry.execute(&mut session, "animation.clips.check", &json!({"id": id, "model": "tall.gltf"})).is_ok());
        session.set_confinement(None);
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&outside).ok();
    }

    #[cfg(feature = "physics")]
    #[test]
    fn feet_stand_on_the_ground_under_them_and_the_hips_go_down_to_the_lowest() {
        let limbs = json!({"inverseKinematics": {"limbs": [{"joint": "Foot.L"}, {"joint": "Foot.R"}], "hips": "Hips"}});
        let (registry, mut session, id, dir) = figure_scene("feet", limbs);
        let ground = |name: &str, at: [f64; 3], size: [f64; 3]| {
            let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
            let transform = json!({"position": at, "rotation": [0, 0, 0], "scale": size});
            json!({"name": name, "components": {"collider": collider, "transform": transform}})
        };
        // The ground is 0.1 down; a step under the left foot stands 0.2 up.
        registry.execute(&mut session, "scene.object.create", &ground("Ground", [0.0, -0.6, 0.0], [4.0, 1.0, 4.0])).unwrap();
        registry.execute(&mut session, "scene.object.create", &ground("Step", [0.4, 0.1, 0.0], [0.6, 0.2, 1.0])).unwrap();
        registry.execute(&mut session, "play.start", &Value::Null).unwrap();
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 3})).unwrap();
        let (left, right) = (joint(&registry, &mut session, &id, "Foot.L"), joint(&registry, &mut session, &id, "Foot.R"));
        // The feet stand 0.1 over the object's own ground, as animated.
        assert!((left.y - 0.3).abs() < 0.02, "the left foot is on the step: {left}");
        assert!(right.y.abs() < 0.02, "the right foot is on the lower ground: {right}");
        let hips = joint(&registry, &mut session, &id, "Hips");
        assert!((hips.y - 0.8).abs() < 0.02, "the hips went down as far as the right foot needed: {hips}");
        let knee = joint(&registry, &mut session, &id, "LowerLeg.L");
        assert!(knee.z > 0.05, "the left knee bends forward, to its pole: {knee}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn each_skeleton_body_joint_keeps_its_own_limits_through_a_remake() {
        let (registry, mut session, id, dir) = figure_scene("limits", json!({}));
        registry.execute(&mut session, "skeleton.bodies.make", &json!({"id": id})).unwrap();
        let figure = bayleaf_core::StableId::parse_hex(&id).unwrap();
        let limit = |session: &Session, joint: &str| {
            let scene = session.scene();
            let body = scene.children(Some(figure)).iter().copied().find(|b| scene.get::<bayleaf_scene::components::BoneBody>(*b).unwrap().joint == joint);
            let held = scene.get::<bayleaf_scene::components::Joint>(body.unwrap()).unwrap();
            (held.limited, held.lower, held.upper)
        };
        // Made new, each joint turns as far as its kind of bone does.
        let (spine, knee, shoulder) = (limit(&session, "Spine"), limit(&session, "LowerLeg.L"), limit(&session, "UpperArm.L"));
        assert!(spine.2 < knee.2 && knee.2 < shoulder.2, "the spine turns least, the shoulder most: {spine:?} {knee:?} {shoulder:?}");
        assert!(spine.0 && spine.1 == -spine.2);

        let set = registry.execute(&mut session, "skeleton.bodies.limit.set", &json!({"id": id, "joint": "LowerLeg.L", "lower": -5, "upper": 120})).unwrap();
        assert_eq!((set["lower"].as_f64(), set["upper"].as_f64()), (Some(-5.0), Some(120.0)), "{set}");
        assert_eq!(limit(&session, "LowerLeg.L"), (true, -5.0, 120.0));
        assert_eq!(limit(&session, "LowerLeg.R"), knee, "the other knee keeps its own");
        // Made again, the bodies keep the limits their joints had.
        registry.execute(&mut session, "skeleton.bodies.make", &json!({"id": id})).unwrap();
        assert_eq!(limit(&session, "LowerLeg.L"), (true, -5.0, 120.0));
        registry.execute(&mut session, "skeleton.bodies.limit.set", &json!({"id": id, "joint": "Spine", "limited": false})).unwrap();
        assert!(!limit(&session, "Spine").0);
        registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
        assert!(limit(&session, "Spine").0, "a change of limits is an undo step");

        let mut wrong = |params: Value| registry.execute(&mut session, "skeleton.bodies.limit.set", &params).unwrap_err().to_string();
        let unknown = wrong(json!({"id": id, "joint": "Tail", "upper": 10}));
        assert!(unknown.contains("Spine"), "an unknown joint is refused, naming the joined ones: {unknown}");
        assert!(wrong(json!({"id": id, "joint": "Spine", "lower": 30, "upper": 10})).contains("more than upper"));
        assert!(wrong(json!({"id": id, "joint": "Spine", "upper": 500})).contains("180"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(feature = "physics")]
    #[test]
    fn skeleton_bodies_follow_the_animation_fall_limp_and_follow_again() {
        let (registry, mut session, id, dir) = figure_scene("bodies", json!({}));
        let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
        let floor = json!({"position": [0, -0.5, 0], "rotation": [0, 0, 0], "scale": [20, 1, 20]});
        registry.execute(&mut session, "scene.object.create", &json!({"name": "Floor", "components": {"collider": collider, "transform": floor}})).unwrap();
        let before = session.scene().to_doc();
        let made = registry.execute(&mut session, "skeleton.bodies.make", &json!({"id": id})).unwrap();
        let count = made["count"].as_u64().unwrap();
        assert!(count >= 6, "a body for each long bone: {made}");
        let figure = bayleaf_core::StableId::parse_hex(&id).unwrap();
        let bodies: Vec<_> = made["ids"].as_array().unwrap().iter().map(|b| bayleaf_core::StableId::parse_hex(b.as_str().unwrap()).unwrap()).collect();
        assert!(bodies.iter().all(|b| session.scene().parent(*b) == Some(figure)));
        let joints = bodies.iter().filter(|b| session.scene().get::<bayleaf_scene::components::Joint>(**b).is_some()).count();
        assert_eq!(joints as u64, count - 1, "every body but the first is joined to the one above it");
        // Made again, they replace the ones it had.
        let again = registry.execute(&mut session, "skeleton.bodies.make", &json!({"id": id})).unwrap();
        assert_eq!(again["count"], made["count"]);
        assert_eq!(session.scene().children(Some(figure)).len() as u64, count);
        registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
        registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
        assert_eq!(session.scene().to_doc(), before, "making them is one undo step");
        registry.execute(&mut session, "edit.redo", &Value::Null).unwrap();
        let ids: Vec<_> = session.scene().children(Some(figure)).to_vec();
        assert_eq!(ids.len() as u64, count);

        registry.execute(&mut session, "play.start", &Value::Null).unwrap();
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 10})).unwrap();
        let standing = joint(&registry, &mut session, &id, "Spine");
        assert!((standing.y - 1.4).abs() < 0.02, "kinematic bodies leave the pose as animated: {standing}");
        assert!(registry.execute(&mut session, "skeleton.bodies.limp", &json!({"id": id, "limp": true})).is_ok());
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 60})).unwrap();
        let fallen = joint(&registry, &mut session, &id, "Spine");
        assert!(fallen.y < standing.y - 0.1, "limp, the figure falls and the model follows its bodies: {fallen}");
        registry.execute(&mut session, "skeleton.bodies.limp", &json!({"id": id, "limp": false})).unwrap();
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 2})).unwrap();
        let up = joint(&registry, &mut session, &id, "Spine");
        assert!((up.y - 1.4).abs() < 0.02, "back from limp it follows its animation again: {up}");
        registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
        assert!(registry.execute(&mut session, "skeleton.bodies.limp", &json!({"id": id, "limp": true})).is_err(), "limp only in play mode");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(feature = "physics")]
    #[test]
    fn a_limp_model_s_object_follows_its_bodies_and_it_gets_up_where_it_fell() {
        let (registry, mut session, id, dir) = figure_scene("follow", json!({}));
        let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
        let floor = json!({"position": [0, -0.5, 0], "rotation": [0, 0, 0], "scale": [40, 1, 40]});
        registry.execute(&mut session, "scene.object.create", &json!({"name": "Floor", "components": {"collider": collider, "transform": floor}})).unwrap();
        let made = registry.execute(&mut session, "skeleton.bodies.make", &json!({"id": id})).unwrap();
        let figure = bayleaf_core::StableId::parse_hex(&id).unwrap();
        let bodies: Vec<_> = made["ids"].as_array().unwrap().iter().map(|b| bayleaf_core::StableId::parse_hex(b.as_str().unwrap()).unwrap()).collect();
        registry.execute(&mut session, "play.start", &Value::Null).unwrap();
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 4})).unwrap();
        registry.execute(&mut session, "skeleton.bodies.limp", &json!({"id": id, "limp": true})).unwrap();
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.05})).unwrap();
        // Thrown along +X as it goes limp.
        let physics = session.play.as_mut().unwrap().physics.as_mut().unwrap();
        for body in &bodies {
            physics.set_velocity(*body, [6.0, 1.0, 0.0]);
        }
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 60})).unwrap();
        let hips = joint(&registry, &mut session, &id, "Hips");
        let object = session.scene().world_matrix(figure).unwrap().w_axis.truncate();
        assert!(hips.x > 1.0, "the bodies were thrown: {hips}");
        assert!((object.x - hips.x).abs() < 0.2 && (object.z - hips.z).abs() < 0.2, "the object lies under its hips: {object} {hips}");
        assert!(object.y.abs() < 0.05, "on the ground it fell on: {object}");
        registry.execute(&mut session, "skeleton.bodies.limp", &json!({"id": id, "limp": false})).unwrap();
        registry.execute(&mut session, "play.step", &json!({"seconds": 0.05, "steps": 2})).unwrap();
        let up = joint(&registry, &mut session, &id, "Spine");
        assert!((up.x - object.x).abs() < 0.05 && (up.y - 1.4).abs() < 0.02, "it gets up where it fell: {up}");
        registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
        assert!(session.scene().world_matrix(figure).unwrap().w_axis.truncate().length() < 1e-6, "stopping puts it back");
        std::fs::remove_dir_all(&dir).ok();
    }
}
