//! Splines (`docs/roadmap.md`, M15): the Splines module's commands, which the Scene view's Edit
//! Spline tool and the Inspector use too. Points and handles are in the object's own space, as
//! the Spline component keeps them; sampling and the nearest point are in world space, so
//! distances are world units. Everything here needs the `splines` feature; without it the
//! commands refuse. Following and spreading along splines in play and in the views are in
//! [`crate::spline_play`].

use crate::{CommandSpec, Mutates, Prompt};

/// The Splines module's commands.
pub const IDS: &[&str] = &[
    "spline.get",
    "spline.point.add",
    "spline.point.remove",
    "spline.point.move",
    "spline.handle.set",
    "spline.point.set",
    "spline.closed",
    "spline.snap",
    "spline.sample",
    "spline.nearest",
    "spline.bend.get",
    "spline.spread.makeObjects",
];

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec =
        |id, label, params, mutates, enabled, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates, enabled, run };
    let edit = |id, label, params, run| spec(id, label, params, Mutates::Scene, crate::not_playing, run);
    let read = |id, label, params, run| spec(id, label, params, Mutates::No, crate::always, run);
    vec![
        read(
            "spline.get",
            "Read Spline",
            "{id}: the object's Spline: {points: [{position, in, out, mode, roll}], closed, length, segments}; points and handles (offsets from their point) in the object's own space, each point's handle mode (corner, smooth or free) and roll in degrees, length in world units",
            imp::get,
        ),
        edit(
            "spline.point.add",
            "Add Spline Point",
            "{id, after?: index, position?: [x, y, z], world?: bool}: adds a point after the point at index (at the end unless given). Without a position it goes halfway along the segment that follows (keeping the curve's shape), or past the end on the way the spline runs; with one (the object's own space, world space with world) its handles are made smooth toward its neighbours. One undo step. Returns {index, count}",
            imp::point_add,
        ),
        edit(
            "spline.point.remove",
            "Remove Spline Point",
            "{id, index}: takes the point at index away; a Spline keeps at least two. One undo step. Returns {count}",
            imp::point_remove,
        ),
        edit(
            "spline.point.move",
            "Move Spline Point",
            "{id, index, position: [x, y, z], world?: bool}: puts the point at position (the object's own space, world space with world); its handles go with it. One undo step. Returns {position} in the object's own space",
            imp::point_move,
        ),
        edit(
            "spline.handle.set",
            "Set Spline Handle",
            "{id, index, handle: \"in\"|\"out\", offset?: [x, y, z], end?: [x, y, z], free?: bool}: sets one handle of the point at index, as an offset from the point (the object's own space) or by where its end goes (end, world space); give one of them. On a smooth point, unless free, the other handle turns to point the opposite way, keeping its length; a free point's other handle stays; a corner point becomes free. One undo step. Returns {in, out, mode}",
            imp::handle_set,
        ),
        edit(
            "spline.point.set",
            "Set Spline Point",
            "{id, index, mode?: \"corner\"|\"smooth\"|\"free\", roll?: degrees}: sets how the point's handles move and its roll; give one or both. Corner points its handles a third of the way to the neighbouring points, and they follow them (straight lines into a sharp corner); smooth turns them onto one line, opposite, each keeping its length; free leaves them. The roll turns the spline's up about its direction at the point (above 0 to the right of the way it runs), eased to the next point's; at most 3600 either way. One undo step. Returns {mode, roll, in, out}",
            imp::point_set,
        ),
        edit(
            "spline.closed",
            "Close Spline",
            "{id, closed: bool}: whether the Spline goes back from its last point to its first. One undo step. Returns {closed}",
            imp::closed,
        ),
        edit(
            "spline.snap",
            "Snap Spline to Ground",
            "{id, indices?: [index], offset?: d, distance?: d = 1000}: drops each point (every one unless indices are given) straight down (world -Y) onto the first collider or Terrain below it, within distance, then raises it by offset; colliders of the spline's own object and the objects inside it are passed through. Needs a physics module and physics on in the project settings. Points with nothing below stay. One undo step for all of them; refused when no point has anything below. Returns {moved: [index], missed: [index]}",
            imp::snap,
        ),
        read(
            "spline.sample",
            "Sample Spline",
            "{id, distance?: d, fraction?: f}: the place distance world units along the Spline from its first point, or fraction (0 to 1) of the way; give one. A closed spline goes round again, an open one holds at its ends. Returns {position, direction, up, distance, length} in world space",
            imp::sample,
        ),
        read(
            "spline.nearest",
            "Nearest Spline Point",
            "{id, point: [x, y, z]}: the place on the Spline nearest to point (world space): {position, direction, up, distance, length, gap}, gap the distance from point to it",
            imp::nearest,
        ),
        read(
            "spline.bend.get",
            "Read Bent Model",
            "{id}: how the object's Bend Along Spline lays its model along its spline, read from the files as they are: {copies, wanted, vertices, triangles, limit, capped, pieces, message, bounds: {min, max}} (bounds in world space; null for a spline of no length). wanted is how many copies the spline's length asks for; past limit vertices the rest are left out, capped says so and message says why. pieces is how many pieces along the spline it is drawn in, each left out when out of view",
            imp::bend_get,
        ),
        edit(
            "spline.spread.makeObjects",
            "Turn Spread into Objects",
            "{id, collider?: \"none\"|\"box\"|\"mesh\"|\"convex\" = \"mesh\"}: turns the object's Spread Along Spline into child objects, one for each copy where it is drawn: a Mesh of its model with a Collider of that shape (the model's triangles unless said), or a linked copy of its prefab. The Spread Along Spline is taken away. At most 2000 objects. One undo step. Returns {ids, count}",
            imp::spread_make_objects,
        ),
    ]
}

