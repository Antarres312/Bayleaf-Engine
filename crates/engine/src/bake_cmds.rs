//! Baking light (`light.bake`): each Baked Light Area's light from all around, worked out on the
//! CPU from the scene as it stands and written to its `.bbake` file, which its component then names.
//!
//! A program that stays in use while it bakes (the editor) splits the command in three: [`prepare`]
//! takes what the bake needs from the session, [`run`] bakes and writes the files on another thread,
//! counting in a [`BakeProgress`] and stopping when asked, and [`Baked::names`] says which areas to
//! point at their new files, as `scene.component.set` does.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_scene::components::BakedLightArea;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "light.bake",
        label: "Bake Light",
        menu: "Object/Bake Light",
        shortcut: "",
        params: "{id?}: bakes the light of the Baked Light Area on object id, or of every one in the scene, from the scene as it stands (its shapes, lights and sky), into each area's baked file (.bbake: the one it names, else one beside the scene, which it then names); returns {baked: [{id, path, points, seconds}]}",
        prompt: Prompt::None,
        mutates: Mutates::Scene,
        enabled: crate::not_playing,
        run: bake,
    }]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BakeParams {
    #[serde(default)]
    id: Option<StableId>,
}

fn bake(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let job = prepare(session, params)?;
    let baked = run(&job, &BakeProgress::default())?;
    for (id, value) in baked.names() {
        session.scene.set_component(id, "bakedLightArea", value)?;
    }
    Ok(baked.result())
}

pub use bayleaf_render::bake::BakeProgress;

/// A bake checked and ready to run: each area's frame of the scene, settings and file, taken from
/// the session, so [`run`] needs no session and can go on another thread.
pub struct BakeJob {
    areas: Vec<PlannedArea>,
}

/// One area to bake: the scene as the bake sees it, where the area's box is in it, and its file.
struct PlannedArea {
    id: StableId,
    area: BakedLightArea,
    /// The file, relative to the project (as the component names it) and in full.
    relative: String,
    path: PathBuf,
    frame: Arc<bayleaf_render::Frame>,
    to_frame: bayleaf_core::math::Mat4,
    settings: bayleaf_render::bake::BakeSettings,
}

impl BakeJob {
    /// The steps the whole bake takes, which its [`BakeProgress`] counts up to.
    pub fn steps(&self) -> usize {
        self.areas.iter().map(|a| a.settings.steps() + bayleaf_render::bake::light_map_texels(&a.frame, a.to_frame, a.settings)).sum()
    }

    /// How many areas it bakes.
    pub fn areas(&self) -> usize {
        self.areas.len()
    }
}

/// What a finished bake made: each area's file and how long it took.
pub struct Baked {
    done: Vec<BakedArea>,
    /// Asked to stop, it left the areas after these.
    stopped: bool,
}

struct BakedArea {
    id: StableId,
    /// The area as it should be: naming its file.
    area: BakedLightArea,
    renamed: bool,
    relative: String,
    points: usize,
    seconds: f64,
}

impl Baked {
    /// Whether it was asked to stop before it baked every area.
    pub fn stopped(&self) -> bool {
        self.stopped
    }

    /// How many areas it baked.
    pub fn areas(&self) -> usize {
        self.done.len()
    }

    /// The areas to point at the files baked for them (they named none before), with each one's
    /// new value for `scene.component.set` (component `bakedLightArea`).
    pub fn names(&self) -> Vec<(StableId, Value)> {
        self.done.iter().filter(|a| a.renamed).filter_map(|a| serde_json::to_value(&a.area).ok().map(|value| (a.id, value))).collect()
    }

    /// What `light.bake` returns.
    pub fn result(&self) -> Value {
        let baked: Vec<Value> = self.done.iter().map(|a| json!({ "id": a.id, "path": a.relative, "points": a.points, "seconds": a.seconds })).collect();
        json!({ "baked": baked })
    }
}

