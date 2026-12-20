//! Skeletal animation in the session (`docs/animation.md`): a player for each animated object, the
//! poses the views draw, and the `animation.*` commands.
//!
//! In play mode each object with a Model Animation gets a player when play starts (or when it is
//! spawned), which plays its clip; scripts and commands then play, fade, mix and stop clips on it.
//! Outside play mode a player is made only by an `animation.*` command (the Inspector's preview);
//! its clips move only while the editor calls [`Session::animate`], and the scene file is never
//! changed. Starting or stopping play mode drops every player.
//!
//! A Sprite Animation's object gets a player too: its clips are frame clips, played by name like a
//! model's (states, mixes, scripts, events), and the views show the frame it is on.

use std::collections::HashMap;
use std::sync::Arc;

use bayleaf_animation::states::{self, Machine};
use bayleaf_animation::{ClipEvent, Clips, FrameClip, Motion, NamedClip, NamedTrack, Number, Parameter, Player, Rig};
use bayleaf_core::StableId;
use bayleaf_core::math::Mat4;
use bayleaf_render::assets::skeleton::Skeleton;
use bayleaf_scene::components::{Mesh, ModelAnimation, SpriteAnimation};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Level, Mutates, Prompt, Session, always, parse};

/// Longest clip or joint name, in bytes.
const MAX_NAME: usize = 256;
/// Most clips one mix holds.
const MAX_MIX: usize = 16;

/// The session's animated objects and their poses.
#[derive(Default)]
pub(crate) struct Animation {
    cache: bayleaf_render::assets::AssetCache,
    objects: HashMap<StableId, Animated>,
    /// Each animated object's nodes, as the views draw them (see [`bayleaf_render::AssetSource::pose`]).
    poses: HashMap<StableId, Arc<Vec<Mat4>>>,
    /// Each animated object's morph weights (see [`bayleaf_render::AssetSource::morph_weights`]).
    weights: HashMap<StableId, Arc<Vec<f32>>>,
    /// The tile each sprite's player shows (see [`bayleaf_render::AssetSource::sprite_frame`]).
    frames: HashMap<StableId, u32>,
}

/// What an animated sprite's `model` starts with, before its sheet: a model file never does.
const SPRITE: &str = "\u{1}sprite ";

/// One object's player and what it plays on.
pub(crate) struct Animated {
    /// The model file (the Mesh's `model`) the player was made for.
    model: String,
    pub(crate) skeleton: Arc<Skeleton>,
    pub(crate) clips: Clips,
    pub(crate) player: Player,
    /// Outside play mode: whether its time stands still (a preview paused or scrubbed).
    paused: bool,
    /// Its joints' names, shared with what scripts read.
    names: Arc<[String]>,
    /// A sprite's clips by name, for the frame each shows; empty for a model.
    frames: HashMap<String, Arc<FrameClip>>,
}

impl Animated {
    /// Its model's nodes and morph weights as the player poses them now.
    fn posed(&self) -> (Vec<Mat4>, Vec<f32>) {
        let pose = self.player.pose(&self.skeleton, &self.clips);
        (self.skeleton.world(&pose), pose.weights)
    }

    /// The tile a sprite's player shows now: of the clip its base layer shows (a mix's heaviest
    /// part, a layer's top or base by its weight); `None` for a model or when nothing plays.
    fn frame(&self) -> Option<u32> {
        let (motion, time) = self.player.layer("")?.current()?;
        let rig = Rig { skeleton: &self.skeleton, clips: &self.clips, parameters: &self.player.parameters };
        let (clip, at) = motion.showing(&rig, time)?;
        self.frames.get(clip)?.frame_at(at)
    }
}

impl Animation {
    /// Drops every player and pose (play mode starts or stops, or another scene opens).
    pub(crate) fn clear(&mut self) {
        self.objects.clear();
        self.poses.clear();
        self.weights.clear();
        self.frames.clear();
    }

    /// Keeps what object `id`'s player shows now for the views: a model's pose, or a sprite's frame.
    fn keep(&mut self, id: StableId) {
        let Some(a) = self.objects.get(&id) else { return };
        if a.frames.is_empty() {
            let (world, weights) = a.posed();
            self.poses.insert(id, Arc::new(world));
            if weights.is_empty() {
                self.weights.remove(&id);
            } else {
                self.weights.insert(id, Arc::new(weights));
            }
        } else if let Some(frame) = a.frame() {
            self.frames.insert(id, frame);
        } else {
            self.frames.remove(&id);
        }
    }
}

impl Session {
    /// The nodes of each object an animation player poses, for the views to draw (wrap the view's
    /// assets in [`Posed`]).
    pub fn animation_poses(&self) -> &HashMap<StableId, Arc<Vec<Mat4>>> {
        &self.animation.poses
    }

    /// The tile each sprite an animation player plays shows now, for the views to draw (wrap the
    /// view's assets in [`Posed`]).
    pub fn sprite_frames(&self) -> &HashMap<StableId, u32> {
        &self.animation.frames
    }

    /// The morph weights of each object an animation player poses, for the views to draw (wrap
    /// the view's assets in [`Posed`]).
    pub fn animation_weights(&self) -> &HashMap<StableId, Arc<Vec<f32>>> {
        &self.animation.weights
    }

    /// The preview of object `id` outside play mode: the clip its player shows, how far in, and
    /// whether it moves.
    pub fn animation_preview(&self, id: StableId) -> Option<PreviewState> {
        if self.is_playing() {
            return None;
        }
        let a = self.animation.objects.get(&id)?;
        match a.player.layer("")?.current()? {
            (Motion::Clip { clip, .. }, time) => Some(PreviewState { clip: clip.clone(), time, playing: !a.paused }),
            _ => None,
        }
    }

    /// Whether an animation preview moves outside play mode (the editor then keeps calling
    /// [`Session::animate`]).
    pub fn animation_previewing(&self) -> bool {
        !self.is_playing() && self.animation.objects.values().any(|a| !a.paused && a.player.is_playing())
    }

    /// Moves the editor's animation previews on by `dt` seconds (outside play mode; play mode
    /// moves its own players as it steps).
    pub fn animate(&mut self, dt: f32) {
        if self.is_playing() {
            return;
        }
        let ids: Vec<StableId> = self.animation.objects.iter().filter(|(_, a)| !a.paused).map(|(id, _)| *id).collect();
        for id in ids {
            if let Some(a) = self.animation.objects.get_mut(&id) {
                a.player.advance(&a.skeleton, &a.clips, dt);
                self.animation.keep(id);
            }
        }
    }
}

/// What an object's preview shows (see [`Session::animation_preview`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewState {
    pub clip: String,
    /// Seconds since the clip started (it loops).
    pub time: f32,
    pub playing: bool,
}

/// A view's assets with the session's poses: what the views pass to `extract_with`, so the
/// objects animation players move are drawn as they pose them.
pub struct Posed<'a> {
    pub assets: &'a mut dyn bayleaf_render::AssetSource,
    pub poses: &'a HashMap<StableId, Arc<Vec<Mat4>>>,
    pub weights: &'a HashMap<StableId, Arc<Vec<f32>>>,
    pub frames: &'a HashMap<StableId, u32>,
    /// The lighting the game gave the scene, while it plays.
    pub lighting: Option<Arc<bayleaf_scene::lighting::Lighting>>,
    /// The session, for what its modules draw (Terrains and Scatters).
    pub session: &'a Session,
}

impl<'a> Posed<'a> {
    /// `assets` with what `session`'s animation players show now.
    pub fn new(assets: &'a mut dyn bayleaf_render::AssetSource, session: &'a Session) -> Self {
        Self {
            assets,
            poses: session.animation_poses(),
            weights: session.animation_weights(),
            frames: session.sprite_frames(),
            lighting: session.play_lighting(),
            session,
        }
    }
}

