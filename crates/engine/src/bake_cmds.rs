//! Baking light (`light.bake`): each Baked Light Area's light from all around, worked out on the
//! CPU from the scene as it stands and written to its `.bbake` file, which its component then names.

use std::path::{Path, PathBuf};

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
    let mut results = Vec::new();
    for (id, mut area, relative, path) in planned {
        let started = bayleaf_core::time::Instant::now();
        let world = session.scene.world_matrix(id).ok_or_else(|| CommandError::Failed(format!("object {id} has no place")))?;
        let size = [0, 1, 2].map(|axis| (world.col(axis).truncate().length() * f64::from(area.size[axis])) as f32);
        let counts = area.counts(size);
        let (centre, radius) = (world.transform_point3(bayleaf_core::math::DVec3::ZERO), size.iter().fold(1.0f32, |a, b| a.max(*b)));
        let camera = bayleaf_render::CameraView::framing(centre, radius, 1.0);
        let frame = scene_frame(session, camera);
        let to_frame = bayleaf_render::bake::box_to(frame.camera.relative(world), area.size);
        let settings = bayleaf_render::bake::BakeSettings { counts, bounces: area.bounces, rays: area.rays };
        let baked = bayleaf_render::bake::bake(&frame, to_frame, settings);
        baked.save(&path)?;
        if area.baked != relative {
            area.baked = relative.clone();
            let value = serde_json::to_value(&area).map_err(|e| CommandError::Failed(e.to_string()))?;
            session.scene.set_component(id, "bakedLightArea", value)?;
        }
        results.push(json!({ "id": id, "path": relative, "points": baked.points(), "seconds": started.elapsed().as_secs_f64() }));
    }
    Ok(json!({ "baked": results }))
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

/// The scene as `camera` sees it with its files, for baking: every shape, light and the sky.
fn scene_frame(session: &Session, camera: bayleaf_render::CameraView) -> bayleaf_render::Frame {
    let mut materials = session.material_library();
    let mut cache = bayleaf_render::assets::AssetCache::new();
    let allow = |path: &Path| session.allowed(path, Access::Read).map_err(|e| e.to_string());
    let mut assets =
        bayleaf_render::FileAssets { base: session.script_dir(), materials: &mut materials, cache: &mut cache, allow: &allow, warnings: Vec::new() };
    let graphics = crate::project_cmds::settings_of(session).graphics;
    let effects = bayleaf_render::Effects { show: false, allowed: graphics.effects.render(), camera: None };
    let options = bayleaf_render::FrameOptions { show_grid: false, selected: None, time: 0.0, shadows: graphics.shadows(), effects };
    bayleaf_render::extract_with(&session.scene, camera, options, &mut assets)
}