/// Checks a bake as `light.bake` takes its params and takes what it needs from the session,
/// writing nothing: refused as the command is, when there is no area or a file is not allowed.
pub fn prepare(session: &Session, params: &Value) -> Result<BakeJob, CommandError> {
    let p: BakeParams = parse(params)?;
    let areas: Vec<(StableId, BakedLightArea)> = session
        .scene
        .world_matrices()
        .into_iter()
        .filter(|(id, _)| p.id.is_none_or(|wanted| wanted == *id))
        .filter_map(|(id, _)| session.scene.get::<BakedLightArea>(id).map(|area| (id, area.clone())))
        .collect();
    if areas.is_empty() {
        return Err(CommandError::Said(match p.id {
            Some(id) => crate::msg!("object {id} has no Baked Light Area", id = id),
            None => crate::msg!("the scene has no Baked Light Area to bake"),
        }));
    }
    // Every file is checked before any work.
    let mut taken = Vec::new();
    let mut planned = Vec::new();
    for (id, area) in areas {
        let relative = if area.baked.is_empty() { beside_scene(session, &taken)? } else { area.baked.clone() };
        let path = session.allowed(&session.script_dir().join(&relative), Access::Write)?;
        taken.push(relative.clone());
        planned.push((id, area, relative, path));
    }
    let mut areas = Vec::new();
    for (id, area, relative, path) in planned {
        let world = session.scene.world_matrix(id).ok_or_else(|| CommandError::Failed(format!("object {id} has no place")))?;
        let size = [0, 1, 2].map(|axis| (world.col(axis).truncate().length() * f64::from(area.size[axis])) as f32);
        let counts = area.counts(size);
        let (centre, radius) = (world.transform_point3(bayleaf_core::math::DVec3::ZERO), size.iter().fold(1.0f32, |a, b| a.max(*b)));
        let camera = bayleaf_render::CameraView::framing(centre, radius, 1.0);
        let frame = scene_frame(session, camera);
        let to_frame = bayleaf_render::bake::box_to(frame.camera.relative(world), area.size);
        let settings = bayleaf_render::bake::BakeSettings { counts, bounces: area.bounces, rays: area.rays, light_map_detail: area.light_map_detail };
        areas.push(PlannedArea { id, area, relative, path, frame: Arc::new(frame), to_frame, settings });
    }
    Ok(BakeJob { areas })
}

/// Bakes what [`prepare`] took, area by area, counting in `progress`, and writes each area's file.
/// Asked to stop (by `progress`), it stops before its next point: the areas finished before then
/// keep their new files ([`Baked::stopped`]), the one it was baking keeps the light it had.
pub fn run(job: &BakeJob, progress: &BakeProgress) -> Result<Baked, CommandError> {
    let mut done = Vec::new();
    for planned in &job.areas {
        let started = bayleaf_core::time::Instant::now();
        let Some(baked) = bayleaf_render::bake::bake_watched(&planned.frame, planned.to_frame, planned.settings, progress) else {
            return Ok(Baked { done, stopped: true });
        };
        baked.save(&planned.path)?;
        let renamed = planned.area.baked != planned.relative;
        let area = BakedLightArea { baked: planned.relative.clone(), ..planned.area.clone() };
        let (points, seconds) = (baked.points(), started.elapsed().as_secs_f64());
        done.push(BakedArea { id: planned.id, area, renamed, relative: planned.relative.clone(), points, seconds });
    }
    Ok(Baked { done, stopped: false })
}

/// A baked light file beside the open scene, relative to the project, that no area names yet.
fn beside_scene(session: &Session, taken: &[String]) -> Result<String, CommandError> {
    let scene = session.scene_path().ok_or_else(|| CommandError::Said(crate::msg!("save the scene first: its baked light is written beside it")))?;
    let folder = scene.parent().unwrap_or(Path::new(""));
    let stem = scene.file_stem().map_or_else(|| "Scene".to_owned(), |s| s.to_string_lossy().into_owned());
    let base = session.script_dir();
    let relative = |name: String| -> String {
        let full: PathBuf = folder.join(name);
        full.strip_prefix(&base).unwrap_or(&full).to_string_lossy().replace('\\', "/")
    };
    let named =
        (1..)
            .map(|n| {
                if n == 1 {
                    format!("{stem} light.{}", bayleaf_scene::baked::EXTENSION)
                } else {
                    format!("{stem} light {n}.{}", bayleaf_scene::baked::EXTENSION)
                }
            })
            .map(relative)
            .find(|candidate| {
                !taken.contains(candidate)
                    && !session.scene.world_matrices().iter().any(|(id, _)| session.scene.get::<BakedLightArea>(*id).is_some_and(|a| a.baked == *candidate))
            });
    named.ok_or_else(|| CommandError::Failed("no free name for the baked light".to_owned()))
}