#[cfg(feature = "splines")]
pub(crate) use imp::{local_curve, named};

/// What the views last drew of object `id`'s Bend Along Spline says, when the vertex limit left
/// copies of its model out; nothing without the splines module.
pub fn bend_note(session: &crate::Session, id: bayleaf_core::StableId) -> Option<String> {
    #[cfg(feature = "splines")]
    return crate::spline_bend::note(session, id);
    #[cfg(not(feature = "splines"))]
    {
        let _ = (session, id);
        None
    }
}

#[cfg(feature = "splines")]
mod imp {
    use bayleaf_core::StableId;
    use bayleaf_core::math::{DMat4, DVec3};
    use bayleaf_scene::Scene;
    use bayleaf_scene::spline::{HandleMode, MAX_ROLL, Spline, SplinePoint};
    use bayleaf_spline::{Curve, Point, Sample};
    use serde::Deserialize;
    use serde_json::{Value, json};

    use crate::{CommandError, Session, parse};

    // The scene keeps no more points than a curve can take.
    const _: () = assert!(bayleaf_scene::spline::MAX_POINTS <= bayleaf_spline::MAX_POINTS);

    /// The first object named `name`, in hierarchy order.
    pub(crate) fn named(scene: &Scene, name: &str) -> Option<StableId> {
        let name = name.trim();
        scene.world_matrices().into_iter().map(|(id, _)| id).find(|id| scene.name(*id) == Some(name))
    }

    fn point(p: &SplinePoint) -> Point {
        Point { position: DVec3::from(p.position), in_handle: DVec3::from(p.in_handle), out_handle: DVec3::from(p.out_handle), roll: p.roll.to_radians() }
    }

    /// The positions of the points before and after point `i`, going round when the spline is closed.
    fn neighbours(spline: &Spline, i: usize) -> (Option<DVec3>, Option<DVec3>) {
        let n = spline.points.len();
        let at = |j: usize| spline.points.get(j).map(|p| DVec3::from(p.position));
        let before = if i > 0 {
            at(i - 1)
        } else if spline.closed && n > 2 {
            at(n - 1)
        } else {
            None
        };
        let after = if i + 1 < n {
            at(i + 1)
        } else if spline.closed && n > 2 {
            at(0)
        } else {
            None
        };
        (before, after)
    }

    /// Points each corner's handles at its neighbours as they now are.
    pub(crate) fn fit_corners(spline: &mut Spline) {
        for i in 0..spline.points.len() {
            if spline.points[i].mode != HandleMode::Corner {
                continue;
            }
            let (before, after) = neighbours(spline, i);
            let (in_handle, out_handle) = bayleaf_spline::corner_handles(before, DVec3::from(spline.points[i].position), after);
            spline.points[i].in_handle = in_handle.to_array();
            spline.points[i].out_handle = out_handle.to_array();
        }
    }

