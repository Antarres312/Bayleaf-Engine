//! Clips: what poses a skeleton's parts over time, and the moments they mark.

use std::collections::BTreeMap;
use std::sync::Arc;

use bayleaf_assets::skeleton::{Pose, Property, Skeleton, Transform, sample_keys};
use bayleaf_core::math::{Quat, Vec3};

/// A moment a clip marks (a footstep): when it plays past `time` seconds, the object gets the
/// script event `name`.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipEvent {
    pub time: f32,
    pub name: String,
}

/// Something that poses named parts over time. A model's own animations are clips
/// ([`ModelClip`]); so is anything else that can say where each part is at a moment, such as a
/// timeline's ([`NamedClip`] is a ready one, its parts found by name).
///
/// To give an object a clip of another kind, implement this and add it to the object's [`Clips`]
/// under a name ([`Clips::insert`]); motions, animation states, scripts and the `animation.*`
/// commands then play it by that name like any other.
pub trait ClipSource: std::fmt::Debug + Send + Sync {
    /// Seconds from its start to its end.
    fn duration(&self) -> f32;

    /// Writes where the clip puts the parts it moves at `time` seconds (from 0 to its duration)
    /// over `pose`, finding them in `skeleton` (each part is a node of it, by index or by name);
    /// parts it does not move keep their place.
    fn sample(&self, skeleton: &Skeleton, time: f32, pose: &mut Pose);

    /// The moments it marks, by rising time.
    fn events(&self) -> &[ClipEvent] {
        &[]
    }
}

/// One of a model's own animations, by its index in the model.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelClip {
    pub animation: usize,
    pub duration: f32,
    pub events: Vec<ClipEvent>,
}

impl ClipSource for ModelClip {
    fn duration(&self) -> f32 {
        self.duration
    }

    fn sample(&self, skeleton: &Skeleton, time: f32, pose: &mut Pose) {
        skeleton.sample_into(self.animation, time, pose);
    }

    fn events(&self) -> &[ClipEvent] {
        &self.events
    }
}

/// One of another model's animations, played on a model with the same skeleton: each joint it
/// moves poses the joint of the same name here, turned and moved by as much as it is turned and
/// moved from its own rest pose. So models whose joints share names and turns at rest share clips
/// however long their bones are; moves (a walk's hips going up and down) are scaled by how much
/// higher or lower this model's hips stand. Joints this model lacks are left out (see
/// [`missing_joints`]).
#[derive(Clone, Debug)]
pub struct SharedClip {
    source: Arc<Skeleton>,
    animation: usize,
    duration: f32,
    /// Each joint the animation moves, in the source, and the one of its name here.
    joints: Vec<(usize, usize)>,
    /// How much longer this model's moves are than the source's.
    scale: f32,
    events: Vec<ClipEvent>,
}

/// How far `node` stands from the model's origin at rest, before the import scale.
fn reach_at_rest(skeleton: &Skeleton, node: usize) -> f32 {
    skeleton.world(&skeleton.rest_pose()).get(node).map_or(0.0, |m| m.w_axis.truncate().length())
}

impl SharedClip {
    /// Animation `animation` of `source` as a clip for `target`, with the moments `events` marks;
    /// `None` when `source` has no such animation.
    pub fn new(target: &Skeleton, source: Arc<Skeleton>, animation: usize, events: Vec<ClipEvent>) -> Option<Self> {
        let made = source.animations.get(animation)?;
        let duration = made.duration;
        let mut joints: Vec<(usize, usize)> = Vec::new();
        for channel in &made.channels {
            let Some(name) = source.names.get(channel.node) else { continue };
            if let Some(here) = target.node_named(name)
                && !joints.contains(&(channel.node, here))
            {
                joints.push((channel.node, here));
            }
        }
        // Moves scale by the first moved joint's height, the hips of a walk.
        let scale = crate::motion::default_root(&source)
            .and_then(|root| Some((reach_at_rest(target, target.node_named(source.names.get(root)?)?), reach_at_rest(&source, root))))
            .map_or(1.0, |(here, there)| if here > 1e-4 && there > 1e-4 && (here / there).is_finite() { here / there } else { 1.0 });
        Some(Self { source, animation, duration, joints, scale, events })
    }
}

impl ClipSource for SharedClip {
    fn duration(&self) -> f32 {
        self.duration
    }

    fn sample(&self, skeleton: &Skeleton, time: f32, pose: &mut Pose) {
        let posed = self.source.sampled(self.animation, time);
        for &(there, here) in &self.joints {
            let (Some(now), Some(rest), Some(own_rest)) = (posed.locals.get(there), self.source.nodes.get(there), skeleton.nodes.get(here)) else { continue };
            let Some(local) = pose.locals.get_mut(here) else { continue };
            let turn = (now.rotation * rest.rotation.inverse()).normalize();
            let grow = |now: f32, rest: f32| if rest.abs() > 1e-6 { now / rest } else { 1.0 };
            *local = Transform {
                translation: own_rest.translation + (now.translation - rest.translation) * self.scale,
                rotation: (turn * own_rest.rotation).normalize(),
                scale: own_rest.scale * Vec3::new(grow(now.scale.x, rest.scale.x), grow(now.scale.y, rest.scale.y), grow(now.scale.z, rest.scale.z)),
            };
        }
    }

    fn events(&self) -> &[ClipEvent] {
        &self.events
    }
}