impl bayleaf_render::AssetSource for Posed<'_> {
    fn material(&mut self, path: &str) -> Option<Arc<bayleaf_render::CompiledMaterial>> {
        self.assets.material(path)
    }
    fn sprite_material(&mut self, path: &str) -> Option<Arc<bayleaf_render::CompiledMaterial>> {
        self.assets.sprite_material(path)
    }
    fn image(&mut self, path: &str) -> Option<Arc<bayleaf_render::assets::Image>> {
        self.assets.image(path)
    }
    fn picture(&mut self, path: &str) -> Option<bayleaf_render::assets::picture::PictureFile> {
        self.assets.picture(path)
    }
    fn model(&mut self, path: &str) -> Option<Arc<bayleaf_render::assets::MeshData>> {
        self.assets.model(path)
    }
    fn model_node(&mut self, path: &str, node: &str) -> Option<Arc<bayleaf_render::assets::MeshData>> {
        self.assets.model_node(path, node)
    }
    fn shaded(
        &mut self,
        mesh: &Arc<bayleaf_render::assets::MeshData>,
        normals: bayleaf_render::assets::shading::Normals,
    ) -> Arc<bayleaf_render::assets::MeshData> {
        self.assets.shaded(mesh, normals)
    }
    fn lighting(&mut self, path: &str) -> Option<Arc<bayleaf_scene::lighting::Lighting>> {
        self.assets.lighting(path)
    }
    fn lighting_now(&mut self) -> Option<Arc<bayleaf_scene::lighting::Lighting>> {
        self.lighting.clone()
    }
    fn post(&mut self, path: &str) -> Option<Arc<bayleaf_scene::post::PostProcessing>> {
        self.assets.post(path)
    }
    fn tile_set(&mut self, path: &str) -> Option<Arc<bayleaf_scene::tiles::TileSet>> {
        self.assets.tile_set(path)
    }
    fn baked_light(&mut self, path: &str) -> Option<Arc<bayleaf_scene::baked::BakedLight>> {
        self.assets.baked_light(path)
    }
    fn light_mapped(
        &mut self,
        mesh: &Arc<bayleaf_render::assets::MeshData>,
        object: StableId,
        area: &Arc<bayleaf_scene::baked::BakedLight>,
        index: usize,
    ) -> Option<Arc<bayleaf_render::assets::MeshData>> {
        self.assets.light_mapped(mesh, object, area, index)
    }
    fn font(&mut self, path: &str) -> Option<bayleaf_render::assets::SharedFace> {
        self.assets.font(path)
    }
    fn fallback_font(&mut self) -> Option<bayleaf_render::assets::SharedFace> {
        self.assets.fallback_font()
    }
    fn font_page(&mut self, face: &bayleaf_render::assets::font::FontFace, page: usize) -> Option<Arc<bayleaf_render::assets::Image>> {
        self.assets.font_page(face, page)
    }
    fn game_font(&mut self) -> Option<String> {
        self.session.game_font()
    }
    fn label_text(&mut self, object: StableId, label: &bayleaf_scene::components::TextLabel) -> String {
        crate::font_cmds::label_text(self.session, object, label)
    }
    fn warn(&mut self, message: String) {
        self.assets.warn(message);
    }
    fn pose(&mut self, object: StableId) -> Option<Arc<Vec<Mat4>>> {
        self.poses.get(&object).cloned()
    }
    fn morph_weights(&mut self, object: StableId) -> Option<Arc<Vec<f32>>> {
        self.weights.get(&object).cloned()
    }
    fn morphed(&mut self, mesh: &Arc<bayleaf_render::assets::MeshData>, object: StableId, weights: &[f32]) -> Arc<bayleaf_render::assets::MeshData> {
        self.assets.morphed(mesh, object, weights)
    }
    fn sprite_frame(&mut self, object: StableId) -> Option<u32> {
        self.frames.get(&object).copied()
    }
    fn module_items(
        &mut self,
        scene: &bayleaf_scene::Scene,
        object: StableId,
        world: Mat4,
        camera: &bayleaf_render::CameraView,
        items: &mut Vec<bayleaf_render::DrawItem>,
    ) {
        #[cfg(feature = "terrain")]
        crate::terrain_cmds::draw(self.session, scene, object, &mut bayleaf_terrain::draw::Out { world, camera, assets: &mut *self.assets, items });
        #[cfg(feature = "splines")]
        crate::spline_play::draw(self.session, scene, object, world, camera, &mut *self.assets, items);
        #[cfg(feature = "splines")]
        crate::spline_bend::draw(self.session, scene, object, world, camera, &mut *self.assets, items);
        #[cfg(not(any(feature = "terrain", feature = "splines")))]
        let _ = (scene, object, world, camera, items);
    }
    fn given_meshes(&mut self, object: StableId) -> Vec<Arc<bayleaf_render::GivenMesh>> {
        crate::plugins::geometry::meshes(self.session, object)
    }
}

/// Object `id`'s skeleton and the pose its player gives it now; `None` without a model's player.
pub(crate) fn posed_now(session: &Session, id: StableId) -> Option<(Arc<Skeleton>, bayleaf_render::assets::skeleton::Pose)> {
    let a = session.animation.objects.get(&id).filter(|a| a.frames.is_empty())?;
    Some((Arc::clone(&a.skeleton), a.player.pose(&a.skeleton, &a.clips)))
}

/// Shows object `id` posed by `pose` in the views and to scripts, in place of its player's pose
/// (limbs bent, a limp skeleton's bodies).
pub(crate) fn show_pose(session: &mut Session, id: StableId, skeleton: &Skeleton, pose: &bayleaf_render::assets::skeleton::Pose) {
    session.animation.poses.insert(id, Arc::new(skeleton.world(pose)));
    if !pose.weights.is_empty() {
        session.animation.weights.insert(id, Arc::new(pose.weights.clone()));
    }
}

/// The skeleton of the model at `model` (relative to the project folder), read through the
/// session's confinement.
fn load_model_skeleton(session: &mut Session, model: &str) -> Result<Arc<Skeleton>, CommandError> {
    let path = session.allowed(&session.script_dir().join(model), Access::Read)?;
    let data = session.animation.cache.model(&path).map_err(|e| CommandError::Said(crate::msg!("{model}: {e}", model = model, e = e)))?;
    data.skeleton.clone().ok_or_else(|| CommandError::Said(crate::msg!("{model} has no skeleton or animations", model = model)))
}

/// The skeleton of object `id`'s model, read through the session's confinement.
pub(crate) fn load_skeleton(session: &mut Session, id: StableId) -> Result<(String, Arc<Skeleton>), CommandError> {
    let mesh = session.scene.get::<Mesh>(id).ok_or_else(|| CommandError::Said(crate::msg!("object {id} has no Mesh, so no model to animate", id = id)))?;
    if mesh.model.is_empty() {
        return Err(CommandError::Said(crate::msg!("object {id}'s Mesh has no model to animate", id = id)));
    }
    let model = mesh.model.clone();
    let skeleton = load_model_skeleton(session, &model)?;
    Ok((model, skeleton))
}

/// A new player for object `id` as its Model Animation sets it up, playing its clip when it is set
/// to play.
fn new_animated(session: &mut Session, id: StableId, model: String, skeleton: Arc<Skeleton>, autoplay: bool) -> Animated {
    let settings = session.scene.get::<ModelAnimation>(id).cloned();
    let marks: Vec<(String, ClipEvent)> =
        settings.iter().flat_map(|s| s.events.iter().map(|m| (m.clip.clone(), ClipEvent { time: m.time, name: m.event.clone() }))).collect();
    let mut clips = Clips::of_model(&skeleton, &marks);
    // Clips shared from models of the same skeleton; in play mode what they cannot pose is said.
    for from in settings.iter().flat_map(|s| s.clips_from.clone()) {
        match load_model_skeleton(session, &from) {
            Ok(source) => {
                clips.share(&skeleton, &source, &marks);
                let missing = bayleaf_animation::missing_joints(&skeleton, &source);
                if autoplay && !missing.is_empty() {
                    session.say(
                        Level::Info,
                        crate::msg!(
                            "Clips from {from}: the model has no joints named {names}; their moves are left out",
                            from = from,
                            names = missing.join(", ")
                        ),
                    );
                }
            }
            Err(problem) if autoplay => session.say(Level::Error, crate::msg!("Clips from {from}: {problem}", from = from, problem = problem)),
            Err(_) => {}
        }
    }
    let mut player = Player::new();
    // Root motion moves the object only in play mode, where the scene is a copy.
    if let Some(s) = settings.as_ref().filter(|s| autoplay && s.root_motion) {
        player.root = if s.root_joint.is_empty() { bayleaf_animation::default_root(&skeleton) } else { skeleton.node_named(&s.root_joint) };
        if player.root.is_none() {
            session.say(Level::Error, crate::msg!("Root motion: the model has no joint named \"{root_joint}\"", root_joint = s.root_joint));
        }
    }
    match settings.filter(|_| autoplay) {
        // Animation states, when the component names some that read and compile.
        Some(settings) if !settings.states.is_empty() => match load_states(session, &settings.states) {
            Ok(machine) => {
                // Keyframe animations the states name are clips too.
                let mut named = Vec::new();
                machine.states.iter().for_each(|s| clip_names(&s.motion, &mut named));
                named.sort();
                named.dedup();
                for path in named.iter().filter(|n| n.to_ascii_lowercase().ends_with(&format!(".{}", bayleaf_scene::timeline::EXTENSION))) {
                    match timeline_clip(session, path) {
                        Ok(clip) => clips.insert(path, Arc::new(clip)),
                        Err(problem) => session.say(
                            Level::Error,
                            crate::msg!("{states}: the clip {path} does not read: {problem}", states = settings.states, path = path, problem = problem),
                        ),
                    }
                }
                let problems: Vec<String> = machine.states.iter().flat_map(|s| s.motion.problems(&skeleton, &clips)).collect();
                for problem in problems {
                    session.say(Level::Error, crate::msg!("{states}: {problem}", states = settings.states, problem = problem));
                }
                player.run_states(machine);
            }
            Err(problem) => {
                session.say(Level::Error, crate::msg!("{states}: {problem}; the object plays no animation states", states = settings.states, problem = problem))
            }
        },
        Some(settings) if settings.playing => {
            let index = skeleton.animation(&settings.animation);
            // The model's own animation, else a clip shared from another model under that name.
            let own = index.and_then(|i| skeleton.animations.get(i)).map(|a| a.name.clone());
            if let Some(name) = own.or_else(|| clips.get(&settings.animation).map(|_| settings.animation.clone())) {
                let _ = player.play("", Motion::Clip { clip: name, speed: settings.speed, looping: settings.looping }, 0.0);
            }
        }
        _ => {}
    }
    let names: Arc<[String]> = Arc::from(skeleton.names.as_slice());
    Animated { model, skeleton, clips, player, paused: false, names, frames: HashMap::new() }
}