    /// The curve a Spline makes in its object's own space.
    pub(crate) fn local_curve(spline: &Spline) -> Option<Curve> {
        Curve::new(spline.points.iter().map(point).collect(), spline.closed).ok()
    }

    /// The curve object `id`'s Spline makes in world space; `None` without a Spline, or when its
    /// placement takes it out of reach.
    fn world_curve(scene: &Scene, id: StableId) -> Option<Curve> {
        let spline = scene.get::<Spline>(id)?;
        local_curve(spline)?.transformed(scene.world_matrix(id)?).ok()
    }

    fn spline_of(session: &Session, id: StableId) -> Result<Spline, CommandError> {
        session.scene.get::<Spline>(id).cloned().ok_or_else(|| CommandError::Said(crate::msg!("object {id} has no Spline", id = id)))
    }

    fn measured(session: &Session, id: StableId) -> Result<Curve, CommandError> {
        spline_of(session, id)?;
        let curve = world_curve(&session.scene, id)
            .ok_or_else(|| CommandError::Said(crate::msg!("object {id}'s Spline is out of reach where it is placed", id = id)))?;
        if curve.points().is_empty() {
            return Err(CommandError::Said(crate::msg!("object {id}'s Spline has no points", id = id)));
        }
        Ok(curve)
    }

    /// Object `id`'s world matrix, and its inverse; refused when it is scaled to nothing.
    fn placement(session: &Session, id: StableId) -> Result<(DMat4, DMat4), CommandError> {
        let world = session.scene.world_matrix(id).unwrap_or(DMat4::IDENTITY);
        // A determinant that is not a number counts as nothing too.
        if world.determinant().abs().partial_cmp(&1e-18) != Some(std::cmp::Ordering::Greater) {
            return Err(CommandError::Said(crate::msg!("object {id} is scaled to nothing, so points cannot be placed in it", id = id)));
        }
        Ok((world, world.inverse()))
    }

    fn finite(v: [f64; 3], what: &str) -> Result<DVec3, CommandError> {
        if v.iter().all(|c| c.is_finite()) { Ok(DVec3::from(v)) } else { Err(CommandError::BadParams(format!("{what} must be finite numbers"))) }
    }

    /// Writes the spline back, its corners first pointed at their neighbours.
    fn write(session: &mut Session, id: StableId, mut spline: Spline) -> Result<(), CommandError> {
        fit_corners(&mut spline);
        session.scene.set(id, spline).map_err(CommandError::from)
    }

    fn point_json(p: &SplinePoint) -> Value {
        json!({ "position": p.position, "in": p.in_handle, "out": p.out_handle, "mode": p.mode.name(), "roll": p.roll })
    }

    fn sample_json(s: &Sample, length: f64) -> Value {
        json!({ "position": s.position.to_array(), "direction": s.direction.to_array(), "up": s.up.to_array(), "distance": s.distance, "length": length })
    }

