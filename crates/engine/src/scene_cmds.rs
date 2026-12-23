//! Scene commands: files, objects, hierarchy and components.

use std::path::PathBuf;

use bayleaf_core::StableId;
use bayleaf_scene::Scene;
use bayleaf_scene::components::{ScriptRef, Scripts};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "scene.new",
            label: "New Scene",
            menu: "File/New Scene",
            shortcut: "Ctrl+N",
            params: "none",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::not_playing,
            run: scene_new,
        },
        CommandSpec {
            id: "scene.open",
            label: "Open Scene…",
            menu: "File/Open Scene…",
            shortcut: "Ctrl+O",
            params: "{path}",
            prompt: Prompt::OpenScene,
            mutates: Mutates::No,
            enabled: crate::not_playing,
            run: scene_open,
        },
        CommandSpec {
            id: "scene.save",
            label: "Save Scene",
            menu: "File/Save Scene",
            shortcut: "Ctrl+S",
            params: "{force?}: writes the scene to its file, with its Terrains' changed height maps and the files plugins keep until \
                     saving. Refused when another program changed the file since it was opened or last saved, or one of those since it \
                     was read or kept (edit.changedOnDisk); force writes over them",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| {
                crate::not_playing(s)?;
                if s.scene_path.is_some() { Ok(()) } else { Err(crate::msg!("the scene has no file yet; use Save Scene As")) }
            },
            run: scene_save,
        },
        CommandSpec {
            id: "scene.saveAs",
            label: "Save Scene As…",
            menu: "File/Save Scene As…",
            shortcut: "Ctrl+Shift+S",
            params: "{path, force?}: writes the scene to path, which becomes its file; onto its own file, as scene.save",
            prompt: Prompt::SaveScene,
            mutates: Mutates::No,
            enabled: crate::not_playing,
            run: scene_save_as,
        },
        CommandSpec {
            id: "scene.render",
            label: "Render Image…",
            menu: "",
            shortcut: "",
            params: "{path?, width?, height?, camera?, view?, mode?, grid?, time?, overlays?, withoutHidden?}; writes a PNG, or without a path returns it as {png: base64} \
                     (at most 2048 on a side), with the scene's particles and interfaces. camera: an object with a camera \
                     component; view: the name of a Scene view camera the scene keeps (scene.view.list); default: the \
                     first camera in the scene, else a view framing every object. mode: how the shapes are drawn, as the \
                     Scene view's palette offers: lit (default), unlit, wireframe, litWireframe, normals or lighting (all \
                     but the lit ones without post-processing). time: the moment drawn, in seconds (0 to 600); default: \
                     the game's while it plays, else 0. overlays: true draws every physics shape's lines and every point and spot \
                     light's reach over the picture, as the Scene view draws them, the parts behind a surface fainter and \
                     dashed, and returns how many parts showed in each look as {overlays: {seen, hidden}}. withoutHidden: \
                     true leaves out what the Scene view hides (scene.view.hide), as the Scene view does; by default every \
                     object is drawn. While the game \
                     plays, the images and models a picture reads are kept for the next as a game's view keeps them, within \
                     the project's memory budgets (pack.status's memory says what is kept)",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: scene_render,
        },
        CommandSpec {
            id: "scene.objects",
            label: "List Objects",
            menu: "",
            shortcut: "",
            params: "none; returns the object tree: {id, name, children}, and active: false on an object switched off",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: scene_objects,
        },
        CommandSpec {
            id: "scene.document",
            label: "Show Scene Document",
            menu: "",
            shortcut: "",
            params: "none; returns {path, dirty, scene}: every object and component, as the scene file holds them",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: scene_document,
        },
        CommandSpec {
            id: "scene.components",
            label: "List Component Types",
            menu: "",
            shortcut: "",
            params: "none",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: scene_components,
        },
        CommandSpec {
            id: "scene.object.create",
            label: "Create Object",
            menu: "Object/Create Empty Object",
            shortcut: "Ctrl+Shift+N",
            params: "{parent?, name?, index?, components?: {name: value or null}}; returns {id}",
            prompt: Prompt::None,
            mutates: Mutates::Scene,
            enabled: always,
            run: object_create,
        },
        CommandSpec {
            id: "scene.object.delete",
            label: "Delete Object",
            menu: "Object/Delete Object",
            shortcut: "Delete",
            params: "{id}",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: object_delete,
        },
        CommandSpec {
            id: "scene.object.duplicate",
            label: "Duplicate",
            menu: "Edit/Duplicate",
            shortcut: "Ctrl+D",
            params: "{id}; the copy, with its children, goes right after the original. Returns {id}",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: object_duplicate,
        },
        CommandSpec {
            id: "scene.object.copy",
            label: "Copy",
            menu: "",
            shortcut: "",
            params: "{ids: [id, ...]}; returns the objects and their children as clipboard data for scene.object.paste",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: object_copy,
        },
        CommandSpec {
            id: "scene.object.paste",
            label: "Paste",
            menu: "",
            shortcut: "",
            params: "{objects: <data from scene.object.copy>, parent?: id, index?: n}; returns the new {ids}",
            prompt: Prompt::None,
            mutates: Mutates::Scene,
            enabled: always,
            run: object_paste,
        },
        CommandSpec {
            id: "scene.object.moveUp",
            label: "Move Up",
            menu: "Object/Move Up",
            shortcut: "Alt+ArrowUp",
            params: "{id}; moves before the previous sibling",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: |s, p| object_step(s, p, Step::Up),
        },
        CommandSpec {
            id: "scene.object.moveDown",
            label: "Move Down",
            menu: "Object/Move Down",
            shortcut: "Alt+ArrowDown",
            params: "{id}; moves after the next sibling",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: |s, p| object_step(s, p, Step::Down),
        },
        CommandSpec {
            id: "scene.object.indent",
            label: "Make Child of Previous",
            menu: "Object/Make Child of Previous",
            shortcut: "Alt+ArrowRight",
            params: "{id}; becomes the last child of the previous sibling",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: |s, p| object_step(s, p, Step::Indent),
        },
        CommandSpec {
            id: "scene.object.outdent",
            label: "Move Out of Parent",
            menu: "Object/Move Out of Parent",
            shortcut: "Alt+ArrowLeft",
            params: "{id}; moves right after its parent",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: |s, p| object_step(s, p, Step::Outdent),
        },
        CommandSpec {
            id: "scene.script.add",
            label: "Add Script",
            menu: "",
            shortcut: "",
            params: "{id, module}; module: .wasm or .bscript path relative to the project folder (or the scene file's folder outside a project); returns {index}",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: script_add,
        },
        CommandSpec {
            id: "scene.script.remove",
            label: "Remove Script",
            menu: "",
            shortcut: "",
            params: "{id, index}",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: script_remove,
        },
        CommandSpec {
            id: "scene.script.setProperty",
            label: "Set Script Property",
            menu: "",
            shortcut: "",
            params: "{id, index, name, value}: value is a number, true/false, three numbers or text, as the script declares the property (an object property: the object's name); null returns to the script's default",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: script_set_property,
        },
        CommandSpec {
            id: "scene.object.inspect",
            label: "Inspect Object",
            menu: "",
            shortcut: "",
            params: "{id}; returns {id, parent, children, active: its own switch, activeInWorld: it and every object above it switched on, components, world: {position, rotation, scale, right, up, forward}}: world is where the object is in the world, its parents' transforms taken in (rotation in Euler degrees; right, up and forward its +X, +Y and -Z, each of length 1)",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::No,
            enabled: always,
            run: object_inspect,
        },
        CommandSpec {
            id: "scene.object.find",
            label: "Find Object",
            menu: "",
            shortcut: "",
            params: "{name, parent?: id}; the objects named exactly so, under parent when given, in hierarchy order; returns {id: the first, ids: every one}, or fails when there is none",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: object_find,
        },
        CommandSpec {
            id: "scene.object.reparent",
            label: "Move Object",
            menu: "",
            shortcut: "",
            params: "{id, parent?, index?, keepWorld? = true}; parent null moves to the root",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: object_reparent,
        },
        CommandSpec {
            id: "scene.component.get",
            label: "Get Component Value",
            menu: "",
            shortcut: "",
            params: "{id, component}; returns {value}: the component's fields as scene.component.set takes them (an engine component's or a plugin's). \
                     Fails, saying why, when there is no such object, no such component type, or the object lacks it",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::No,
            enabled: always,
            run: component_get,
        },
        CommandSpec {
            id: "scene.component.set",
            label: "Set Component Value",
            menu: "",
            shortcut: "",
            params: "{id, component, value, add? = false}; with add, a component the object lacks is added first, in the same undo step",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: component_set,
        },
        CommandSpec {
            id: "scene.component.add",
            label: "Add Component",
            menu: "",
            shortcut: "",
            params: "{id, component}",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: component_add,
        },
        CommandSpec {
            id: "scene.component.remove",
            label: "Remove Component",
            menu: "",
            shortcut: "",
            params: "{id, component}",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: component_remove,
        },
        CommandSpec {
            id: "scene.component.reset",
            label: "Reset Component",
            menu: "",
            shortcut: "",
            params: "{id, component, script?}: puts every field back to its default; with script (an index, component \"scripts\") \
                     only that script's properties, to their declared defaults. On a prefab copy the prefab file's values are used \
                     instead, where the file has them. Returns {from: \"defaults\"} or {from: \"prefab\", source}",
            prompt: Prompt::SelectedObject,
            mutates: Mutates::Scene,
            enabled: always,
            run: component_reset,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: StableId,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateParams {
    #[serde(default)]
    parent: Option<StableId>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    index: Option<usize>,
    /// Components to add, by name; a null value keeps the component's default.
    #[serde(default)]
    components: std::collections::BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReparentParams {
    id: StableId,
    #[serde(default)]
    parent: Option<StableId>,
    #[serde(default)]
    index: Option<usize>,
    /// Keep the object where it is in the world (default) instead of keeping its local transform.
    #[serde(default = "yes", rename = "keepWorld")]
    keep_world: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ComponentParams {
    id: StableId,
    component: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    id: StableId,
    component: String,
    value: Value,
    /// Adds the component first when the object lacks it, in the same undo step.
    #[serde(default)]
    add: bool,
}

fn scene_new(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.no_prefab_open("a new scene")?;
    parse::<serde_json::Map<String, Value>>(params)?;
    let _ = session.replace_scene(Scene::new(), None, None);
    Ok(json!({}))
}

fn scene_open(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.no_prefab_open("opening a scene")?;
    let p: PathParams = parse(params)?;
    let path = session.allowed_in_project(&p.path, crate::confine::Access::Read)?;
    let (scene, disk) = crate::disk_changes::read_scene(&path)?;
    let objects = scene.object_count();
    let warnings = session.replace_scene(scene, Some(path), Some(disk));
    Ok(json!({ "objects": objects, "warnings": warnings }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveParams {
    /// Writes over a file another program changed since it was opened or last saved.
    #[serde(default)]
    force: bool,
}

fn scene_save(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.no_prefab_open("saving the scene")?;
    let p: SaveParams = parse(params)?;
    let path = session.scene_path.clone().ok_or_else(|| CommandError::Said(crate::msg!("the scene has no file yet; use Save Scene As")))?;
    let path = session.allowed(&path, crate::confine::Access::Write)?;
    write_scene(session, &path, p.force)?;
    session.dirty = false;
    session.mark_saved(crate::Doc::Scene);
    Ok(json!({ "path": path }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveAsParams {
    path: PathBuf,
    /// Writes over the scene's own file when another program changed it since it was opened or
    /// last saved.
    #[serde(default)]
    force: bool,
}

fn scene_save_as(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    session.no_prefab_open("saving the scene")?;
    let p: SaveAsParams = parse(params)?;
    let path = session.allowed_in_project(&p.path, crate::confine::Access::Write)?;
    write_scene(session, &path, p.force)?;
    session.set_scene_path(Some(path.clone()));
    session.dirty = false;
    session.mark_saved(crate::Doc::Scene);
    Ok(json!({ "path": path }))
}

/// Writes the scene to `path` with its height maps and the files plugins kept, unless (and not
/// `force`) `path` is the scene's own file and another program changed it since, or changed a
/// height map or kept file with unsaved changes here since it was read or kept.
fn write_scene(session: &mut Session, path: &std::path::Path, force: bool) -> Result<(), CommandError> {
    let own = session.scene_path.as_deref().is_some_and(|own| crate::disk_changes::same_file(own, path));
    if own && !force {
        crate::disk_changes::refuse_changed(&mut session.scene_disk, path)?;
    }
    if !force {
        crate::disk_changes::refuse_changed_with_scene(session, false)?;
    }
    let disk = crate::disk_changes::write_scene_file(&session.scene, path)?;
    // Its own file holds what was written even when a height map then fails to.
    if own {
        session.scene_disk = Some(disk);
    }
    crate::terrain_cmds::save_all(session)?;
    crate::plugins::held::save_all(session)?;
    session.scene_disk = Some(disk);
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenderParams {
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default = "default_width")]
    width: u32,
    #[serde(default = "default_height")]
    height: u32,
    #[serde(default)]
    camera: Option<StableId>,
    #[serde(default)]
    view: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    grid: bool,
    #[serde(default)]
    time: Option<f64>,
    #[serde(default)]
    overlays: bool,
    /// Leaves out what the Scene view hides, as it does.
    #[serde(default, rename = "withoutHidden")]
    without_hidden: bool,
}

/// Latest moment `scene.render` draws, in seconds: the particles are run up to it.
const MAX_RENDER_TIME: f64 = 600.0;
/// Step the particles are run in up to the moment drawn, in seconds.
const PARTICLE_STEP: f64 = 1.0 / 30.0;

fn default_width() -> u32 {
    1280
}

fn default_height() -> u32 {
    720
}

/// Largest image side `scene.render` accepts.
const MAX_RENDER_SIDE: u32 = 8192;

pub(crate) fn scene_render(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: RenderParams = parse(params)?;
    // Checked before any rendering work.
    let path = p.path.as_ref().map(|path| session.allowed(path, crate::confine::Access::Write)).transpose()?;
    let largest = if path.is_some() { MAX_RENDER_SIDE } else { MAX_INLINE_RENDER_SIDE };
    if !(1..=largest).contains(&p.width) || !(1..=largest).contains(&p.height) {
        return Err(CommandError::BadParams(format!("width and height must be between 1 and {largest}")));
    }
    let Drawing { image, overlays: drawn, time, source, mode, warnings, .. } = draw_scene(session, &p)?;
    match path {
        Some(path) => {
            image.write_png(&path).map_err(|e| CommandError::Failed(e.to_string()))?;
            let mut result =
                json!({ "path": path, "width": p.width, "height": p.height, "time": time, "camera": source, "mode": mode.key(), "warnings": warnings });
            if let Some(drawn) = drawn {
                result["overlays"] = drawn;
            }
            Ok(result)
        }
        None => {
            let png = image.png_bytes().map_err(|e| CommandError::Failed(e.to_string()))?;
            let mut result =
                json!({ "png": base64(&png), "width": p.width, "height": p.height, "time": time, "camera": source, "mode": mode.key(), "warnings": warnings });
            if let Some(drawn) = drawn {
                result["overlays"] = drawn;
            }
            Ok(result)
        }
    }
}

/// What [`draw_scene`] drew: the picture, with what `scene.render` says of it.
pub(crate) struct Drawing {
    image: bayleaf_render::Image,
    /// Each Camera Picture the frame drew: its file as the camera names it, and its pixels.
    pub(crate) pictures: Vec<(String, bayleaf_render::Image)>,
    overlays: Option<Value>,
    time: f64,
    source: &'static str,
    mode: bayleaf_render::DrawMode,
    pub(crate) warnings: Vec<String>,
}

/// Draws the scene as `scene.render` asks in `p` (its size already checked), its interfaces too.
/// While the game plays, from what the game keeps of the files it read, as a game's view does:
/// what it read stays for the next picture, within the project's memory budgets.
fn draw_scene(session: &mut Session, p: &RenderParams) -> Result<Drawing, CommandError> {
    let Some(mut cache) = session.play.as_mut().map(|play| std::mem::take(&mut play.drawn)) else {
        return draw_scene_from(session, p, &mut bayleaf_render::assets::AssetCache::new());
    };
    let drawn = draw_scene_from(session, p, &mut cache);
    // Each picture counts as a frame of the game: what it drew stays, older files go past the budgets.
    session.trim_kept(&mut cache);
    cache.next_frame();
    if let Some(play) = session.play.as_mut() {
        play.drawn = cache;
    }
    drawn
}

fn draw_scene_from(session: &mut Session, p: &RenderParams, cache: &mut bayleaf_render::assets::AssetCache) -> Result<Drawing, CommandError> {
    if p.time.is_some_and(|t| !(0.0..=MAX_RENDER_TIME).contains(&t)) {
        return Err(CommandError::BadParams(format!("time must be between 0 and {MAX_RENDER_TIME} seconds")));
    }
    let mode = match p.mode.as_deref() {
        None => bayleaf_render::DrawMode::Lit,
        Some(key) => bayleaf_render::DrawMode::from_key(key).ok_or_else(|| {
            let keys: Vec<&str> = bayleaf_render::DrawMode::ALL.iter().map(|m| m.key()).collect();
            CommandError::BadParams(format!("mode must be one of {}", keys.join(", ")))
        })?,
    };
    if p.camera.is_some() && p.view.is_some() {
        return Err(CommandError::BadParams("give a camera or a view, not both".to_owned()));
    }
    let view = p.view.as_deref().map(|name| crate::placing::saved_view(session, name)).transpose()?;
    // While the game plays, its moment and its particles; otherwise the particles as they would be
    // that long after the start.
    let time = p.time.unwrap_or_else(|| session.play_time());
    let started;
    let particles = match (session.particles(), p.time) {
        (Some(live), None) => live,
        _ => {
            started = particles_at(session, time);
            &started
        }
    };
    let scene = &session.scene;
    let aspect = p.width as f32 / p.height as f32;
    let viewport = bayleaf_render::Viewport::new(p.width as f32, p.height as f32);
    let (camera, source) = match (p.camera, &view) {
        (_, Some(view)) => (crate::placing::view_camera(view, aspect), "view"),
        (Some(id), None) => (
            bayleaf_render::object_camera(scene, id, viewport)
                .ok_or_else(|| CommandError::Said(crate::msg!("object {id} has no camera component", id = id)))?,
            "object",
        ),
        (None, None) => match bayleaf_render::scene_camera(scene, viewport) {
            Some(view) => (view, "scene"),
            None => {
                let (center, radius) = bayleaf_render::bounds(scene).unwrap_or((bayleaf_core::math::DVec3::ZERO, 2.0));
                (bayleaf_render::CameraView::framing(center, radius, aspect), "framing")
            }
        },
    };
    let mut materials = session.material_library();
    // Text Labels that name no font draw in the program's built-in face, where it has one.
    if !cache.fallback_tried()
        && let Some(face) = crate::font_cmds::builtin_face()
    {
        cache.set_fallback_face(face);
    }
    let allow = |path: &std::path::Path| session.allowed(path, crate::confine::Access::Read).map_err(|e| e.to_string());
    let mut assets = bayleaf_render::FileAssets::new(session.script_dir(), &mut materials, cache, &allow);
    let graphics = crate::project_cmds::settings_of(session).graphics;
    // Through a camera object, its own post-processing first; the scene's otherwise.
    let camera_object = match p.camera {
        Some(id) => Some(id),
        // A saved view is the editor's own camera: the scene's post-processing.
        None if view.is_some() => None,
        None => bayleaf_render::camera_object(scene),
    };
    let effects = bayleaf_render::Effects { show: true, allowed: graphics.effects.render(), camera: camera_object };
    // Every object, unless asked to leave out what the Scene view hides.
    let hidden = if p.without_hidden { session.hidden_in_scene_view().clone() } else { std::collections::BTreeSet::new() };
    let options = bayleaf_render::FrameOptions {
        show_grid: p.grid,
        time: time as f32,
        shadows: graphics.shadows(),
        effects,
        hidden,
        ..bayleaf_render::FrameOptions::DEFAULT
    };
    let mut frame = {
        let mut posed = crate::animation::Posed::new(&mut assets, session);
        bayleaf_render::extract_with(scene, camera, options, &mut posed)
    };
    frame.hide_covered = graphics.hide_covered;
    graphics.reflect_scene(&mut frame);
    particles.add_to(&mut frame, scene, &mut assets, crate::draw_paths(session).particles_as_sprites());
    frame.draw_as(mode);
    let mut warnings = assets.warnings;
    if !graphics.scene_reflections && mode.shows_effects() && frame.items.iter().any(|item| item.sprite.is_none() && item.text.is_none()) {
        warnings
            .push("Scene Reflections are off (settings.graphics.sceneReflections): shiny surfaces outside Reflection Volumes reflect only the sky".to_owned());
    }
    // Shiny objects that reflect Scene Reflections rather than pictures of their own (Object
    // Reflections), and why.
    let (_, left_out) = bayleaf_render::choose_objects(&frame, bayleaf_render::MAX_OBJECT_REFLECTIONS);
    for (object, why) in left_out.into_iter().filter(|(_, why)| *why != bayleaf_render::LeftOut::InVolume) {
        let name = scene.name(object).unwrap_or("an object");
        warnings.push(format!("{name} ({object}) reflects Scene Reflections, not pictures of its own (Object Reflections): {}", why.reason()));
    }
    // The interfaces, by the painter the program installed: those in the world into the frame,
    // the screen's over the picture once it is drawn (its images may show Camera Pictures).
    let mut painter = session.interface_painter.take();
    let panels = match painter.as_mut() {
        Some(painter) => world_panels(session, painter.as_mut(), &frame, p.without_hidden),
        None => {
            if has_interfaces(&session.scene) {
                warnings.push("the scene's interfaces are not in the picture: this program cannot draw them".to_owned());
            }
            Ok(Vec::new())
        }
    };
    match panels {
        Ok(panels) => frame.items.extend(panels),
        Err(error) => {
            session.interface_painter = painter;
            return Err(error);
        }
    }
    // The particles and interfaces of what the Scene view hides go too.
    if p.without_hidden {
        frame.items.retain(|item| !session.is_hidden_in_scene_view(item.object));
    }
    let rendered = render_frame(session, &frame, (p.width, p.height), p.overlays, &mut warnings);
    let rendered = match rendered {
        Ok(rendered) => rendered,
        Err(error) => {
            session.interface_painter = painter;
            return Err(error);
        }
    };
    let screen = painter.as_mut().and_then(|painter| painter.screen(session, p.width, p.height, &rendered.pictures));
    session.interface_painter = painter;
    let mut image = rendered.image;
    let drawn = rendered.depth.map(|depth| {
        let lines = overlay_lines(session, cache, frame.camera.origin, p.without_hidden);
        let drawn = bayleaf_render::overlay::draw_lines(&mut image, &frame.camera, Some(&depth), &lines);
        json!({ "seen": drawn.seen, "hidden": drawn.hidden })
    });
    if let Some(layer) = screen {
        over(&mut image.pixels, &layer);
    }
    Ok(Drawing { image, pictures: rendered.pictures, overlays: drawn, time, source, mode, warnings })
}

/// The panels of the interfaces standing in the world of `frame`. Those that show Camera Pictures
/// are painted once those are drawn: by a small frame first, in which the panels show them black.
fn world_panels(
    session: &mut Session,
    painter: &mut dyn crate::InterfacePainter,
    frame: &bayleaf_render::Frame,
    without_hidden: bool,
) -> Result<Vec<bayleaf_render::DrawItem>, CommandError> {
    let panels = painter.world(session, &frame.camera, &[]);
    if frame.pictures.is_empty() || !painter.world_names_pictures() {
        return Ok(panels);
    }
    let mut first = frame.clone();
    first.items.extend(panels);
    if without_hidden {
        first.items.retain(|item| !session.is_hidden_in_scene_view(item.object));
    }
    // What this frame has to say is said by the picture itself.
    let drawn = render_frame(session, &first, (16, 16), false, &mut Vec::new())?;
    Ok(painter.world(session, &frame.camera, &drawn.pictures))
}

/// The scene drawn as the game shows it (a small picture), for the Camera Pictures the frame draws:
/// each one's file as its camera names it and its pixels ([`Drawing::pictures`]), with what was said
/// while drawing.
pub(crate) fn draw_pictures(session: &mut Session) -> Result<Drawing, CommandError> {
    let p: RenderParams = parse(&json!({ "width": 16, "height": 16 }))?;
    draw_scene(session, &p)
}

/// Draws `frame` at `size` on a GPU without a window, with the project's drawing paths and as many
/// samples a pixel as its settings ask (fewer said in `warnings` when the GPU has not as many), and
/// reads back the picture, its Camera Pictures and, with `depth`, the depth. Camera Pictures left
/// out are said in `warnings` already, by the frame's assets.
pub(crate) fn render_frame(
    session: &Session,
    frame: &bayleaf_render::Frame,
    size: (u32, u32),
    depth: bool,
    warnings: &mut Vec<String>,
) -> Result<bayleaf_render::Rendered, CommandError> {
    let graphics = crate::project_cmds::settings_of(session).graphics;
    let gpu = bayleaf_render::HeadlessGpu::new().map_err(|e| CommandError::Failed(e.to_string()))?.with_paths(&crate::draw_paths(session).makers());
    let samples = bayleaf_render::usable_samples(graphics.samples(), gpu.supported_samples());
    if samples != graphics.samples() {
        warnings.push(format!("this GPU cannot draw {} samples a pixel, so the picture has {samples}", graphics.samples()));
    }
    gpu.render_all(frame, size.0, size.1, samples, depth).map_err(|e| CommandError::Failed(e.to_string()))
}

/// Every physics shape's lines and every point and spot light's reach, measured from `origin`, in
/// the colours a picture without the editor draws them in. A Mesh or Convex collider's model is
/// read only where the session may read.
fn overlay_lines(
    session: &Session,
    cache: &mut bayleaf_render::assets::AssetCache,
    origin: bayleaf_core::math::DVec3,
    without_hidden: bool,
) -> Vec<bayleaf_render::overlay::OverlayLine> {
    use bayleaf_render::overlay::{COLLIDER_COLOR, REACH_COLOR, TRIGGER_COLOR, collider_wire, light_reach};
    let scene = &session.scene;
    let base = session.script_dir();
    let mut model_box = |c: &bayleaf_scene::components::Collider, mesh: Option<&bayleaf_scene::components::Mesh>| {
        let path = session.allowed(&base.join(c.model_path(mesh)?), crate::confine::Access::Read).ok()?;
        let model = cache.model_node(&path, c.model_node(mesh)).ok()?;
        let (lo, hi) = (bayleaf_core::math::Vec3::from(model.min), bayleaf_core::math::Vec3::from(model.max));
        Some((hi - lo, (lo + hi) * 0.5))
    };
    let mut lines = Vec::new();
    for (id, world) in scene.active_world_matrices() {
        if without_hidden && session.is_hidden_in_scene_view(id) {
            continue;
        }
        if let Some(wire) = collider_wire(scene, id, world, &mut model_box) {
            lines.extend(wire.overlay_lines(origin, if wire.trigger { TRIGGER_COLOR } else { COLLIDER_COLOR }, 2.0));
        }
        if let Some(wire) = light_reach(scene, id, world) {
            lines.extend(wire.overlay_lines(origin, REACH_COLOR, 2.0));
        }
    }
    lines
}

/// The scene's particles `time` seconds after the start, run in small steps from it.
fn particles_at(session: &Session, time: f64) -> bayleaf_particles::Particles {
    let mut particles = bayleaf_particles::Particles::new();
    particles.set_base(session.script_dir());
    particles.step(&session.scene, 0.0);
    let mut left = time;
    while left > 0.0 {
        let step = left.min(PARTICLE_STEP);
        particles.step(&session.scene, step as f32);
        left -= step;
    }
    particles
}

/// Whether any object shows an interface.
fn has_interfaces(scene: &Scene) -> bool {
    scene.active_world_matrices().into_iter().any(|(id, _)| scene.get::<bayleaf_scene::components::Interface>(id).is_some_and(|c| !c.layout.is_empty()))
}

/// Lays `layer` (premultiplied RGBA) over `pixels` (RGBA) of the same size.
fn over(pixels: &mut [u8], layer: &[u8]) {
    if pixels.len() != layer.len() {
        return;
    }
    for (to, from) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(layer.as_chunks::<4>().0) {
        let keep = 255 - u32::from(from[3]);
        for (t, f) in to.iter_mut().zip(from) {
            *t = (u32::from(*f) + (u32::from(*t) * keep + 127) / 255).min(255) as u8;
        }
    }
}

/// Largest side of a render returned inline, without a file.
const MAX_INLINE_RENDER_SIDE: u32 = 2048;

/// Standard base64 with padding (RFC 4648), for images returned in JSON.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if i <= chunk.len() { char::from(ALPHABET[((n >> shift) & 63) as usize]) } else { '=' });
        }
    }
    out
}

fn scene_document(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let _: serde_json::Map<String, Value> = parse(params)?;
    Ok(json!({ "path": session.scene_path, "dirty": session.dirty, "scene": session.scene.to_doc() }))
}

/// The objects under `parent` and theirs; an object switched off says `"active": false`.
fn tree(scene: &Scene, parent: Option<StableId>) -> Vec<Value> {
    scene
        .children(parent)
        .iter()
        .map(|id| {
            let mut node = json!({ "id": id, "name": scene.name(*id), "children": tree(scene, Some(*id)) });
            if !scene.is_active_self(*id) {
                node["active"] = json!(false);
            }
            node
        })
        .collect()
}

fn scene_objects(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    Ok(Value::Array(tree(&session.scene, None)))
}

fn scene_components(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let mut kinds: Vec<Value> =
        session.scene.registry().kinds().iter().map(|k| json!({ "name": k.name, "label": k.label, "removable": k.removable })).collect();
    // The components of the project's plugins that are on and not built into this program.
    for plugin in session.plugins.list().iter().filter(|p| p.entry.on) {
        for key in plugin.keys().into_iter().filter(|k| session.scene.registry().find(k).is_none()) {
            let label = plugin.component(&key).map(|c| c.label.clone());
            kinds.push(json!({ "name": key, "label": label, "removable": true, "plugin": plugin.entry.id }));
        }
    }
    Ok(Value::Array(kinds))
}

fn object_create(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CreateParams = parse(params)?;
    let id = session.scene.create_object(p.parent, p.name.as_deref().unwrap_or("Object"))?;
    if p.index.is_some() {
        session.scene.reparent(id, p.parent, p.index)?;
    }
    for (component, value) in p.components {
        // A plugin's component is checked against its description and filled in.
        if crate::plugins::is_plugin_component(session, &component) {
            crate::plugins::add_component(session, id, &component, &value)?;
            continue;
        }
        if session.scene.component(id, &component).is_err() {
            session.scene.add_component(id, &component)?;
        }
        if !value.is_null() {
            session.scene.set_component(id, &component, value)?;
        }
    }
    Ok(json!({ "id": id }))
}

fn object_delete(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    let deleted = session.scene.delete_object(p.id)?;
    Ok(json!({ "deleted": deleted }))
}

/// `format` of copied objects (clipboard data).
pub const CLIPBOARD_FORMAT: &str = "bayleaf.objects";

fn object_duplicate(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    let scene = &mut session.scene;
    let objects = scene.export(&[p.id])?;
    let parent = scene.parent(p.id);
    let index = scene.children(parent).iter().position(|c| *c == p.id).map(|i| i + 1);
    let copy = *scene.import(&objects, parent, index)?.first().ok_or_else(|| CommandError::Said(crate::msg!("nothing was copied")))?;
    let name = next_name(scene, parent, scene.name(p.id).unwrap_or("Object"));
    scene.set_component(copy, "name", Value::String(name))?;
    Ok(json!({ "id": copy }))
}

/// `name` with the lowest number after it that no sibling uses: "Crate" becomes "Crate 2".
fn next_name(scene: &Scene, parent: Option<StableId>, name: &str) -> String {
    let base = match name.rsplit_once(' ') {
        Some((base, number)) if !base.is_empty() && number.parse::<u32>().is_ok() => base,
        _ => name,
    };
    let taken: Vec<&str> = scene.children(parent).iter().filter_map(|c| scene.name(*c)).collect();
    (2..).map(|n| format!("{base} {n}")).find(|candidate| !taken.contains(&candidate.as_str())).unwrap_or_else(|| base.to_owned())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CopyParams {
    ids: Vec<StableId>,
}

fn object_copy(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CopyParams = parse(params)?;
    let objects = session.scene.export(&p.ids)?;
    Ok(json!({ "format": CLIPBOARD_FORMAT, "version": bayleaf_scene::doc::VERSION, "objects": objects }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PasteParams {
    objects: Value,
    #[serde(default)]
    parent: Option<StableId>,
    #[serde(default)]
    index: Option<usize>,
}

fn object_paste(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PasteParams = parse(params)?;
    // Either the whole clipboard data or just its object list.
    let list = match &p.objects {
        Value::Object(data) if data.get("format").and_then(Value::as_str) == Some(CLIPBOARD_FORMAT) => data.get("objects").cloned().unwrap_or(Value::Null),
        Value::Object(_) => return Err(CommandError::BadParams(format!("objects must be a list or data with format \"{CLIPBOARD_FORMAT}\""))),
        other => other.clone(),
    };
    let objects: Vec<bayleaf_scene::doc::ObjectDoc> = serde_json::from_value(list).map_err(|e| CommandError::BadParams(format!("objects: {e}")))?;
    let ids = session.scene.import(&objects, p.parent, p.index)?;
    Ok(json!({ "ids": ids }))
}

fn object_inspect(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    let scene = &session.scene;
    let components: serde_json::Map<String, Value> = scene.components(p.id)?.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
    let world = scene.world_matrix(p.id).map(|m| {
        let t = bayleaf_scene::components::Transform::from_matrix(m);
        // Adding 0 makes -0 a plain 0.
        let axis = |v: bayleaf_core::math::DVec4| v.truncate().normalize_or_zero().to_array().map(|c| c + 0.0);
        json!({ "position": t.position, "rotation": t.rotation, "scale": t.scale, "right": axis(m.x_axis), "up": axis(m.y_axis), "forward": axis(-m.z_axis) })
    });
    Ok(
        json!({ "id": p.id, "parent": scene.parent(p.id), "children": scene.children(Some(p.id)), "active": scene.is_active_self(p.id), "activeInWorld": scene.is_active(p.id), "components": components, "world": world }),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FindParams {
    name: String,
    #[serde(default)]
    parent: Option<StableId>,
}

/// Objects by name, so a batch of commands or an agent can reach an object without knowing its id.
fn object_find(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FindParams = parse(params)?;
    let scene = &session.scene;
    if let Some(parent) = p.parent
        && !scene.contains(parent)
    {
        return Err(CommandError::Said(crate::msg!("no object with id {id}", id = parent)));
    }
    // Depth first, in the order the hierarchy shows.
    let mut ids = Vec::new();
    let mut stack: Vec<StableId> = scene.children(p.parent).iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        if scene.name(id) == Some(p.name.as_str()) {
            ids.push(id);
        }
        stack.extend(scene.children(Some(id)).iter().rev().copied());
    }
    let Some(first) = ids.first() else { return Err(CommandError::Said(crate::msg!("no object is named {name}", name = p.name))) };
    Ok(json!({ "id": first, "ids": ids }))
}

#[derive(Clone, Copy)]
enum Step {
    Up,
    Down,
    Indent,
    Outdent,
}

/// One-step moves in the hierarchy, for keyboards and menus. The object keeps its world placement.
fn object_step(session: &mut Session, params: &Value, step: Step) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    let scene = &session.scene;
    if !scene.contains(p.id) {
        return Err(CommandError::Said(crate::msg!("no object with id {id}", id = p.id)));
    }
    let parent = scene.parent(p.id);
    let siblings = scene.children(parent);
    let index = siblings.iter().position(|s| *s == p.id).unwrap_or(0);
    let (new_parent, new_index) = match step {
        Step::Up => (parent, Some(index.checked_sub(1).ok_or_else(|| CommandError::Said(crate::msg!("the object is already first")))?)),
        Step::Down => {
            if index + 1 >= siblings.len() {
                return Err(CommandError::Said(crate::msg!("the object is already last")));
            }
            (parent, Some(index + 1))
        }
        Step::Indent => {
            let previous = index.checked_sub(1).and_then(|i| siblings.get(i)).copied();
            (Some(previous.ok_or_else(|| CommandError::Said(crate::msg!("there is no previous object to move into")))?), None)
        }
        Step::Outdent => {
            let old_parent = parent.ok_or_else(|| CommandError::Said(crate::msg!("the object is already at the root")))?;
            let grandparent = scene.parent(old_parent);
            let at = scene.children(grandparent).iter().position(|s| *s == old_parent).map_or(0, |i| i + 1);
            (grandparent, Some(at))
        }
    };
    session.scene.reparent_keeping_world(p.id, new_parent, new_index)?;
    Ok(json!({ "parent": new_parent }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScriptAddParams {
    id: StableId,
    /// Module path relative to the project folder, or the scene file's folder outside a project.
    module: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScriptIndexParams {
    id: StableId,
    index: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScriptPropertyParams {
    id: StableId,
    index: usize,
    name: String,
    /// A value (a number, true/false, three numbers or text, as the script declares the property)
    /// sets it; null goes back to the script's declared default.
    value: Option<bayleaf_scene::components::PropertyValue>,
}

fn scripts_of(session: &Session, id: StableId) -> Result<Scripts, CommandError> {
    if !session.scene.contains(id) {
        return Err(CommandError::Said(crate::msg!("no object with id {id}", id = id)));
    }
    Ok(session.scene.get::<Scripts>(id).cloned().unwrap_or_default())
}

fn script_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ScriptAddParams = parse(params)?;
    let mut scripts = scripts_of(session, p.id)?;
    let module = p.module.replace('\\', "/");
    scripts.0.push(ScriptRef { module, properties: Default::default() });
    let index = scripts.0.len() - 1;
    session.scene.set(p.id, scripts)?;
    crate::prefab_cmds::note_override(&mut session.scene, p.id, "scripts");
    Ok(json!({ "index": index }))
}

fn script_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ScriptIndexParams = parse(params)?;
    let mut scripts = scripts_of(session, p.id)?;
    if p.index >= scripts.0.len() {
        return Err(CommandError::BadParams(format!("the object has {} scripts; there is no index {}", scripts.0.len(), p.index)));
    }
    scripts.0.remove(p.index);
    if scripts.0.is_empty() {
        session.scene.remove_component(p.id, "scripts")?;
    } else {
        session.scene.set(p.id, scripts)?;
    }
    crate::prefab_cmds::note_override(&mut session.scene, p.id, "scripts");
    Ok(json!({}))
}

fn script_set_property(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ScriptPropertyParams = parse(params)?;
    let mut scripts = scripts_of(session, p.id)?;
    let count = scripts.0.len();
    let script = scripts.0.get_mut(p.index).ok_or_else(|| CommandError::BadParams(format!("the object has {count} scripts; there is no index {}", p.index)))?;
    if p.name.is_empty() || p.name.len() > 64 {
        return Err(CommandError::BadParams("a property name has 1 to 64 bytes".to_owned()));
    }
    match p.value {
        Some(value) => {
            script.properties.insert(p.name, value);
        }
        None => {
            script.properties.remove(&p.name);
        }
    }
    session.scene.set(p.id, scripts)?;
    crate::prefab_cmds::note_override(&mut session.scene, p.id, "scripts");
    Ok(json!({}))
}

fn object_reparent(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ReparentParams = parse(params)?;
    if p.keep_world {
        session.scene.reparent_keeping_world(p.id, p.parent, p.index)?;
    } else {
        session.scene.reparent(p.id, p.parent, p.index)?;
    }
    Ok(json!({}))
}

/// One component of one object, as `scene.component.set` takes it, so an agent need not read the
/// whole object with `scene.object.inspect`.
fn component_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ComponentParams = parse(params)?;
    let value = session.scene.component(p.id, &p.component)?;
    Ok(json!({ "value": value }))
}

fn component_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetParams = parse(params)?;
    // Only with `add`: without it a missing component stays an error, which catches a set aimed
    // at the wrong object. A value that does not fit takes the added component back with it.
    if p.add && !session.scene.has_component(p.id, &p.component) {
        add_component(session, p.id, &p.component, &p.value)?;
    }
    let value = crate::plugins::checked(session, &p.component, &p.value)?.unwrap_or(p.value);
    session.scene.set_component(p.id, &p.component, value)?;
    crate::prefab_cmds::note_override(&mut session.scene, p.id, &p.component);
    Ok(json!({}))
}

fn component_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ComponentParams = parse(params)?;
    add_component(session, p.id, &p.component, &Value::Null)?;
    crate::prefab_cmds::note_override(&mut session.scene, p.id, &p.component);
    Ok(json!({}))
}

/// Adds `component` to object `id`, refused when its module is off; a plugin's component starts
/// as `value` (its defaults for null).
fn add_component(session: &mut Session, id: StableId, component: &str, value: &Value) -> Result<(), CommandError> {
    if let Some(module) = crate::modules::component_off(session, component) {
        return Err(CommandError::Failed(crate::modules::off_message(&format!("The component {component}"), module)));
    }
    if crate::plugins::is_plugin_component(session, component) {
        crate::plugins::add_component(session, id, component, value)?;
    } else {
        session.scene.add_component(id, component)?;
    }
    Ok(())
}

fn component_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ComponentParams = parse(params)?;
    session.scene.remove_component(p.id, &p.component)?;
    crate::prefab_cmds::note_override(&mut session.scene, p.id, &p.component);
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResetParams {
    id: StableId,
    component: String,
    /// One script of the `scripts` list, by index.
    #[serde(default)]
    script: Option<usize>,
}

fn component_reset(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ResetParams = parse(params)?;
    if p.component == "prefab" {
        return Err(CommandError::BadParams("the prefab link has no defaults: use scene.prefab.revert or scene.component.remove".to_owned()));
    }
    if p.script.is_some() && p.component != "scripts" {
        return Err(CommandError::BadParams("script is an index into the \"scripts\" component".to_owned()));
    }
    let current = session.scene.component(p.id, &p.component)?;
    let from_prefab = crate::prefab_cmds::reset_values(session, p.id, &p.component, p.script);
    let value = match p.script {
        None => match &from_prefab {
            Some((_, theirs)) => theirs.clone(),
            None if crate::plugins::is_plugin_component(session, &p.component) => crate::plugins::describing(session, &p.component)?.default_value(),
            None => session.scene.registry().find(&p.component).map(|kind| kind.default_value()).unwrap_or_default(),
        },
        Some(index) => {
            let mut scripts = scripts_of(session, p.id)?;
            let count = scripts.0.len();
            let script =
                scripts.0.get_mut(index).ok_or_else(|| CommandError::BadParams(format!("the object has {count} scripts; there is no index {index}")))?;
            script.properties = match &from_prefab {
                Some((_, theirs)) => serde_json::from_value::<ScriptRef>(theirs.clone()).map(|s| s.properties).unwrap_or_default(),
                None => Default::default(),
            };
            serde_json::to_value(scripts).map_err(|e| CommandError::Failed(e.to_string()))?
        }
    };
    let changed = value != current;
    if changed {
        session.scene.set_component(p.id, &p.component, value)?;
    }
    match from_prefab {
        Some((source, _)) => {
            // Back to the file's values: the copy follows the file again.
            crate::prefab_cmds::forget_override(session, p.id, &p.component);
            Ok(json!({ "from": "prefab", "source": source }))
        }
        None => {
            if changed {
                crate::prefab_cmds::note_override(&mut session.scene, p.id, &p.component);
            }
            Ok(json!({ "from": "defaults" }))
        }
    }
}

fn yes() -> bool {
    true
}