/// A new player for object `id`'s Sprite Animation: its clips as frame clips, playing its clip or
/// running its animation states when `autoplay` (play mode).
fn new_sprite(session: &mut Session, id: StableId, autoplay: bool) -> Animated {
    let settings = session.scene.get::<SpriteAnimation>(id).cloned().unwrap_or_default();
    let skeleton = Arc::new(Skeleton::empty());
    let mut clips = Clips::default();
    let mut frames = HashMap::new();
    // Its own clips, or its sheet's when it has none (a sheet made from rendered frames).
    let sheet_clips = if settings.clips.is_empty() && !settings.sheet.is_empty() {
        crate::tile_cmds::load_tile_set(session, &settings.sheet).map(|set| set.clips).unwrap_or_default()
    } else {
        Vec::new()
    };
    for clip in settings.clips_with(&sheet_clips) {
        let events = clip.events.iter().map(|e| ClipEvent { time: e.frame as f32 / clip.rate, name: e.event.clone() }).collect();
        let made = Arc::new(FrameClip { frames: clip.frames.clone(), rate: clip.rate, events });
        clips.insert(&clip.name, made.clone());
        frames.insert(clip.name.clone(), made);
    }
    let mut player = Player::new();
    if autoplay && !settings.states.is_empty() {
        match load_states(session, &settings.states) {
            Ok(machine) => {
                let problems: Vec<String> = machine.states.iter().flat_map(|s| s.motion.problems(&skeleton, &clips)).collect();
                for problem in problems {
                    session.say(Level::Error, crate::msg!("{states}: {problem}", states = settings.states, problem = problem));
                }
                player.run_states(machine);
            }
            Err(problem) => {
                session.say(Level::Error, crate::msg!("{states}: {problem}; the object plays no animation states", states = settings.states, problem = problem))
            }
        }
    } else if autoplay
        && settings.playing
        && let Some(clip) = settings.frame_clip(&sheet_clips)
    {
        let _ = player.play("", Motion::Clip { clip: clip.name.clone(), speed: settings.speed, looping: settings.looping }, 0.0);
    }
    Animated { model: format!("{SPRITE}{}", settings.sheet), skeleton, clips, player, paused: false, names: Arc::from(Vec::new()), frames }
}

/// Every clip a motion names: its own, and its mix's and layers' clips.
fn clip_names(motion: &Motion, out: &mut Vec<String>) {
    match motion {
        Motion::Rest => {}
        Motion::Clip { clip, .. } => out.push(clip.clone()),
        Motion::Mix { items, .. } => items.iter().for_each(|(m, _)| clip_names(m, out)),
        Motion::Plane { items, .. } => items.iter().for_each(|(m, _)| clip_names(m, out)),
        Motion::Layer { base, top, .. } => {
            clip_names(base, out);
            clip_names(top, out);
        }
    }
}

/// Samples per second a keyframe animation is taken at when animation states play it as a clip,
/// so every ease (step, linear, smooth) reads as the timeline shows it.
const TIMELINE_RATE: f32 = 60.0;

/// A keyframe animation (`.btimeline`, relative to the project folder) as a clip for a model: the
/// position, rotation and scale tracks of its parts, each posing the model's node named as the part
/// is in the timeline's prefab. Other tracks (component fields, script properties) are not a
/// skeleton's and are left out; so are parts no node of the model is called.
fn timeline_clip(session: &Session, path: &str) -> Result<NamedClip, String> {
    let full = session.allowed(&session.script_dir().join(path), Access::Read).map_err(|e| e.to_string())?;
    let text = bayleaf_core::files::read_to_string(&full).map_err(|e| format!("cannot read it: {e}"))?;
    let timeline = bayleaf_scene::timeline::Timeline::from_json(&text)?;
    let objects = crate::prefab_cmds::read_prefab(session, &timeline.prefab).map_err(|e| e.to_string())?;
    let length = timeline.length.max(1e-3);
    let steps = (length * TIMELINE_RATE).ceil().clamp(1.0, 100_000.0) as usize;
    let times: Vec<f32> = (0..=steps).map(|i| (i as f32 / TIMELINE_RATE).min(length)).collect();
    let mut tracks = Vec::new();
    for part in &timeline.parts {
        let Some(name) = objects.iter().find(|o| o.id == part.id).and_then(|o| o.components.get("name")?.as_str()) else { continue };
        for track in &part.tracks {
            let bayleaf_scene::timeline::Target::Field { component, field } = &track.target else { continue };
            let property = match (component.as_str(), field.as_str()) {
                ("transform", "position") => bayleaf_render::assets::skeleton::Property::Translation,
                ("transform", "rotation") => bayleaf_render::assets::skeleton::Property::Rotation,
                ("transform", "scale") => bayleaf_render::assets::skeleton::Property::Scale,
                _ => continue,
            };
            let three = |t: f32| -> Option<[f32; 3]> {
                let value = track.value_at(t)?;
                let items = value.as_array()?;
                let part = |i: usize| items.get(i).and_then(Value::as_f64).map(|v| v as f32);
                Some([part(0)?, part(1)?, part(2)?])
            };
            let values: Option<Vec<[f32; 4]>> = times
                .iter()
                .map(|t| {
                    three(*t).map(|[x, y, z]| match property {
                        // Degrees about X, then Y, then Z, as a Transform turns.
                        bayleaf_render::assets::skeleton::Property::Rotation => {
                            let q = bayleaf_core::math::Quat::from_euler(bayleaf_core::math::EulerRot::XYZ, x.to_radians(), y.to_radians(), z.to_radians());
                            [q.x, q.y, q.z, q.w]
                        }
                        _ => [x, y, z, 0.0],
                    })
                })
                .collect();
            if let Some(values) = values {
                tracks.push(NamedTrack { part: name.to_owned(), property, step: false, times: times.clone(), values });
            }
        }
    }
    Ok(NamedClip { duration: length, tracks, events: Vec::new() })
}

/// Reads and compiles the animation states at `path` (relative to the project folder).
fn load_states(session: &Session, path: &str) -> Result<Arc<Machine>, String> {
    let full = session.allowed(&session.script_dir().join(path), Access::Read).map_err(|e| e.to_string())?;
    let text = std::fs::read_to_string(&full).map_err(|e| format!("cannot be read: {e}"))?;
    let graph = bayleaf_graph::Graph::from_json(&text, bayleaf_graph::registered(&states::CATALOG)).map_err(|e| e.to_string())?;
    states::compile(&graph).map(Arc::new).map_err(|problems| bayleaf_graph::summary(&problems))
}

/// Object `id`'s player, made when it has none (or its model changed).
fn animated(session: &mut Session, id: StableId) -> Result<&mut Animated, CommandError> {
    if !session.scene.contains(id) {
        return Err(CommandError::Said(crate::msg!("there is no object {id}", id = id)));
    }
    // A Sprite Animation animates its sprite; else the Mesh's model is animated.
    let sprite = session.scene.get::<SpriteAnimation>(id).map(|s| format!("{SPRITE}{}", s.sheet));
    let current = sprite.clone().or_else(|| session.scene.get::<Mesh>(id).map(|m| m.model.clone()));
    let fresh = session.animation.objects.get(&id).is_none_or(|a| Some(&a.model) != current.as_ref());
    if fresh {
        let made = if sprite.is_some() {
            new_sprite(session, id, session.is_playing())
        } else {
            let (model, skeleton) = load_skeleton(session, id)?;
            new_animated(session, id, model, skeleton, session.is_playing())
        };
        session.animation.objects.insert(id, made);
    }
    session.animation.objects.get_mut(&id).ok_or_else(|| CommandError::Said(crate::msg!("object {id} has no animation", id = id)))
}

/// Play mode started: every object with a Model Animation gets a player.
pub(crate) fn start(session: &mut Session) {
    session.animation.clear();
    sync(session);
}

/// Gives each object with a Model Animation and a model that has none a player (spawned ones too),
/// and drops the players of objects that went.
fn sync(session: &mut Session) {
    let scene = &session.scene;
    session.animation.objects.retain(|id, _| scene.contains(*id));
    session.animation.poses.retain(|id, _| scene.contains(*id));
    session.animation.weights.retain(|id, _| scene.contains(*id));
    session.animation.frames.retain(|id, _| scene.contains(*id));
    let sprites = crate::modules::is_on(session, "animation2d");
    // A scene without animated objects is not walked each step.
    if !session.scene.any_has::<ModelAnimation>() && !(sprites && session.scene.any_has::<SpriteAnimation>()) {
        return;
    }
    let wanted: Vec<(StableId, bool)> = session
        .scene
        .world_matrices()
        .into_iter()
        .filter(|(id, _)| !session.animation.objects.contains_key(id))
        .filter_map(|(id, _)| {
            let sprite = sprites && session.scene.get::<SpriteAnimation>(id).is_some();
            (sprite || session.scene.get::<ModelAnimation>(id).is_some()).then_some((id, sprite))
        })
        .collect();
    for (id, sprite) in wanted {
        if sprite {
            let made = new_sprite(session, id, true);
            session.animation.objects.insert(id, made);
            session.animation.keep(id);
            continue;
        }
        // A model that does not load or has no skeleton is drawn as it is; extract reports it.
        if let Ok((model, skeleton)) = load_skeleton(session, id) {
            let made = new_animated(session, id, model, skeleton, true);
            session.animation.objects.insert(id, made);
        }
    }
}

