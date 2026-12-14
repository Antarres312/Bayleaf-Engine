//! Splines (`docs/roadmap.md`, M15): the Splines module's commands, which the Scene view's Edit
//! Spline tool and the Inspector use too. Points and handles are in the object's own space, as
//! the Spline component keeps them; sampling and the nearest point are in world space, so
//! distances are world units. Everything here needs the `splines` feature; without it the
//! commands refuse. Following and spreading along splines in play and in the views are in
//! [`crate::spline_play`].

use crate::{CommandSpec, Mutates, Prompt};

/// The Splines module's commands.
pub const IDS: &[&str] =
    &["spline.get", "spline.point.add", "spline.point.remove", "spline.point.move", "spline.handle.set", "spline.closed", "spline.sample", "spline.nearest"];

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec =
        |id, label, params, mutates, enabled, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates, enabled, run };
    let edit = |id, label, params, run| spec(id, label, params, Mutates::Scene, crate::not_playing, run);
    let read = |id, label, params, run| spec(id, label, params, Mutates::No, crate::always, run);
    vec![
        read(
            "spline.get",
            "Read Spline",
            "{id}: the object's Spline: {points: [{position, in, out}], closed, length, segments}; points and handles (offsets from their point) in the object's own space, length in world units",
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
            "{id, index, handle: \"in\"|\"out\", offset?: [x, y, z], end?: [x, y, z], free?: bool}: sets one handle of the point at index, as an offset from the point (the object's own space) or by where its end goes (end, world space); give one of them. Unless free, the other handle turns to point the opposite way, keeping its length. One undo step. Returns {in, out}",
            imp::handle_set,
        ),
        edit(
            "spline.closed",
            "Close Spline",
            "{id, closed: bool}: whether the Spline goes back from its last point to its first. One undo step. Returns {closed}",
            imp::closed,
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
    ]
}

#[cfg(feature = "splines")]
pub(crate) use imp::{local_curve, named};

#[cfg(feature = "splines")]
mod imp {
    use bayleaf_core::StableId;
    use bayleaf_core::math::{DMat4, DVec3};
    use bayleaf_scene::Scene;
    use bayleaf_scene::spline::{Spline, SplinePoint};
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
        Point { position: DVec3::from(p.position), in_handle: DVec3::from(p.in_handle), out_handle: DVec3::from(p.out_handle) }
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

    fn write(session: &mut Session, id: StableId, spline: Spline) -> Result<(), CommandError> {
        session.scene.set(id, spline).map_err(CommandError::from)
    }

    fn point_json(p: &SplinePoint) -> Value {
        json!({ "position": p.position, "in": p.in_handle, "out": p.out_handle })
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
        let (this, other) = match p.handle {
            Handle::In => (&mut point.in_handle, &mut point.out_handle),
            Handle::Out => (&mut point.out_handle, &mut point.in_handle),
        };
        *this = offset.to_array();
        if !p.free {
            let kept = DVec3::from(*other).length();
            let away = -offset.normalize_or_zero();
            *other = if kept > 1e-12 { (away * kept).to_array() } else { (-offset).to_array() };
        }
        let result = json!({ "in": point.in_handle, "out": point.out_handle });
        write(session, p.id, spline)?;
        Ok(result)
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
    refuse!(get, point_add, point_remove, point_move, handle_set, closed, sample, nearest);
}