    fn index_in(spline: &Spline, index: usize) -> Result<usize, CommandError> {
        if index < spline.points.len() {
            Ok(index)
        } else {
            Err(CommandError::BadParams(format!("index {index} is past the Spline's {} points", spline.points.len())))
        }
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct IdParams {
        id: StableId,
    }

    pub(crate) fn get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: IdParams = parse(params)?;
        let spline = spline_of(session, p.id)?;
        let curve = world_curve(&session.scene, p.id);
        let points: Vec<Value> = spline.points.iter().map(point_json).collect();
        Ok(json!({
            "points": points,
            "closed": spline.closed,
            "length": curve.as_ref().map(Curve::length),
            "segments": curve.as_ref().map_or(0, Curve::segments),
        }))
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct AddParams {
        id: StableId,
        after: Option<usize>,
        position: Option<[f64; 3]>,
        #[serde(default)]
        world: bool,
    }

    /// Splits the segment from `a` to `b` in half where it is, so the curve keeps its shape:
    /// `a`'s new out handle, the new point, and `b`'s new in handle.
    fn split(a: &SplinePoint, b: &SplinePoint) -> (DVec3, SplinePoint, DVec3) {
        let (p0, p3) = (DVec3::from(a.position), DVec3::from(b.position));
        let (p1, p2) = (p0 + DVec3::from(a.out_handle), p3 + DVec3::from(b.in_handle));
        let (m01, m12, m23) = ((p0 + p1) / 2.0, (p1 + p2) / 2.0, (p2 + p3) / 2.0);
        let (m012, m123) = ((m01 + m12) / 2.0, (m12 + m23) / 2.0);
        let mid = (m012 + m123) / 2.0;
        (m01 - p0, SplinePoint::new(mid.to_array(), (m012 - mid).to_array(), (m123 - mid).to_array()), m23 - p3)
    }

    /// A point past the last one, on the way the spline runs there.
    fn past_end(spline: &Spline) -> DVec3 {
        let n = spline.points.len();
        match spline.points.last().map(|p| DVec3::from(p.position)) {
            None => DVec3::ZERO,
            Some(last) if n == 1 => last + DVec3::X * 2.0,
            Some(last) => {
                let prev = DVec3::from(spline.points[n - 2].position);
                let step = last - prev;
                if step.length() > 1e-9 { last + step } else { last + DVec3::X * 2.0 }
            }
        }
    }

    pub(crate) fn point_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: AddParams = parse(params)?;
        let mut spline = spline_of(session, p.id)?;
        let n = spline.points.len();
        if let Some(after) = p.after {
            index_in(&spline, after)?;
        }
        let index = p.after.map_or(n, |a| a + 1);
        let next = if index < n {
            Some(index)
        } else if spline.closed && n >= 2 && p.after.is_some() {
            Some(0)
        } else {
            None
        };
        match (p.position, p.after, next) {
            (None, Some(after), Some(next)) => {
                let (out, middle, into) = split(&spline.points[after], &spline.points[next]);
                spline.points[after].out_handle = out.to_array();
                spline.points[next].in_handle = into.to_array();
                spline.points.insert(index, middle);
            }
            (position, _, _) => {
                let at = match position {
                    Some(v) if p.world => placement(session, p.id)?.1.transform_point3(finite(v, "position")?),
                    Some(v) => finite(v, "position")?,
                    None => past_end(&spline),
                };
                let before = index.checked_sub(1).or(if spline.closed { n.checked_sub(1) } else { None }).map(|i| DVec3::from(spline.points[i].position));
                let after = next.map(|i| DVec3::from(spline.points[i].position));
                let (in_handle, out_handle) = bayleaf_spline::smooth_handles(before, at, after);
                spline.points.insert(index, SplinePoint::new(at.to_array(), in_handle.to_array(), out_handle.to_array()));
            }
        }
        let count = spline.points.len();
        write(session, p.id, spline)?;
        Ok(json!({ "index": index, "count": count }))
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct IndexParams {
        id: StableId,
        index: usize,
    }

    pub(crate) fn point_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: IndexParams = parse(params)?;
        let mut spline = spline_of(session, p.id)?;
        index_in(&spline, p.index)?;
        if spline.points.len() <= 2 {
            return Err(CommandError::Said(crate::msg!("a Spline keeps at least two points; remove the component to take it away")));
        }
        spline.points.remove(p.index);
        let count = spline.points.len();
        write(session, p.id, spline)?;
        Ok(json!({ "count": count }))
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct MoveParams {
        id: StableId,
        index: usize,
        position: [f64; 3],
        #[serde(default)]
        world: bool,
    }

    pub(crate) fn point_move(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: MoveParams = parse(params)?;
        let mut spline = spline_of(session, p.id)?;
        let index = index_in(&spline, p.index)?;
        let mut at = finite(p.position, "position")?;
        if p.world {
            at = placement(session, p.id)?.1.transform_point3(at);
        }
        spline.points[index].position = at.to_array();
        write(session, p.id, spline)?;
        Ok(json!({ "position": at.to_array() }))
    }

    #[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
    #[serde(rename_all = "camelCase")]
    enum Handle {
        In,
        Out,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct HandleParams {
        id: StableId,
        index: usize,
        handle: Handle,
        offset: Option<[f64; 3]>,
        end: Option<[f64; 3]>,
        #[serde(default)]
        free: bool,
    }

    pub(crate) fn handle_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: HandleParams = parse(params)?;
        let mut spline = spline_of(session, p.id)?;
        let index = index_in(&spline, p.index)?;
        let at = DVec3::from(spline.points[index].position);
        let offset = match (p.offset, p.end) {
            (Some(offset), None) => finite(offset, "offset")?,
            (None, Some(end)) => placement(session, p.id)?.1.transform_point3(finite(end, "end")?) - at,
            _ => return Err(CommandError::BadParams("give one of offset and end".to_owned())),
        };
        let point = &mut spline.points[index];
        let mirror = point.mode == HandleMode::Smooth && !p.free;
        // A corner's handles follow its neighbours: one set by hand frees the point.
        if point.mode == HandleMode::Corner {
            point.mode = HandleMode::Free;
        }
        let (this, other) = match p.handle {
            Handle::In => (&mut point.in_handle, &mut point.out_handle),
            Handle::Out => (&mut point.out_handle, &mut point.in_handle),
        };
        *this = offset.to_array();
        if mirror {
            let kept = DVec3::from(*other).length();
            let away = -offset.normalize_or_zero();
            *other = if kept > 1e-12 { (away * kept).to_array() } else { (-offset).to_array() };
        }
        let result = json!({ "in": point.in_handle, "out": point.out_handle, "mode": point.mode.name() });
        write(session, p.id, spline)?;
        Ok(result)
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct PointSetParams {
        id: StableId,
        index: usize,
        mode: Option<HandleMode>,
        roll: Option<f64>,
    }

    pub(crate) fn point_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: PointSetParams = parse(params)?;
        if p.mode.is_none() && p.roll.is_none() {
            return Err(CommandError::BadParams("give a mode, a roll or both".to_owned()));
        }
        let mut spline = spline_of(session, p.id)?;
        let index = index_in(&spline, p.index)?;
        if let Some(roll) = p.roll {
            if !(roll.is_finite() && roll.abs() <= MAX_ROLL) {
                return Err(CommandError::BadParams(format!("roll must be a number of degrees between -{MAX_ROLL} and {MAX_ROLL}")));
            }
            spline.points[index].roll = roll;
        }
        if let Some(mode) = p.mode {
            let (before, after) = neighbours(&spline, index);
            let point = &mut spline.points[index];
            if mode == HandleMode::Smooth && point.mode != HandleMode::Smooth {
                let (in_handle, out_handle) =
                    bayleaf_spline::aligned_handles(DVec3::from(point.in_handle), DVec3::from(point.out_handle), before, DVec3::from(point.position), after);
                point.in_handle = in_handle.to_array();
                point.out_handle = out_handle.to_array();
            }
            point.mode = mode;
        }
        fit_corners(&mut spline);
        let point = spline.points[index];
        write(session, p.id, spline)?;
        Ok(json!({ "mode": point.mode.name(), "roll": point.roll, "in": point.in_handle, "out": point.out_handle }))
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ClosedParams {
        id: StableId,
        closed: bool,
    }

    pub(crate) fn closed(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: ClosedParams = parse(params)?;
        let mut spline = spline_of(session, p.id)?;
        spline.closed = p.closed;
        write(session, p.id, spline)?;
        Ok(json!({ "closed": p.closed }))
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct SnapParams {
        id: StableId,
        indices: Option<Vec<usize>>,
        #[serde(default)]
        offset: f64,
        distance: Option<f64>,
    }

    /// How far above a point its ray starts, so a point lying on the ground finds it again.
    const LIFT: f64 = 1e-3;

    pub(crate) fn snap(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: SnapParams = parse(params)?;
        let distance = p.distance.unwrap_or(1000.0);
        if !(p.offset.is_finite() && p.offset.abs() <= bayleaf_scene::spline::MAX_COORDINATE && distance.is_finite() && distance >= 0.0) {
            return Err(CommandError::BadParams("offset and distance must be finite numbers, distance 0 or more".to_owned()));
        }
        let mut spline = spline_of(session, p.id)?;
        let indices = match p.indices {
            Some(indices) => {
                for i in &indices {
                    index_in(&spline, *i)?;
                }
                indices
            }
            None => (0..spline.points.len()).collect(),
        };
        let (world, inverse) = placement(session, p.id)?;
        let starts: Vec<DVec3> = indices.iter().map(|i| world.transform_point3(DVec3::from(spline.points[*i].position)) + DVec3::Y * LIFT).collect();
        let grounds = ground_below(session, p.id, &starts, distance + LIFT)?;
        let (mut moved, mut missed) = (Vec::new(), Vec::new());
        for (index, ground) in indices.into_iter().zip(grounds) {
            match ground {
                Some(ground) => {
                    spline.points[index].position = inverse.transform_point3(ground + DVec3::Y * p.offset).to_array();
                    moved.push(index);
                }
                None => missed.push(index),
            }
        }
        if moved.is_empty() {
            return Err(CommandError::Said(crate::msg!("there is no collider or Terrain below the Spline's points to drop them onto")));
        }
        write(session, p.id, spline)?;
        Ok(json!({ "moved": moved, "missed": missed }))
    }

    /// Where a ray straight down from each of `starts` first meets a collider or a Terrain
    /// within `distance`, passing through object `id` and the objects inside it.
    #[cfg(any(feature = "physics", feature = "physics2d"))]
    fn ground_below(session: &Session, id: StableId, starts: &[DVec3], distance: f64) -> Result<Vec<Option<DVec3>>, CommandError> {
        let scene = &session.scene;
        let ours = |object: StableId| object == id || scene.is_inside(object, id);
        let found = crate::play::query_physics(session, |physics| {
            Some(
                starts
                    .iter()
                    .map(|start| {
                        physics
                            .raycast_all(*start, DVec3::NEG_Y, distance, bayleaf_physics::Filter::ALL, 64)
                            .into_iter()
                            .find(|hit| !ours(hit.object))
                            .map(|hit| hit.point)
                    })
                    .collect::<Vec<_>>(),
            )
        })?;
        found.ok_or_else(|| CommandError::Said(crate::msg!("snapping to the ground needs the 3D Physics or 2D Physics module turned on")))
    }

    #[cfg(not(any(feature = "physics", feature = "physics2d")))]
    fn ground_below(_: &Session, _: StableId, _: &[DVec3], _: f64) -> Result<Vec<Option<DVec3>>, CommandError> {
        Err(CommandError::Said(crate::msg!("this build has no physics module, which snapping to the ground needs")))
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct SampleParams {
        id: StableId,
        distance: Option<f64>,
        fraction: Option<f64>,
    }

    pub(crate) fn sample(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: SampleParams = parse(params)?;
        let curve = measured(session, p.id)?;
        let distance = match (p.distance, p.fraction) {
            (Some(d), None) if d.is_finite() => d,
            (None, Some(f)) if f.is_finite() => curve.length() * f,
            _ => return Err(CommandError::BadParams("give one of distance and fraction, a finite number".to_owned())),
        };
        let at = curve.sample(distance).ok_or_else(|| CommandError::Failed("the Spline could not be sampled".to_owned()))?;
        Ok(sample_json(&at, curve.length()))
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct NearestParams {
        id: StableId,
        point: [f64; 3],
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct MakeParams {
        id: StableId,
        #[serde(default)]
        collider: crate::spline_play::CopyCollider,
    }

    pub(crate) fn spread_make_objects(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: MakeParams = parse(params)?;
        let ids = crate::spline_play::spread_to_objects(session, p.id, p.collider)?;
        Ok(json!({ "count": ids.len(), "ids": ids }))
    }

    pub(crate) fn bend_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: IdParams = parse(params)?;
        crate::spline_bend::get(session, p.id)
    }

    pub(crate) fn nearest(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: NearestParams = parse(params)?;
        let to = finite(p.point, "point")?;
        let curve = measured(session, p.id)?;
        let found = curve.nearest(to).ok_or_else(|| CommandError::Failed("the Spline could not be measured".to_owned()))?;
        let mut out = sample_json(&found.sample, curve.length());
        out["gap"] = json!(found.gap);
        Ok(out)
    }
}

#[cfg(not(feature = "splines"))]
mod imp {
    use serde_json::Value;

    use crate::{CommandError, Session};

    macro_rules! refuse {
        ($($name:ident),*) => {$(
            pub(crate) fn $name(_: &mut Session, _: &Value) -> Result<Value, CommandError> {
                Err(CommandError::Said(crate::msg!("this build has no splines module")))
            }
        )*};
    }
    refuse!(get, point_add, point_remove, point_move, handle_set, point_set, closed, snap, sample, nearest, bend_get, spread_make_objects);
}