/// One play-mode step: every player moves on by `dt` and its pose is kept for the views; root
/// motion moves its object, and the clip events it passed go to the object's scripts.
pub(crate) fn step(session: &mut Session, dt: f32) {
    sync(session);
    // One switched off holds its pose, and goes on from it when switched on again.
    let ids: Vec<StableId> = session.animation.objects.keys().copied().filter(|id| session.scene.is_active(*id)).collect();
    let mut events: Vec<(StableId, String)> = Vec::new();
    for id in ids {
        let Some(a) = session.animation.objects.get_mut(&id) else { continue };
        let step = a.player.advance(&a.skeleton, &a.clips, dt);
        session.animation.keep(id);
        crate::limbs::after_step(session, id);
        events.extend(step.events.into_iter().map(|e| (id, e)));
        if step.root.length_squared() > 0.0 {
            move_by_root(session, id, step.root);
        }
    }
    let view = script_view(session);
    if let Some(play) = session.play.as_mut() {
        play.host.set_animation(view);
    }
    if events.is_empty() {
        return;
    }
    let input = Arc::clone(&session.input);
    if let Some(play) = session.play.as_mut() {
        play.host.trigger_events(&mut session.scene, &events, play.time, &input);
    }
    crate::play::after_message(session);
}

/// What scripts read of the animated objects after this step: each one's state and its joints'
/// places in the world.
fn script_view(session: &Session) -> bayleaf_script::AnimationView {
    let mut view = bayleaf_script::AnimationView::default();
    for (id, a) in &session.animation.objects {
        let Some(world) = session.scene.world_matrix(*id) else { continue };
        // A sprite has no joints, only its state.
        let nodes = session.animation.poses.get(id).map_or(&[][..], |n| n.as_slice());
        let joints = nodes
            .iter()
            .map(|m| {
                let t = bayleaf_scene::components::Transform::from_matrix(world * (a.skeleton.root * *m).as_dmat4());
                let p = t.position.map(|v| v as f32);
                [p[0], p[1], p[2], t.rotation[0], t.rotation[1], t.rotation[2], t.scale[0], t.scale[1], t.scale[2]]
            })
            .collect();
        let state = a.player.state().map(str::to_owned);
        view.objects.insert(*id, bayleaf_script::AnimatedView { state, names: Arc::clone(&a.names), joints });
    }
    view
}

/// Does what a script asked of object `object`'s animation (`by` is the asking script's object);
/// what cannot be done goes to the console.
pub(crate) fn apply_script(session: &mut Session, by: StableId, object: StableId, action: bayleaf_script::AnimationAction) {
    use bayleaf_script::AnimationAction;
    let result = match action {
        // A morph weight is the Mesh's own, so a model without animations has them too.
        AnimationAction::Morph { name, weight } => hold_morph(session, object, &name, weight),
        AnimationAction::LimbWeight { joint, weight } => crate::limbs::set_limb(session, object, &joint, Some(weight), None),
        AnimationAction::LimbTarget { joint, target } => {
            let name = target.and_then(|t| session.scene.name(t).map(str::to_owned)).unwrap_or_default();
            crate::limbs::set_limb(session, object, &joint, None, Some(name))
        }
        AnimationAction::Limp { limp } => crate::limbs::set_limp(session, object, limp),
        action => animated(session, object).and_then(|a| {
            match action {
                AnimationAction::Play { clip, fade, looping } => {
                    let motion = Motion::Clip { clip, speed: 1.0, looping };
                    if let Some(problem) = motion.problems(&a.skeleton, &a.clips).first() {
                        return Err(CommandError::Failed(problem.clone()));
                    }
                    a.player.play("", motion, fade).map_err(CommandError::Failed)?;
                }
                AnimationAction::Stop { fade } => a.player.stop("", fade),
                AnimationAction::Number { name, value } => a.player.set_parameter(&name, Parameter::Number(value)).map_err(CommandError::Failed)?,
                AnimationAction::Flag { name, value } => a.player.set_parameter(&name, Parameter::Flag(value)).map_err(CommandError::Failed)?,
                AnimationAction::Trigger { name } => a.player.set_parameter(&name, Parameter::Trigger(true)).map_err(CommandError::Failed)?,
                AnimationAction::Morph { .. } | AnimationAction::LimbWeight { .. } | AnimationAction::LimbTarget { .. } | AnimationAction::Limp { .. } => {}
            }
            Ok(())
        }),
    };
    if let Err(error) = result {
        let who = session.scene.name(by).unwrap_or("Object").to_owned();
        let target = session.scene.name(object).unwrap_or("Object").to_owned();
        session.say(Level::Error, crate::msg!("[{who}] cannot change the animation of {target}: {error}", who = who, target = target, error = error));
    }
}

/// Plays clip `clip` on object `id` (a behaviour tree's Play Animation), fading over `fade`.
pub(crate) fn play_clip(session: &mut Session, id: StableId, clip: &str, fade: f32, looping: bool) -> Result<(), String> {
    let a = animated(session, id).map_err(|e| e.to_string())?;
    let motion = Motion::Clip { clip: clip.to_owned(), speed: 1.0, looping };
    if let Some(problem) = motion.problems(&a.skeleton, &a.clips).first() {
        return Err(problem.clone());
    }
    a.player.play("", motion, fade)
}

/// Sends object `id`'s animation states to state `state` (a behaviour tree's Play Animation).
pub(crate) fn go_to_state(session: &mut Session, id: StableId, state: &str, fade: f32) -> Result<(), String> {
    animated(session, id).map_err(|e| e.to_string())?.player.go_to(state, fade)
}

/// Holds morph target `name` of object `id`'s model at `weight` in its Mesh, or (`None`) gives it
/// back to the model's animations and the file. A morph the model does not have is refused.
fn hold_morph(session: &mut Session, id: StableId, name: &str, weight: Option<f32>) -> Result<(), CommandError> {
    let mut mesh = session.scene.get::<Mesh>(id).cloned().filter(|m| !m.model.is_empty()).ok_or_else(|| CommandError::Failed("it has no model".to_owned()))?;
    let path = session.allowed(&session.script_dir().join(&mesh.model), Access::Read)?;
    let model = session.animation.cache.model_node(&path, &mesh.node).map_err(CommandError::Failed)?;
    if !model.morphs.iter().any(|m| m.name == name) {
        return Err(CommandError::Failed(format!("its model has no morph target named {name}")));
    }
    match weight {
        Some(weight) => {
            mesh.morphs.insert(name.to_owned(), weight);
        }
        None => {
            mesh.morphs.remove(name);
        }
    }
    session.scene.set(id, mesh).map_err(CommandError::from)
}