/// The scene as `camera` sees it with its files, for baking: every shape, light and the sky, each
/// shape with its own mesh (not one an earlier bake's light map laid out).
fn scene_frame(session: &Session, camera: bayleaf_render::CameraView) -> bayleaf_render::Frame {
    let mut materials = session.material_library();
    materials.set_no_light_maps();
    let mut cache = bayleaf_render::assets::AssetCache::new();
    let allow = |path: &Path| session.allowed(path, Access::Read).map_err(|e| e.to_string());
    let mut assets = bayleaf_render::FileAssets::new(session.script_dir(), &mut materials, &mut cache, &allow);
    let graphics = crate::project_cmds::settings_of(session).graphics;
    let effects = bayleaf_render::Effects { show: false, allowed: graphics.effects.render(), camera: None };
    let options = bayleaf_render::FrameOptions { shadows: graphics.shadows(), effects, ..bayleaf_render::FrameOptions::DEFAULT };
    bayleaf_render::extract_with(&session.scene, camera, options, &mut assets)
}

/// Mends the baked light files the open scene's areas name that are not there, as a scene baked
/// before a relative scene path was read from the project folder names them: from the scene's
/// folder (`lab light.bbake` for `scenes/lab light.bbake`). The file is looked for there, then
/// beside the scene under the name a bake gives it (`<scene> light.bbake`, when no other area
/// names that); each area found is pointed at its file from the project folder. Returns what it
/// mended, for the console and `scene.open`'s warnings; the scene is changed then, so its next
/// save keeps the names. A file that is nowhere is left to the drawing's own warning.
pub(crate) fn mend_names(session: &mut Session) -> Vec<bayleaf_core::message::Message> {
    let Some(scene) = session.scene_path().map(Path::to_path_buf) else { return Vec::new() };
    let folder = scene.parent().unwrap_or(Path::new("")).to_path_buf();
    let stem = scene.file_stem().map_or_else(|| "Scene".to_owned(), |s| s.to_string_lossy().into_owned());
    let base = session.script_dir();
    let there = |session: &Session, path: &Path| session.allowed(path, Access::Read).is_ok_and(|path| path.is_file());
    let relative = |full: &Path| full.strip_prefix(&base).unwrap_or(full).to_string_lossy().replace('\\', "/");
    let areas: Vec<(StableId, BakedLightArea)> =
        session.scene.world_matrices().into_iter().filter_map(|(id, _)| session.scene.get::<BakedLightArea>(id).map(|area| (id, area.clone()))).collect();
    let mut mended = Vec::new();
    for (id, area) in &areas {
        if area.baked.is_empty() || there(session, &base.join(bayleaf_core::files::tidy_named(&area.baked))) {
            continue;
        }
        let from_scene = folder.join(bayleaf_core::files::tidy_named(&area.baked));
        let by_bake = folder.join(format!("{stem} light.{}", bayleaf_scene::baked::EXTENSION));
        let named_elsewhere = |name: &str| areas.iter().any(|(other, a)| other != id && a.baked == name);
        let found = if there(session, &from_scene) {
            Some(relative(&from_scene))
        } else if there(session, &by_bake) && !named_elsewhere(&relative(&by_bake)) {
            Some(relative(&by_bake))
        } else {
            None
        };
        let Some(found) = found.filter(|found| *found != area.baked) else { continue };
        let Ok(value) = serde_json::to_value(BakedLightArea { baked: found.clone(), ..area.clone() }) else { continue };
        if session.scene.set_component(*id, "bakedLightArea", value).is_ok() {
            let name = session.scene.name(*id).unwrap_or("Object").to_owned();
            mended.push(crate::msg!(
                "{name}: its baked light {named} is not in the project folder; {found} is read in its place. Save the scene to keep the new name.",
                name = name,
                named = area.baked,
                found = found,
            ));
        }
    }
    mended
}