/// The joints `source`'s animations move that `target` has no joint of the same name for, in the
/// source's order: what a clip shared from `source` cannot pose on `target`.
pub fn missing_joints(target: &Skeleton, source: &Skeleton) -> Vec<String> {
    let mut missing: Vec<String> = Vec::new();
    for &node in &source.order {
        let moved = source.animations.iter().any(|a| a.channels.iter().any(|c| c.node == node));
        if let Some(name) = source.names.get(node)
            && moved
            && target.node_named(name).is_none()
            && !missing.contains(name)
        {
            missing.push(name.clone());
        }
    }
    missing
}

/// Keys of one property of a part named `part`.
#[derive(Clone, Debug, PartialEq)]
pub struct NamedTrack {
    pub part: String,
    pub property: Property,
    /// Holds each key until the next instead of moving between them.
    pub step: bool,
    /// Seconds, rising.
    pub times: Vec<f32>,
    /// x, y, z (and w for a rotation, as a quaternion) of each key.
    pub values: Vec<[f32; 4]>,
}

/// A clip that poses parts by their names: what a clip made outside the model (on a timeline)
/// becomes. A part no node of the skeleton is called is left out.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct NamedClip {
    pub duration: f32,
    pub tracks: Vec<NamedTrack>,
    pub events: Vec<ClipEvent>,
}

impl ClipSource for NamedClip {
    fn duration(&self) -> f32 {
        self.duration
    }

    fn sample(&self, skeleton: &Skeleton, time: f32, pose: &mut Pose) {
        for track in &self.tracks {
            let Some(node) = skeleton.node_named(&track.part) else { continue };
            let Some(v) = sample_keys(track.property, track.step, &track.times, &track.values, time) else { continue };
            let Some(local) = pose.locals.get_mut(node) else { continue };
            match track.property {
                Property::Translation => local.translation = v.truncate(),
                Property::Rotation => local.rotation = Quat::from_vec4(v).normalize(),
                Property::Scale => local.scale = v.truncate(),
            }
        }
    }

    fn events(&self) -> &[ClipEvent] {
        &self.events
    }
}

/// A clip of frames, as a sprite plays it: which frame shows at a moment, rather than a pose. It
/// moves no part of a skeleton; motions, animation states, events and scripts play it by name like
/// any other clip, and [`Motion::showing`](crate::Motion::showing) says where in it the object is.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct FrameClip {
    /// What each frame shows (a sprite sheet's tile), in order.
    pub frames: Vec<u32>,
    /// Frames a second.
    pub rate: f32,
    pub events: Vec<ClipEvent>,
}

impl FrameClip {
    /// What shows `time` seconds in (0 to its duration; past it, the last frame); `None` without
    /// frames.
    pub fn frame_at(&self, time: f32) -> Option<u32> {
        let at = (time * self.rate).floor();
        let index = if at.is_finite() && at > 0.0 { (at as usize).min(self.frames.len().saturating_sub(1)) } else { 0 };
        self.frames.get(index).copied()
    }
}

impl ClipSource for FrameClip {
    fn duration(&self) -> f32 {
        if self.rate > 0.0 { self.frames.len() as f32 / self.rate } else { 0.0 }
    }

    fn sample(&self, _skeleton: &Skeleton, _time: f32, _pose: &mut Pose) {}

    fn events(&self) -> &[ClipEvent] {
        &self.events
    }
}

/// An object's clips by name.
#[derive(Clone, Debug, Default)]
pub struct Clips {
    by_name: BTreeMap<String, Arc<dyn ClipSource>>,
}

impl Clips {
    /// `skeleton`'s own animations, under their names, with the moments `events` marks in them
    /// (`(clip, event)` pairs).
    pub fn of_model(skeleton: &Skeleton, events: &[(String, ClipEvent)]) -> Self {
        let mut clips = Clips::default();
        for (index, animation) in skeleton.animations.iter().enumerate() {
            let mut own: Vec<ClipEvent> = events.iter().filter(|(clip, _)| *clip == animation.name).map(|(_, e)| e.clone()).collect();
            own.sort_by(|a, b| a.time.total_cmp(&b.time));
            clips.insert(&animation.name, Arc::new(ModelClip { animation: index, duration: animation.duration, events: own }));
        }
        clips
    }

    /// Adds `source`'s animations as clips for `target` ([`SharedClip`]), under their names, with
    /// the moments `events` marks in them; a name this already has keeps its own clip. Gives the
    /// names added.
    pub fn share(&mut self, target: &Skeleton, source: &Arc<Skeleton>, events: &[(String, ClipEvent)]) -> Vec<String> {
        let mut added = Vec::new();
        for (index, animation) in source.animations.iter().enumerate() {
            if self.by_name.contains_key(&animation.name) {
                continue;
            }
            let mut own: Vec<ClipEvent> = events.iter().filter(|(clip, _)| *clip == animation.name).map(|(_, e)| e.clone()).collect();
            own.sort_by(|a, b| a.time.total_cmp(&b.time));
            if let Some(clip) = SharedClip::new(target, Arc::clone(source), index, own) {
                self.insert(&animation.name, Arc::new(clip));
                added.push(animation.name.clone());
            }
        }
        added
    }

    /// Adds `clip` as `name`, in place of one of that name.
    pub fn insert(&mut self, name: &str, clip: Arc<dyn ClipSource>) {
        self.by_name.insert(name.to_owned(), clip);
    }

    pub fn get(&self, name: &str) -> Option<&Arc<dyn ClipSource>> {
        self.by_name.get(name)
    }

    /// The clips' names, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.by_name.keys().map(String::as_str)
    }
}