/// Moves object `id` by `delta`, a move in its model (with the import scale and axes): through
/// the object's own turn and scale into the world, then into its parent's space.
fn move_by_root(session: &mut Session, id: StableId, delta: bayleaf_core::math::Vec3) {
    let Some(world) = session.scene.world_matrix(id) else { return };
    let in_world = world.transform_vector3(delta.as_dvec3());
    let in_parent = match session.scene.parent(id).and_then(|p| session.scene.world_matrix(p)) {
        Some(parent) => parent.inverse().transform_vector3(in_world),
        None => in_world,
    };
    let Some(mut transform) = session.scene.get::<bayleaf_scene::components::Transform>(id).cloned() else { return };
    for (axis, by) in transform.position.iter_mut().zip(in_parent.to_array()) {
        *axis += by;
    }
    if transform.position.iter().all(|p| p.is_finite()) {
        let _ = session.scene.set(id, transform);
    }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec =
        |id, label, params, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates: Mutates::No, enabled: always, run };
    vec![
        spec(
            "animation.get",
            "Read Animation",
            "{id}: the object's animation: {clips: [{name, duration}], joints: [names], layers: [{joint, motion, time, fading}], parameters: {name: value}, playing, state (the animation state it is in, or null), states (its states' names, or null)}",
            get,
        ),
        spec(
            "animation.play",
            "Play Clip",
            "{id, clip? | mix?: [{clip, at}], by?: number or parameter name, layer?: joint, fade?: seconds, loop?: true, speed?: 1}: plays a clip (or a mix of clips by where `by` lies among their points) on the object, fading from what played over `fade` (0 to 60, default 0.25); `layer` plays it on that joint and the ones under it only, over the rest",
            play,
        ),
        spec("animation.stop", "Stop Clip", "{id, layer?: joint, fade?: seconds}: the whole skeleton fades to rest; a layer fades out and goes", stop),
        spec(
            "animation.parameter.set",
            "Set Animation Parameter",
            "{id, name, value: number | true/false}: a parameter mixes and animation states read",
            parameter_set,
        ),
        spec("animation.trigger", "Trigger Animation Parameter", "{id, name}: sets a trigger, which the first transition that uses it uses up", trigger),
        CommandSpec {
            id: "animation.preview",
            label: "Preview Clip",
            menu: "",
            shortcut: "",
            params: "{id, clip, time?: seconds, playing?: true/false}: outside play mode, shows the clip on the object's model in the views (the Inspector's preview), looping: from `time` when given (scrubbing), moving while `playing`; the scene file does not change",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: outside_play,
            run: preview,
        },
        CommandSpec {
            id: "animation.preview.stop",
            label: "Stop Preview",
            menu: "",
            shortcut: "",
            params: "{id}: ends the object's preview; the views show its Model Animation again",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: outside_play,
            run: preview_stop,
        },
        spec(
            "animation.joint.get",
            "Read Joint",
            "{id, joint}: where the joint of the object's model is in the world now, as its animation poses it (at rest when nothing plays): {position, rotation (degrees), scale}",
            joint_get,
        ),
        spec(
            "animation.clips.check",
            "Check Shared Clips",
            "{id, model}: whether the clips of the model at `model` (relative to the project folder) play on the object's model by its joints' names: {clips: [names], missing: [the joints they move that the object's model lacks], shared: true when none are missing}",
            clips_check,
        ),
        spec(
            "animation.state.set",
            "Go to Animation State",
            "{id, state, fade?: seconds}: an object running animation states goes to that state now, fading over `fade` (default 0.25)",
            state_set,
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: StableId,
}

fn motion_json(motion: &Motion) -> Value {
    match motion {
        Motion::Rest => json!("rest"),
        Motion::Clip { clip, speed, looping } => json!({ "clip": clip, "speed": speed, "loop": looping }),
        Motion::Mix { items, by } => json!({
            "mix": items.iter().map(|(m, at)| json!({ "motion": motion_json(m), "at": at })).collect::<Vec<_>>(),
            "by": number_json(by),
        }),
        Motion::Plane { items, x, y } => json!({
            "plane": items.iter().map(|(m, at)| json!({ "motion": motion_json(m), "at": at })).collect::<Vec<_>>(),
            "x": number_json(x),
            "y": number_json(y),
        }),
        Motion::Layer { base, top, joint, weight } => {
            json!({ "base": motion_json(base), "top": motion_json(top), "joint": joint, "weight": number_json(weight) })
        }
    }
}

fn number_json(number: &Number) -> Value {
    match number {
        Number::Value(v) => json!(v),
        Number::Parameter(name) => json!(name),
    }
}

fn parameter_json(value: &Parameter) -> Value {
    match value {
        Parameter::Number(n) => json!(n),
        Parameter::Flag(b) => json!(b),
        Parameter::Trigger(b) => json!({ "trigger": b }),
    }
}

/// What object `id`'s animation is now, as `animation.get` gives it.
pub(crate) fn describe(a: &Animated) -> Value {
    let clips: Vec<Value> = a.clips.names().map(|n| json!({ "name": n, "duration": a.clips.get(n).map_or(0.0, |c| c.duration()) })).collect();
    let layers: Vec<Value> = a
        .player
        .layers()
        .iter()
        .map(|l| {
            let (motion, time) = l.current().map_or((json!("rest"), 0.0), |(m, t)| (motion_json(m), t));
            json!({ "joint": l.joint, "motion": motion, "time": time, "fading": l.fading() })
        })
        .collect();
    let parameters: serde_json::Map<String, Value> = a.player.parameters.iter().map(|(k, v)| (k.clone(), parameter_json(v))).collect();
    json!({
        "clips": clips,
        "joints": a.skeleton.names,
        "layers": layers,
        "parameters": parameters,
        "playing": a.player.is_playing(),
        "state": a.player.state(),
        "states": a.player.machine().map(|m| m.states.iter().map(|s| s.name.clone()).collect::<Vec<_>>()),
    })
}

fn get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    Ok(describe(animated(session, p.id)?))
}

fn default_fade() -> f32 {
    0.25
}

fn default_true() -> bool {
    true
}

