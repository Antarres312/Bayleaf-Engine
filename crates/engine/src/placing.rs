//! Placing objects: lining several up along an axis (`scene.object.align`) and spacing them evenly
//! (`scene.object.spread`), each one undo step, by the boxes around their shapes (children
//! included); and Scene view cameras kept with the scene under names (`scene.view.list`,
//! `scene.view.save`, `scene.view.delete`, and `scene.render`'s `view`), in its settings
//! (scene format 77).

use bayleaf_core::StableId;
use bayleaf_core::math::{DVec3, Vec3};
use bayleaf_scene::components::Transform;
use bayleaf_scene::lighting::SavedView;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec = |id, label, params, mutates, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates, enabled: always, run };
    vec![
        spec(
            "scene.object.align",
            "Align Objects",
            "{ids: [id], axis: \"x\"|\"y\"|\"z\", to: \"min\"|\"center\"|\"max\"}: moves the objects (at least two) along the axis so the boxes around their shapes (children included) share their lowest side, middle or highest side, those of the box around them all; an object without shapes counts as its position. An object inside another listed one moves with it. Returns {moved}",
            Mutates::Scene,
            align,
        ),
        spec(
            "scene.object.spread",
            "Spread Objects",
            "{ids: [id], axis: \"x\"|\"y\"|\"z\"}: moves the objects (at least three) along the axis so the gaps between the boxes around their shapes are the same; the first and the last along the axis stay. Returns {moved}",
            Mutates::Scene,
            spread,
        ),
        spec(
            "scene.view.list",
            "List Saved Views",
            "none; returns {views: [{name, target, yaw, pitch, distance, flat}]}: the Scene view cameras kept with the scene, in order (the editor's Ctrl+1 to Ctrl+9 go to the first nine)",
            Mutates::No,
            view_list,
        ),
        spec(
            "scene.view.save",
            "Save View",
            "{name, target: [x, y, z], yaw?, pitch?, distance, flat?}: keeps a Scene view camera with the scene under name (replacing one of that name, else added last): it looks at target from yaw degrees around the up axis (from +Z) and pitch degrees above the horizon (-89 to 89), distance away (0.05 to 10000); flat, straight at the XY plane (2D). At most 64 views. Returns {views}",
            Mutates::Scene,
            view_save,
        ),
        spec("scene.view.delete", "Delete Saved View", "{name}: forgets the Scene view camera kept under name; returns {views}", Mutates::Scene, view_delete),
    ]
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    fn index(self) -> usize {
        match self {
            Axis::X => 0,
            Axis::Y => 1,
            Axis::Z => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Side {
    Min,
    Center,
    Max,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AlignParams {
    ids: Vec<StableId>,
    axis: Axis,
    to: Side,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpreadParams {
    ids: Vec<StableId>,
    axis: Axis,
}

/// Most objects one align or spread moves.
const MOST_OBJECTS: usize = 10_000;

/// `ids` checked (each in the scene, none twice), without those inside another of them, which move
/// with it; at least `least` must stay.
fn roots(session: &Session, ids: &[StableId], least: usize) -> Result<Vec<StableId>, CommandError> {
    if ids.len() > MOST_OBJECTS {
        return Err(CommandError::BadParams(format!("at most {MOST_OBJECTS} objects at once")));
    }
    let scene = &session.scene;
    for (n, id) in ids.iter().enumerate() {
        if !scene.contains(*id) {
            return Err(CommandError::Said(crate::msg!("no object with id {id}", id = id)));
        }
        if ids[..n].contains(id) {
            return Err(CommandError::BadParams(format!("ids lists {id} twice")));
        }
    }
    let roots: Vec<StableId> = ids.iter().copied().filter(|id| !ids.iter().any(|other| other != id && scene.is_inside(*id, *other))).collect();
    if roots.len() < least {
        return Err(CommandError::BadParams(format!("give at least {least} objects, none inside another")));
    }
    Ok(roots)
}

/// The box around each object's shapes and its children's, in the world: its lowest and highest
/// corners. An object without shapes is the point where it is.
fn boxes(session: &Session, ids: &[StableId]) -> Vec<(DVec3, DVec3)> {
    let scene = &session.scene;
    let mut materials = session.material_library();
    let mut cache = bayleaf_render::assets::AssetCache::new();
    let allow = |path: &std::path::Path| session.allowed(path, crate::confine::Access::Read).map_err(|e| e.to_string());
    let mut assets =
        bayleaf_render::FileAssets { base: session.script_dir(), materials: &mut materials, cache: &mut cache, allow: &allow, warnings: Vec::new() };
    let origin = scene.world_matrices().first().map_or(DVec3::ZERO, |(_, m)| m.w_axis.truncate());
    let camera = bayleaf_render::CameraView { origin, ..bayleaf_render::CameraView::look_at(Vec3::ONE, Vec3::ZERO, 60.0, 1.0) };
    let options = bayleaf_render::FrameOptions {
        show_grid: false,
        selected: None,
        time: 0.0,
        shadows: bayleaf_render::ShadowSettings::DEFAULT,
        effects: bayleaf_render::Effects::DEFAULT,
    };
    let frame = bayleaf_render::extract_with(scene, camera, options, &mut assets);
    ids.iter()
        .map(|id| {
            let own = frame.items.iter().filter(|i| i.object == *id || scene.is_inside(i.object, *id));
            match bayleaf_render::surface::items_box(own) {
                Some((lo, hi)) => (origin + lo.as_dvec3(), origin + hi.as_dvec3()),
                None => {
                    let at = scene.world_matrix(*id).map_or(DVec3::ZERO, |m| m.w_axis.truncate());
                    (at, at)
                }
            }
        })
        .collect()
}

/// Moves object `id` by `by` in the world (in its parent's space as its position is kept).
fn move_by(session: &mut Session, id: StableId, by: DVec3) -> Result<bool, CommandError> {
    if by.length() < 1e-12 {
        return Ok(false);
    }
    let scene = &mut session.scene;
    let in_parent = match scene.parent(id).and_then(|p| scene.world_matrix(p)) {
        Some(parent) => parent.inverse().transform_vector3(by),
        None => by,
    };
    let Some(mut transform) = scene.get::<Transform>(id).cloned() else { return Ok(false) };
    for (axis, step) in transform.position.iter_mut().zip(in_parent.to_array()) {
        *axis += step;
    }
    if !transform.position.iter().all(|p| p.is_finite()) {
        return Err(CommandError::Said(crate::msg!("the objects would move too far")));
    }
    scene.set(id, transform)?;
    Ok(true)
}

/// Where each box moves along `axis` to share the side `to` of the box around them all: how far.
fn align_offsets(boxes: &[(f64, f64)], to: Side) -> Vec<f64> {
    let low = boxes.iter().map(|b| b.0).fold(f64::INFINITY, f64::min);
    let high = boxes.iter().map(|b| b.1).fold(f64::NEG_INFINITY, f64::max);
    boxes
        .iter()
        .map(|(lo, hi)| match to {
            Side::Min => low - lo,
            Side::Max => high - hi,
            Side::Center => (low + high) * 0.5 - (lo + hi) * 0.5,
        })
        .collect()
}

/// How far each box moves along an axis so the gaps between them are equal: in the order of their
/// middles, the first and the last stay.
fn spread_offsets(boxes: &[(f64, f64)]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|a, b| (boxes[*a].0 + boxes[*a].1).total_cmp(&(boxes[*b].0 + boxes[*b].1)));
    let mut offsets = vec![0.0; boxes.len()];
    let (Some(&first), Some(&last)) = (order.first(), order.last()) else { return offsets };
    if order.len() < 3 {
        return offsets;
    }
    let span = boxes[last].1 - boxes[first].0;
    let sizes: f64 = boxes.iter().map(|(lo, hi)| hi - lo).sum();
    let gap = (span - sizes) / (order.len() - 1) as f64;
    let mut at = boxes[first].1 + gap;
    for &i in &order[1..order.len() - 1] {
        offsets[i] = at - boxes[i].0;
        at += boxes[i].1 - boxes[i].0 + gap;
    }
    offsets
}

fn shift(session: &mut Session, ids: &[StableId], axis: Axis, offsets: &[f64]) -> Result<Value, CommandError> {
    let mut moved = 0;
    for (id, by) in ids.iter().zip(offsets) {
        let mut step = DVec3::ZERO;
        step[axis.index()] = *by;
        moved += usize::from(move_by(session, *id, step)?);
    }
    Ok(json!({ "moved": moved }))
}

fn align(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: AlignParams = parse(params)?;
    let ids = roots(session, &p.ids, 2)?;
    let a = p.axis.index();
    let spans: Vec<(f64, f64)> = boxes(session, &ids).into_iter().map(|(lo, hi)| (lo[a], hi[a])).collect();
    let offsets = align_offsets(&spans, p.to);
    shift(session, &ids, p.axis, &offsets)
}

fn spread(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SpreadParams = parse(params)?;
    let ids = roots(session, &p.ids, 3)?;
    let a = p.axis.index();
    let spans: Vec<(f64, f64)> = boxes(session, &ids).into_iter().map(|(lo, hi)| (lo[a], hi[a])).collect();
    let offsets = spread_offsets(&spans);
    shift(session, &ids, p.axis, &offsets)
}

fn views(session: &Session) -> Value {
    json!({ "views": session.scene.settings().views })
}

fn view_list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    Ok(views(session))
}

fn view_save(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let view: SavedView = parse(params)?;
    view.validate().map_err(CommandError::BadParams)?;
    let mut settings = session.scene.settings().clone();
    match settings.views.iter_mut().find(|v| v.name == view.name) {
        Some(kept) => *kept = view,
        None => settings.views.push(view),
    }
    settings.validate().map_err(CommandError::BadParams)?;
    session.scene.set_settings(settings)?;
    Ok(views(session))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameParams {
    name: String,
}

fn view_delete(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: NameParams = parse(params)?;
    let mut settings = session.scene.settings().clone();
    let before = settings.views.len();
    settings.views.retain(|v| v.name != p.name);
    if settings.views.len() == before {
        return Err(CommandError::Said(crate::msg!("the scene keeps no view named {name}", name = p.name)));
    }
    session.scene.set_settings(settings)?;
    Ok(views(session))
}

/// Half the height a 3D view shows at its target, per unit of distance (its field of view is 50°),
/// so a flat view shows as much as a 3D one did.
const FLAT_SCALE: f32 = 0.466;

/// The camera a saved view looks through, for a picture `aspect` times as wide as it is high: the
/// Scene view's own camera placed as the view says.
pub fn view_camera(view: &SavedView, aspect: f32) -> bayleaf_render::CameraView {
    let target = DVec3::from(view.target);
    if view.flat {
        return bayleaf_render::CameraView::flat(target, view.distance * FLAT_SCALE, aspect);
    }
    let (sy, cy) = view.yaw.to_radians().sin_cos();
    let (sp, cp) = view.pitch.to_radians().sin_cos();
    let eye = target + (Vec3::new(cp * sy, sp, cp * cy) * view.distance).as_dvec3();
    bayleaf_render::CameraView::look_at_world(eye, target, 50.0, aspect)
}

/// The view the scene keeps under `name`.
pub(crate) fn saved_view(session: &Session, name: &str) -> Result<SavedView, CommandError> {
    session
        .scene
        .settings()
        .views
        .iter()
        .find(|v| v.name == name)
        .cloned()
        .ok_or_else(|| CommandError::Said(crate::msg!("the scene keeps no view named {name}", name = name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CommandRegistry;

    fn cube(registry: &CommandRegistry, session: &mut Session, name: &str, position: [f64; 3], scale: [f64; 3]) -> StableId {
        let mesh = json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5});
        let transform = json!({"position": position, "rotation": [0, 0, 0], "scale": scale});
        let made = registry.execute(session, "scene.object.create", &json!({"name": name, "components": {"mesh": mesh, "transform": transform}})).unwrap();
        serde_json::from_value(made["id"].clone()).unwrap()
    }

    fn x_of(session: &Session, id: StableId) -> f64 {
        session.scene.world_matrix(id).unwrap().w_axis.x
    }

    #[test]
    fn aligning_lines_up_the_boxes_sides_and_is_one_undo_step() {
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        let small = cube(&registry, &mut session, "Small", [0.0, 0.0, 0.0], [1.0; 3]);
        let wide = cube(&registry, &mut session, "Wide", [5.0, 2.0, 0.0], [3.0, 1.0, 1.0]);
        // A child inside the wide one moves with it, and is not moved twice when listed too.
        let child = cube(&registry, &mut session, "Child", [7.0, 0.0, 0.0], [1.0; 3]);
        registry.execute(&mut session, "scene.object.reparent", &json!({"id": child, "parent": wide})).unwrap();
        let before = session.scene().to_doc();
        let ids = json!([small, wide, child]);
        registry.execute(&mut session, "scene.object.align", &json!({"ids": ids, "axis": "x", "to": "min"})).unwrap();
        // The lowest x of all was the small cube's (-0.5): the wide one's box (3.5 to 6.5, and its
        // child out to 7.5) starts there now.
        assert!((x_of(&session, small) - 0.0).abs() < 1e-6, "the one already there stays");
        assert!((x_of(&session, wide) - 1.0).abs() < 1e-5, "moved so its box starts at -0.5: {}", x_of(&session, wide));
        assert!((x_of(&session, child) - 3.0).abs() < 1e-5, "the child went with it: {}", x_of(&session, child));
        assert!((session.scene.world_matrix(wide).unwrap().w_axis.y - 2.0).abs() < 1e-9, "other axes stay");
        registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
        assert_eq!(session.scene().to_doc(), before, "one undo step takes it all back");
        registry.execute(&mut session, "scene.object.align", &json!({"ids": [small, wide], "axis": "x", "to": "max"})).unwrap();
        assert!((x_of(&session, small) - 7.0).abs() < 1e-3, "the highest side is the child's (7.5): {}", x_of(&session, small));
        assert!(
            registry.execute(&mut session, "scene.object.align", &json!({"ids": [small], "axis": "x", "to": "min"})).is_err(),
            "one object has nothing to align with"
        );
    }

    #[test]
    fn spreading_leaves_equal_gaps_between_the_boxes_and_keeps_the_ends() {
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        let a = cube(&registry, &mut session, "A", [0.0, 0.0, 0.0], [1.0; 3]);
        let b = cube(&registry, &mut session, "B", [1.5, 0.0, 0.0], [2.0, 1.0, 1.0]);
        let c = cube(&registry, &mut session, "C", [10.0, 0.0, 0.0], [1.0; 3]);
        registry.execute(&mut session, "scene.object.spread", &json!({"ids": [c, a, b], "axis": "x"})).unwrap();
        let (xa, xb, xc) = (x_of(&session, a), x_of(&session, b), x_of(&session, c));
        assert!(xa.abs() < 1e-6 && (xc - 10.0).abs() < 1e-6, "the ends stay");
        let (gap1, gap2) = ((xb - 1.0) - (xa + 0.5), (xc - 0.5) - (xb + 1.0));
        assert!((gap1 - gap2).abs() < 1e-5 && gap1 > 0.0, "equal gaps: {gap1} {gap2}");
        assert!(registry.execute(&mut session, "scene.object.spread", &json!({"ids": [a, b], "axis": "x"})).is_err(), "two objects have no gap to share");
    }

    #[test]
    fn views_are_kept_with_the_scene_by_name_and_a_render_looks_through_one() {
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        let view = json!({"name": "Overview", "target": [1, 2, 3], "yaw": 30, "pitch": 20, "distance": 12});
        registry.execute(&mut session, "scene.view.save", &view).unwrap();
        registry.execute(&mut session, "scene.view.save", &json!({"name": "Side", "target": [0, 0, 0], "distance": 4, "flat": true})).unwrap();
        // Saved again under the same name, it is replaced where it was.
        let listed =
            registry.execute(&mut session, "scene.view.save", &json!({"name": "Overview", "target": [1, 2, 3], "yaw": 90, "pitch": 0, "distance": 5})).unwrap();
        let names: Vec<&str> = listed["views"].as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Overview", "Side"]);
        assert_eq!(listed["views"][0]["yaw"], 90.0);
        // Kept in the scene's file.
        let doc = session.scene().to_doc();
        let back = bayleaf_scene::Scene::from_doc(&serde_json::from_value(serde_json::to_value(&doc).unwrap()).unwrap()).unwrap();
        assert_eq!(back.settings().views.len(), 2);
        // Looking along -X at the target from 5 units away.
        let camera = view_camera(&saved_view(&session, "Overview").unwrap(), 1.0);
        assert!((camera.eye() - DVec3::new(6.0, 2.0, 3.0)).length() < 1e-4, "{:?}", camera.eye());
        for bad in [
            json!({"name": "", "target": [0, 0, 0], "distance": 1}),
            json!({"name": "Far", "target": [0, 0, 0], "distance": 1e9}),
            json!({"name": "Up", "target": [0, 0, 0], "pitch": 120, "distance": 1}),
        ] {
            assert!(registry.execute(&mut session, "scene.view.save", &bad).is_err(), "{bad}");
        }
        registry.execute(&mut session, "scene.view.delete", &json!({"name": "Side"})).unwrap();
        assert!(registry.execute(&mut session, "scene.view.delete", &json!({"name": "Side"})).is_err());
        assert!(
            registry.execute(&mut session, "scene.render", &json!({"view": "Nowhere", "width": 8, "height": 8})).is_err(),
            "a view the scene does not keep"
        );
    }

    #[test]
    fn offsets_line_up_and_space_out_spans() {
        let spans = [(0.0, 1.0), (4.0, 6.0), (2.0, 2.5)];
        let max = align_offsets(&spans, Side::Max);
        assert!(spans.iter().zip(&max).all(|(s, o)| (s.1 + o - 6.0).abs() < 1e-12));
        let center = align_offsets(&spans, Side::Center);
        assert!(spans.iter().zip(&center).all(|(s, o)| ((s.0 + s.1) * 0.5 + o - 3.0).abs() < 1e-12));
    }
}