fn default_speed() -> f32 {
    1.0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MixItem {
    clip: String,
    at: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaneItem {
    clip: String,
    at: [f32; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlayParams {
    id: StableId,
    #[serde(default)]
    clip: Option<String>,
    #[serde(default)]
    mix: Option<Vec<MixItem>>,
    #[serde(default)]
    by: Option<Value>,
    #[serde(default)]
    plane: Option<Vec<PlaneItem>>,
    #[serde(default)]
    x: Option<Value>,
    #[serde(default)]
    y: Option<Value>,
    #[serde(default)]
    layer: String,
    #[serde(default = "default_fade")]
    fade: f32,
    #[serde(default = "default_true", rename = "loop")]
    looping: bool,
    #[serde(default = "default_speed")]
    speed: f32,
}

fn check_name(what: &str, name: &str) -> Result<(), CommandError> {
    if name.len() > MAX_NAME {
        return Err(CommandError::BadParams(format!("{what} is longer than {MAX_NAME} bytes")));
    }
    Ok(())
}

fn check_fade(fade: f32) -> Result<(), CommandError> {
    if !(fade.is_finite() && (0.0..=bayleaf_animation::MAX_FADE).contains(&fade)) {
        return Err(CommandError::BadParams(format!("fade must be from 0 to {} seconds", bayleaf_animation::MAX_FADE)));
    }
    Ok(())
}

/// A number a motion reads: a number as it is, or text naming a parameter.
fn number_param(value: &Value) -> Result<Number, CommandError> {
    match value {
        Value::Number(n) => n.as_f64().map(|v| Number::Value(v as f32)).filter(|n| matches!(n, Number::Value(v) if v.is_finite())),
        Value::String(name) if !name.is_empty() && name.len() <= MAX_NAME => Some(Number::Parameter(name.clone())),
        _ => None,
    }
    .ok_or_else(|| CommandError::BadParams("by, x and y must each be a number or a parameter's name".to_owned()))
}

fn play(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PlayParams = parse(params)?;
    check_name("layer", &p.layer)?;
    check_fade(p.fade)?;
    if !(p.speed.is_finite() && (0.0..=10.0).contains(&p.speed)) {
        return Err(CommandError::BadParams("speed must be from 0 to 10".to_owned()));
    }
    let clip = |name: String| Motion::Clip { clip: name, speed: p.speed, looping: p.looping };
    let motion = match (p.clip, p.mix, p.plane) {
        (Some(name), None, None) => {
            check_name("clip", &name)?;
            clip(name)
        }
        (None, None, Some(items)) => {
            if items.is_empty() || items.len() > MAX_MIX {
                return Err(CommandError::BadParams(format!("a plane holds 1 to {MAX_MIX} clips")));
            }
            let mut placed = Vec::with_capacity(items.len());
            for item in items {
                check_name("clip", &item.clip)?;
                if !item.at.iter().all(|v| v.is_finite()) {
                    return Err(CommandError::BadParams("each clip's point must be two numbers".to_owned()));
                }
                placed.push((clip(item.clip), item.at));
            }
            let x = p.x.as_ref().map_or(Ok(Number::Value(0.0)), number_param)?;
            let y = p.y.as_ref().map_or(Ok(Number::Value(0.0)), number_param)?;
            Motion::Plane { items: placed, x, y }
        }
        (None, Some(items), None) => {
            if items.is_empty() || items.len() > MAX_MIX {
                return Err(CommandError::BadParams(format!("a mix holds 1 to {MAX_MIX} clips")));
            }
            let mut mixed = Vec::with_capacity(items.len());
            for item in items {
                check_name("clip", &item.clip)?;
                if !item.at.is_finite() {
                    return Err(CommandError::BadParams("each clip's point must be a number".to_owned()));
                }
                mixed.push((clip(item.clip), item.at));
            }
            let by = p.by.as_ref().map_or(Ok(Number::Value(0.0)), number_param)?;
            Motion::Mix { items: mixed, by }
        }
        _ => return Err(CommandError::BadParams("give a clip, a mix or a plane".to_owned())),
    };
    let a = animated(session, p.id)?;
    let problems = motion.problems(&a.skeleton, &a.clips);
    if !p.layer.is_empty() && a.skeleton.mask(&p.layer).is_none() {
        return Err(CommandError::Said(crate::msg!(
            "there is no joint named \"{layer}\"; the model has {names}",
            layer = p.layer,
            names = a.skeleton.names.join(", ")
        )));
    }
    if let Some(problem) = problems.first() {
        return Err(CommandError::Failed(problem.clone()));
    }
    a.player.play(&p.layer, motion, p.fade).map_err(CommandError::Failed)?;
    a.paused = false;
    let out = describe(a);
    session.animation.keep(p.id);
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StopParams {
    id: StableId,
    #[serde(default)]
    layer: String,
    #[serde(default = "default_fade")]
    fade: f32,
}

fn stop(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: StopParams = parse(params)?;
    check_name("layer", &p.layer)?;
    check_fade(p.fade)?;
    let a = animated(session, p.id)?;
    if !p.layer.is_empty() && a.player.layer(&p.layer).is_none() {
        return Err(CommandError::Said(crate::msg!("no layer plays on \"{layer}\"", layer = p.layer)));
    }
    a.player.stop(&p.layer, p.fade);
    let out = describe(a);
    session.animation.keep(p.id);
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ParameterParams {
    id: StableId,
    name: String,
    value: Value,
}

fn check_parameter_name(name: &str) -> Result<(), CommandError> {
    if name.is_empty() || name.len() > MAX_NAME {
        return Err(CommandError::BadParams(format!("a parameter's name is 1 to {MAX_NAME} bytes")));
    }
    Ok(())
}

fn parameter_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ParameterParams = parse(params)?;
    check_parameter_name(&p.name)?;
    let value = match &p.value {
        Value::Bool(b) => Parameter::Flag(*b),
        Value::Number(n) => match n.as_f64() {
            Some(v) if v.is_finite() && v.abs() <= 1.0e9 => Parameter::Number(v as f32),
            _ => return Err(CommandError::BadParams("value must be a number of at most a billion, or true/false".to_owned())),
        },
        _ => return Err(CommandError::BadParams("value must be a number or true/false".to_owned())),
    };
    set_parameter(session, p.id, &p.name, value)
}

fn set_parameter(session: &mut Session, id: StableId, name: &str, value: Parameter) -> Result<Value, CommandError> {
    let a = animated(session, id)?;
    a.player.set_parameter(name, value).map_err(CommandError::Failed)?;
    let out = describe(a);
    session.animation.keep(id);
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TriggerParams {
    id: StableId,
    name: String,
}

fn trigger(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: TriggerParams = parse(params)?;
    check_parameter_name(&p.name)?;
    set_parameter(session, p.id, &p.name, Parameter::Trigger(true))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JointParams {
    id: StableId,
    joint: String,
}

/// Where joint `joint` of object `id`'s model is in the world now: by its player when it has one,
/// else at rest.
pub(crate) fn joint_world(session: &mut Session, id: StableId, joint: &str) -> Result<bayleaf_core::math::DMat4, CommandError> {
    let world = session.scene.world_matrix(id).ok_or_else(|| CommandError::Said(crate::msg!("there is no object {id}", id = id)))?;
    let (skeleton, nodes) = match session.animation.objects.get(&id).filter(|a| session.scene.get::<Mesh>(id).is_some_and(|m| m.model == a.model)) {
        // As the views show it: with its limbs bent or its limp bodies' pose.
        Some(a) => (Arc::clone(&a.skeleton), session.animation.poses.get(&id).map_or_else(|| a.posed().0, |kept| kept.to_vec())),
        None => {
            let (_, skeleton) = load_skeleton(session, id)?;
            let nodes = skeleton.pose(None, 0.0);
            (skeleton, nodes)
        }
    };
    let node = skeleton.node_named(joint).ok_or_else(|| {
        CommandError::Said(crate::msg!("there is no joint named \"{joint}\"; the model has {names}", joint = joint, names = skeleton.names.join(", ")))
    })?;
    let in_model = skeleton.root * nodes.get(node).copied().unwrap_or(Mat4::IDENTITY);
    Ok(world * in_model.as_dmat4())
}

fn joint_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: JointParams = parse(params)?;
    check_name("joint", &p.joint)?;
    let t = bayleaf_scene::components::Transform::from_matrix(joint_world(session, p.id, &p.joint)?);
    Ok(json!({ "position": t.position, "rotation": t.rotation, "scale": t.scale }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StateParams {
    id: StableId,
    state: String,
    #[serde(default = "default_fade")]
    fade: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckParams {
    id: StableId,
    model: String,
}

fn clips_check(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CheckParams = parse(params)?;
    if p.model.is_empty() || p.model.len() > 1024 {
        return Err(CommandError::BadParams("model must be a path of 1 to 1024 bytes".to_owned()));
    }
    let (_, skeleton) = load_skeleton(session, p.id)?;
    let source = load_model_skeleton(session, &p.model)?;
    let missing = bayleaf_animation::missing_joints(&skeleton, &source);
    let clips: Vec<&str> = source.animations.iter().map(|a| a.name.as_str()).collect();
    Ok(json!({ "clips": clips, "missing": missing, "shared": missing.is_empty() }))
}

fn state_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: StateParams = parse(params)?;
    check_name("state", &p.state)?;
    check_fade(p.fade)?;
    let a = animated(session, p.id)?;
    a.player.go_to(&p.state, p.fade).map_err(CommandError::Failed)?;
    a.paused = false;
    let out = describe(a);
    session.animation.keep(p.id);
    Ok(out)
}

fn outside_play(session: &Session) -> Result<(), crate::Message> {
    if session.is_playing() { Err(crate::msg!("previews are for outside play mode")) } else { Ok(()) }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreviewParams {
    id: StableId,
    clip: String,
    #[serde(default)]
    time: Option<f32>,
    #[serde(default)]
    playing: Option<bool>,
}

fn preview(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PreviewParams = parse(params)?;
    check_name("clip", &p.clip)?;
    if p.time.is_some_and(|t| !(t.is_finite() && (0.0..=1.0e6).contains(&t))) {
        return Err(CommandError::BadParams("time must be from 0 to a million seconds".to_owned()));
    }
    let a = animated(session, p.id)?;
    let shown = matches!(a.player.layer("").and_then(|l| l.current()), Some((Motion::Clip { clip, .. }, _)) if *clip == p.clip);
    if !shown {
        let motion = Motion::clip(&p.clip);
        if let Some(problem) = motion.problems(&a.skeleton, &a.clips).first() {
            return Err(CommandError::Failed(problem.clone()));
        }
        a.player.play("", motion, 0.0).map_err(CommandError::Failed)?;
    }
    if let Some(time) = p.time {
        a.player.seek("", time);
    }
    if let Some(playing) = p.playing {
        a.paused = !playing;
    }
    let out = describe(a);
    session.animation.keep(p.id);
    Ok(out)
}

fn preview_stop(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    session.animation.objects.remove(&p.id);
    session.animation.poses.remove(&p.id);
    session.animation.weights.remove(&p.id);
    session.animation.frames.remove(&p.id);
    Ok(json!({ "stopped": p.id }))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::{CommandRegistry, Session};

    /// A saved scene with one object showing the generated arm model with a Model Animation
    /// playing Stretch once; gives its id.
    pub(crate) fn arm_scene(name: &str) -> (CommandRegistry, Session, String, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("bayleaf-animation-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        bayleaf_render::assets::fixtures::skinned_arm(&dir).unwrap();
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        let mesh = json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": "arm.gltf"});
        let animation = json!({"animation": "Stretch", "playing": true, "looping": false, "speed": 1});
        let created =
            registry.execute(&mut session, "scene.object.create", &json!({"name": "Arm", "components": {"mesh": mesh, "modelAnimation": animation}})).unwrap();
        let id = created["id"].as_str().unwrap().to_owned();
        registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("arm.bscene")})).unwrap();
        (registry, session, id, dir)
    }

    /// Where the session's pose puts the Arm joint in the model.
    pub(crate) fn arm_joint(session: &Session, id: &str) -> bayleaf_core::math::Vec3 {
        let id = bayleaf_core::StableId::parse_hex(id).unwrap();
        session.animation_poses().get(&id).expect("the object is posed")[1].w_axis.truncate()
    }

    #[test]
    fn clips_fade_and_mix_on_an_object_and_stopping_play_drops_them() {
        let (registry, mut session, id, dir) = arm_scene("fade");
        let run = |session: &mut Session, command: &str, params: Value| registry.execute(session, command, &params);
        run(&mut session, "play.start", Value::Null).unwrap();
        run(&mut session, "play.step", json!({"seconds": 1.0})).unwrap();
        assert!(arm_joint(&session, &id).x > 1.4, "its Model Animation plays Stretch: {}", arm_joint(&session, &id));
        let hand = run(&mut session, "animation.joint.get", json!({"id": id, "joint": "Hand"})).unwrap();
        let x = hand["position"][0].as_f64().unwrap();
        assert!(x > 2.4, "the Hand joint is a unit past the stretched Arm, in the world: {hand}");
        assert!(run(&mut session, "animation.joint.get", json!({"id": id, "joint": "Elbow"})).is_err());

        run(&mut session, "animation.play", json!({"id": id, "clip": "Raise", "fade": 1.0, "loop": false})).unwrap();
        run(&mut session, "play.step", json!({"seconds": 0.5})).unwrap();
        let halfway = arm_joint(&session, &id);
        assert!(halfway.x > 0.1 && halfway.x < 1.4 && halfway.y > 0.05 && halfway.y < 0.5, "half way through the fade: {halfway}");
        let state = run(&mut session, "animation.get", json!({"id": id})).unwrap();
        assert_eq!(state["layers"][0]["fading"], true);
        assert_eq!(state["layers"][0]["motion"]["clip"], "Raise");
        assert!(state["joints"].as_array().unwrap().iter().any(|j| j == "Hand"));
        assert_eq!(state["clips"].as_array().unwrap().len(), 3);

        let mix = json!({"id": id, "mix": [{"clip": "Stretch", "at": 0}, {"clip": "Raise", "at": 1}], "by": "aim", "fade": 0, "loop": false});
        run(&mut session, "animation.play", mix).unwrap();
        run(&mut session, "animation.parameter.set", json!({"id": id, "name": "aim", "value": 0.75})).unwrap();
        run(&mut session, "play.step", json!({"seconds": 1.0})).unwrap();
        let mixed = arm_joint(&session, &id);
        assert!(mixed.y > mixed.x && mixed.x > 0.1, "aim 0.75 is mostly Raise: {mixed}");

        let missing = run(&mut session, "animation.play", json!({"id": id, "clip": "Walk"})).unwrap_err().to_string();
        assert!(missing.contains("Stretch"), "the clips there are: {missing}");
        let elbow = run(&mut session, "animation.play", json!({"id": id, "clip": "Wave", "layer": "Elbow"})).unwrap_err().to_string();
        assert!(elbow.contains("Hand"), "the joints there are: {elbow}");
        assert!(run(&mut session, "animation.play", json!({"id": id, "clip": "Wave", "fade": -1})).is_err());

        run(&mut session, "play.stop", Value::Null).unwrap();
        assert!(session.animation_poses().is_empty(), "stopping play mode drops its players");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Animation states with Idle (Stretch) and Up (Raise), and a transition to Up on the trigger "up".
    fn write_states(dir: &std::path::Path) {
        use bayleaf_animation::states::CATALOG;
        use bayleaf_graph::{Graph, Link, PinRef};
        let mut graph = Graph::empty(&CATALOG);
        let node = |graph: &mut Graph, kind: &str, values: Value| {
            let id = graph.add_node(&CATALOG, kind, [0.0, 0.0]).unwrap();
            for (name, value) in values.as_object().unwrap() {
                graph.set_value(&CATALOG, id, name, value.clone()).unwrap();
            }
            id
        };
        let link = |graph: &mut Graph, from: u32, out: &str, to: u32, input: &str| {
            graph.connect(&CATALOG, Link { from: PinRef::new(from, out), to: PinRef::new(to, input) }).unwrap();
        };
        let idle = node(&mut graph, "state", json!({"name": "Idle"}));
        let up = node(&mut graph, "state", json!({"name": "Up"}));
        let (stretch, raise) = (node(&mut graph, "clip", json!({"clip": "Stretch"})), node(&mut graph, "clip", json!({"clip": "Raise", "play": "Once"})));
        link(&mut graph, stretch, "motion", idle, "motion");
        link(&mut graph, raise, "motion", up, "motion");
        let go = node(&mut graph, "transition", json!({"from": "Idle", "to": "Up", "fade": 0.0}));
        let trigger = node(&mut graph, "trigger", json!({"name": "up"}));
        link(&mut graph, trigger, "value", go, "when");
        std::fs::write(dir.join("arm.banim"), graph.to_json()).unwrap();
    }

    #[test]
    fn a_sprite_runs_its_states_on_frame_clips_and_the_views_draw_the_frame_it_is_on() {
        use bayleaf_animation::states::CATALOG;
        use bayleaf_graph::{Graph, Link, PinRef};
        let dir = std::env::temp_dir().join(format!("bayleaf-animation-sprite-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        let run = |session: &mut Session, command: &str, params: Value| registry.execute(session, command, &params);
        // A sheet of four 8-pixel tiles side by side.
        bayleaf_render::Image { width: 32, height: 8, pixels: vec![200; 32 * 8 * 4] }.write_png(&dir.join("hero.png")).unwrap();
        run(&mut session, "scene.saveAs", json!({"path": dir.join("s.bscene")})).unwrap();
        run(&mut session, "tileset.create", json!({"image": "hero.png", "tileSize": [8, 8]})).unwrap();
        // Idle, and Walk while the moving flag is set.
        let mut graph = Graph::empty(&CATALOG);
        let mut node = |kind: &str, values: Value| {
            let id = graph.add_node(&CATALOG, kind, [0.0, 0.0]).unwrap();
            for (name, value) in values.as_object().unwrap() {
                graph.set_value(&CATALOG, id, name, value.clone()).unwrap();
            }
            id
        };
        let (idle, walk) = (node("state", json!({"name": "Idle"})), node("state", json!({"name": "Walk"})));
        let (stand, step) = (node("clip", json!({"clip": "Idle"})), node("clip", json!({"clip": "Walk"})));
        let (go, moving) = (node("transition", json!({"from": "Idle", "to": "Walk", "fade": 0.2})), node("flag", json!({"name": "moving"})));
        for (from, out, to, input) in [(stand, "motion", idle, "motion"), (step, "motion", walk, "motion"), (moving, "value", go, "when")] {
            graph.connect(&CATALOG, Link { from: PinRef::new(from, out), to: PinRef::new(to, input) }).unwrap();
        }
        std::fs::write(dir.join("hero.banim"), graph.to_json()).unwrap();
        let animation = json!({
            "sheet": "hero.btileset",
            "clips": [{"name": "Idle", "frames": [0], "rate": 1}, {"name": "Walk", "frames": [1, 2, 3], "rate": 10}],
            "clip": "", "playing": true, "looping": true, "speed": 1, "states": "hero.banim"
        });
        let sprite = json!({"color": [1, 1, 1, 1], "size": [1, 1]});
        let created =
            run(&mut session, "scene.object.create", json!({"name": "Hero", "components": {"sprite": sprite, "spriteAnimation": animation}})).unwrap();
        let id = bayleaf_core::StableId::parse_hex(created["id"].as_str().unwrap()).unwrap();
        // Outside play mode the sprite plays its first clip by the view's clock.
        let drawn = |session: &Session, time: f32| {
            let mut materials = session.material_library();
            let mut cache = bayleaf_render::assets::AssetCache::new();
            let allow = |path: &std::path::Path| Ok(path.to_path_buf());
            let mut files = bayleaf_render::FileAssets::new(session.script_dir(), &mut materials, &mut cache, &allow);
            let graphics = crate::project_cmds::settings_of(session).graphics;
            let effects = bayleaf_render::Effects { show: false, allowed: graphics.effects.render(), camera: None };
            let options = bayleaf_render::FrameOptions { time, shadows: graphics.shadows(), effects, ..bayleaf_render::FrameOptions::DEFAULT };
            let camera = bayleaf_render::CameraView::framing(bayleaf_core::math::DVec3::ZERO, 2.0, 1.0);
            let frame = bayleaf_render::extract_with(session.scene(), camera, options, &mut super::Posed::new(&mut files, session));
            let item = frame.items.iter().find(|i| i.object == id).expect("the sprite is drawn");
            assert_eq!(item.textures.len(), 1, "it shows its sheet's image");
            // Which quarter of the sheet's width it shows.
            (item.uv_rect[0] * 4.0).floor() as u32
        };
        assert_eq!(drawn(&session, 0.0), 0, "the first clip's first frame");

        run(&mut session, "play.start", Value::Null).unwrap();
        run(&mut session, "play.step", json!({"seconds": 0.05})).unwrap();
        assert_eq!(run(&mut session, "animation.get", json!({"id": id})).unwrap()["state"], "Idle");
        assert_eq!(session.sprite_frames().get(&id), Some(&0));
        run(&mut session, "animation.parameter.set", json!({"id": id, "name": "moving", "value": true})).unwrap();
        run(&mut session, "play.step", json!({"seconds": 0.15})).unwrap();
        assert_eq!(run(&mut session, "animation.get", json!({"id": id})).unwrap()["state"], "Walk");
        assert_eq!(session.sprite_frames().get(&id), Some(&2), "a sprite does not fade: Walk shows at once, on its second frame");
        assert_eq!(drawn(&session, 0.0), 2, "the views draw the frame the player is on, not the clock's");
        let clips = run(&mut session, "animation.play", json!({"id": id, "clip": "Run"})).unwrap_err().to_string();
        assert!(clips.contains("Idle") && clips.contains("Walk"), "a clip it lacks is refused, naming its clips: {clips}");

        run(&mut session, "play.stop", Value::Null).unwrap();
        assert!(session.sprite_frames().is_empty(), "stopping play drops the players");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_object_runs_the_animation_states_its_model_animation_names() {
        let (registry, mut session, id, dir) = arm_scene("states");
        write_states(&dir);
        let run = |session: &mut Session, command: &str, params: Value| registry.execute(session, command, &params);
        let animation = json!({"animation": "", "playing": true, "looping": true, "speed": 1, "states": "arm.banim"});
        run(&mut session, "scene.component.set", json!({"id": id, "component": "modelAnimation", "value": animation})).unwrap();
        run(&mut session, "play.start", Value::Null).unwrap();
        run(&mut session, "play.step", json!({"seconds": 0.1})).unwrap();
        let state = run(&mut session, "animation.get", json!({"id": id})).unwrap();
        assert_eq!(state["state"], "Idle");
        assert_eq!(state["states"], json!(["Idle", "Up"]));
        run(&mut session, "animation.trigger", json!({"id": id, "name": "up"})).unwrap();
        run(&mut session, "play.step", json!({"seconds": 1.0})).unwrap();
        assert_eq!(run(&mut session, "animation.get", json!({"id": id})).unwrap()["state"], "Up");
        assert!(arm_joint(&session, &id).y > 0.9, "Up plays Raise: {}", arm_joint(&session, &id));
        run(&mut session, "animation.state.set", json!({"id": id, "state": "Idle", "fade": 0})).unwrap();
        assert_eq!(run(&mut session, "animation.get", json!({"id": id})).unwrap()["state"], "Idle");
        let missing = run(&mut session, "animation.state.set", json!({"id": id, "state": "Run"})).unwrap_err().to_string();
        assert!(missing.contains("Idle, Up"), "{missing}");
        run(&mut session, "play.stop", Value::Null).unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A script that logs the name of each message or event its object gets.
    fn listener_wasm() -> Vec<u8> {
        wat::parse_str(
            r#"(module
                (import "bayleaf" "log" (func $log (param i32 i32)))
                (import "bayleaf" "message_name" (func $name (param i32 i32) (result i32)))
                (memory (export "memory") 1)
                (func (export "bayleaf_abi") (result i32) i32.const 1)
                (func (export "bayleaf_message") (param $v f32)
                  (call $log (i32.const 100) (call $name (i32.const 100) (i32.const 64)))))"#,
        )
        .unwrap()
    }

    #[test]
    fn clip_events_reach_scripts_and_root_motion_moves_the_object() {
        let dir = std::env::temp_dir().join(format!("bayleaf-animation-events-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        bayleaf_render::assets::fixtures::skinned_arm(&dir).unwrap();
        std::fs::write(dir.join("listen.wasm"), listener_wasm()).unwrap();
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        let run = |session: &mut Session, command: &str, params: Value| registry.execute(session, command, &params);
        let mesh = json!({"color": [1, 1, 1, 1], "metallic": 0, "roughness": 1, "model": "arm.gltf"});
        let animation = json!({"animation": "Stretch", "playing": true, "looping": true, "speed": 1, "rootMotion": true,
            "events": [{"clip": "Stretch", "time": 0.25, "event": "footstep"}]});
        let components = json!({"mesh": mesh, "modelAnimation": animation, "scripts": [{"module": "listen.wasm"}]});
        let created = run(&mut session, "scene.object.create", json!({"name": "Walker", "components": components})).unwrap();
        let id = created["id"].as_str().unwrap().to_owned();
        run(&mut session, "scene.saveAs", json!({"path": dir.join("walk.bscene")})).unwrap();
        run(&mut session, "play.start", Value::Null).unwrap();
        run(&mut session, "play.step", json!({"seconds": 0.1, "steps": 5})).unwrap();
        let heard = session.console().iter().filter(|l| l.text.contains("footstep")).count();
        assert_eq!(heard, 1, "the marked moment arrives once: {:?}", session.console().iter().map(|l| &l.text).collect::<Vec<_>>());
        let position = session.scene().component(bayleaf_core::StableId::parse_hex(&id).unwrap(), "transform").unwrap()["position"][0].as_f64().unwrap();
        assert!((position - 0.75).abs() < 0.01, "half of Stretch carries the object 0.75 along: {position}");
        assert!(arm_joint(&session, &id).x.abs() < 1e-3, "and its root joint is drawn in place");
        run(&mut session, "play.stop", Value::Null).unwrap();
        let back = session.scene().component(bayleaf_core::StableId::parse_hex(&id).unwrap(), "transform").unwrap()["position"][0].as_f64().unwrap();
        assert!(back.abs() < 1e-9, "stopping play puts it back");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A script that plays Raise on its object when it starts and logs "found" each step it reads
    /// the Hand joint.
    fn player_wasm() -> Vec<u8> {
        wat::parse_str(
            r#"(module
                (import "bayleaf" "log" (func $log (param i32 i32)))
                (import "bayleaf" "self_handle" (func $me (result i32)))
                (import "bayleaf" "animation_play" (func $play (param i32 i32 i32 f32 i32) (result i32)))
                (import "bayleaf" "joint_transform" (func $joint (param i32 i32 i32 i32) (result i32)))
                (memory (export "memory") 1)
                (data (i32.const 100) "Raise")
                (data (i32.const 110) "Hand")
                (data (i32.const 120) "found")
                (func (export "bayleaf_abi") (result i32) i32.const 1)
                (func (export "bayleaf_start") (drop (call $play (call $me) (i32.const 100) (i32.const 5) (f32.const 0) (i32.const 0))))
                (func (export "bayleaf_update") (param $dt f32)
                  (if (call $joint (call $me) (i32.const 110) (i32.const 4) (i32.const 200))
                    (then (if (f32.gt (f32.load (i32.const 204)) (f32.const 0.5)) (then (call $log (i32.const 120) (i32.const 5))))))))"#,
        )
        .unwrap()
    }

    #[test]
    fn a_script_plays_a_clip_and_reads_a_joint() {
        let (registry, mut session, id, dir) = arm_scene("script");
        std::fs::write(dir.join("player.wasm"), player_wasm()).unwrap();
        let run = |session: &mut Session, command: &str, params: Value| registry.execute(session, command, &params);
        run(&mut session, "scene.component.add", json!({"id": id, "component": "scripts"})).unwrap();
        run(&mut session, "scene.component.set", json!({"id": id, "component": "scripts", "value": [{"module": "player.wasm"}]})).unwrap();
        run(&mut session, "play.start", Value::Null).unwrap();
        run(&mut session, "play.step", json!({"seconds": 0.1, "steps": 12})).unwrap();
        assert!(
            arm_joint(&session, &id).y > 0.9 && arm_joint(&session, &id).x.abs() < 1e-3,
            "the script's Raise replaced Stretch: {}",
            arm_joint(&session, &id)
        );
        let found = session.console().iter().filter(|l| l.text.contains("found")).count();
        assert!(found > 0, "the script read the raised Hand joint: {:?}", session.console().iter().map(|l| &l.text).collect::<Vec<_>>());
        run(&mut session, "play.stop", Value::Null).unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_preview_scrubs_and_plays_a_clip_outside_play_mode_without_changing_the_scene() {
        let (registry, mut session, id, dir) = arm_scene("preview");
        let run = |session: &mut Session, command: &str, params: Value| registry.execute(session, command, &params);
        let object = bayleaf_core::StableId::parse_hex(&id).unwrap();
        let before = session.scene().to_doc();
        run(&mut session, "animation.preview", json!({"id": id, "clip": "Stretch", "time": 0.5, "playing": false})).unwrap();
        let scrubbed = arm_joint(&session, &id).x;
        assert!((scrubbed - 0.75).abs() < 1e-3, "half way through Stretch: {scrubbed}");
        session.animate(1.0);
        assert!((arm_joint(&session, &id).x - scrubbed).abs() < 1e-6 && !session.animation_previewing(), "paused, it holds");
        run(&mut session, "animation.preview", json!({"id": id, "clip": "Stretch", "playing": true})).unwrap();
        assert!(session.animation_previewing());
        session.animate(0.25);
        assert!(arm_joint(&session, &id).x > scrubbed + 0.2, "playing, it moves on");
        let shown = session.animation_preview(object).unwrap();
        assert_eq!((shown.clip.as_str(), shown.playing), ("Stretch", true));
        assert!(run(&mut session, "animation.preview", json!({"id": id, "clip": "Walk"})).is_err());
        run(&mut session, "animation.preview.stop", json!({"id": id})).unwrap();
        assert!(session.animation_poses().is_empty() && session.animation_preview(object).is_none());
        assert_eq!(session.scene().to_doc(), before, "a preview never changes the scene");
        assert!(!session.is_dirty(), "nor marks it changed");
        run(&mut session, "play.start", Value::Null).unwrap();
        assert!(run(&mut session, "animation.preview", json!({"id": id, "clip": "Stretch"})).is_err(), "not in play mode");
        run(&mut session, "play.stop", Value::Null).unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn animation_states_play_a_keyframe_animation_as_a_clip_posing_the_joints_its_parts_are_named_as() {
        let (registry, mut session, id, dir) = arm_scene("timeline-clip");
        let run = |session: &mut Session, command: &str, params: Value| registry.execute(session, command, &params);
        // A prefab whose part "Arm" moves up 2 over a second on a keyframe animation.
        let arm_part = bayleaf_core::StableId::from_u128(7);
        let prefab = json!({"format": "bayleaf.prefab", "version": bayleaf_scene::doc::VERSION, "objects": [
            {"id": arm_part, "components": {"name": "Arm", "transform": {"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}
        ]});
        std::fs::write(dir.join("rig.bprefab"), prefab.to_string()).unwrap();
        let mut timeline = bayleaf_scene::timeline::Timeline::new("rig.bprefab", 1.0);
        let target = bayleaf_scene::timeline::Target::field("transform", "position");
        let key = |time: f32, y: f64| bayleaf_scene::timeline::Key::new(time, json!([0.0, y, 0.0]), bayleaf_scene::timeline::Ease::Linear);
        timeline.parts.push(bayleaf_scene::timeline::Part {
            tracks: vec![bayleaf_scene::timeline::Track { target, keys: vec![key(0.0, 0.0), key(1.0, 2.0)] }],
            ..bayleaf_scene::timeline::Part::new(arm_part)
        });
        std::fs::write(dir.join("lift.btimeline"), timeline.to_json()).unwrap();
        // Animation states with one state playing it once.
        use bayleaf_animation::states::CATALOG;
        let mut graph = bayleaf_graph::Graph::empty(&CATALOG);
        let state = graph.add_node(&CATALOG, "state", [0.0, 0.0]).unwrap();
        graph.set_value(&CATALOG, state, "name", json!("Lift")).unwrap();
        let clip = graph.add_node(&CATALOG, "clip", [0.0, 0.0]).unwrap();
        graph.set_value(&CATALOG, clip, "clip", json!("lift.btimeline")).unwrap();
        graph.set_value(&CATALOG, clip, "play", json!("Once")).unwrap();
        graph
            .connect(&CATALOG, bayleaf_graph::Link { from: bayleaf_graph::PinRef::new(clip, "motion"), to: bayleaf_graph::PinRef::new(state, "motion") })
            .unwrap();
        std::fs::write(dir.join("lift.banim"), graph.to_json()).unwrap();
        let animation = json!({"animation": "", "playing": true, "looping": false, "speed": 1, "states": "lift.banim"});
        run(&mut session, "scene.component.set", json!({"id": id, "component": "modelAnimation", "value": animation})).unwrap();
        run(&mut session, "play.start", Value::Null).unwrap();
        run(&mut session, "play.step", json!({"seconds": 0.1, "steps": 5})).unwrap();
        let errors: Vec<&String> = session.console().iter().filter(|l| l.level == crate::Level::Error).map(|l| &l.text).collect();
        assert!(errors.is_empty(), "{errors:?}");
        let y = arm_joint(&session, &id).y;
        assert!((y - 1.0).abs() < 0.05, "half way up the keyframe animation: {y}");
        run(&mut session, "play.stop", Value::Null).unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }
}
