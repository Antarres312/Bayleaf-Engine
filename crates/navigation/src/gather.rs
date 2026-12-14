//! What baking and play take from a scene: each Navigation Area's box and settings with the shapes
//! inside it, the links, and the agents.

use std::collections::HashMap;
use std::sync::Arc;

use bayleaf_assets::collision::ColliderModels;
use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, DVec2, DVec3};
use bayleaf_scene::Scene;
use bayleaf_scene::components::{
    BodyKind, CharacterBody, CharacterBody2d, Collider, Collider2d, ColliderShape, ColliderShape2d, Mesh, NavigationAgent, NavigationArea, NavigationLink,
    NavigationObstacle, ObstacleShape, RigidBody, RigidBody2d, TileMap,
};
use bayleaf_scene::tile_grid::{SolidPiece, solid_parts};
use bayleaf_scene::tiles::TileSet;

use crate::bake::{BakeSettings, Geometry, Shape2};
use crate::crowd::AgentParams;
use crate::obstacle::Obstacle;
use crate::path::{Link, LinkKind};

/// An area as the scene places it: its box's corners in its own frame (world space turned back by
/// the settings' turn about the up axis, see [`crate::bake::bake`]) and its settings.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedArea {
    pub id: StableId,
    pub min: DVec3,
    pub max: DVec3,
    pub settings: BakeSettings,
    pub area: NavigationArea,
}

/// Every Navigation Area of the scene, in hierarchy order.
pub fn areas(scene: &Scene) -> Vec<PlacedArea> {
    scene.world_matrices().into_iter().filter_map(|(id, world)| scene.get::<NavigationArea>(id).map(|area| placed(id, world, area))).collect()
}

fn placed(id: StableId, world: DMat4, area: &NavigationArea) -> PlacedArea {
    let (scale, rotation, centre) = world.to_scale_rotation_translation();
    let half = DVec3::from(area.size.map(f64::from)) * scale.abs() * 0.5;
    // Only the turn about the up axis counts: the ground stays level (flat, on its plane).
    let x = rotation * DVec3::X;
    let turn = if area.flat { x.y.atan2(x.x) } else { (-x.z).atan2(x.x) };
    let turn = if turn.is_finite() { turn } else { 0.0 };
    let centre = crate::grid::turned(area.flat, -turn, centre);
    let settings = BakeSettings {
        flat: area.flat,
        agent_radius: f64::from(area.agent_radius),
        agent_height: f64::from(area.agent_height),
        max_slope: f64::from(area.max_slope),
        step_height: f64::from(area.step_height),
        cell_size: f64::from(area.cell_size),
        turn,
        side: area.flat && area.side_view,
        jump_height: f64::from(area.jump_height),
        jump_distance: f64::from(area.jump_distance),
    };
    PlacedArea { id, min: centre - half, max: centre + half, settings, area: area.clone() }
}

/// Whether the object's collider is part of what stays still: not a trigger, not on a body that
/// moves, not an agent, a character or a Navigation Obstacle.
fn still(scene: &Scene, id: StableId) -> bool {
    let moving =
        scene.get::<RigidBody>(id).is_some_and(|b| b.kind == BodyKind::Dynamic) || scene.get::<RigidBody2d>(id).is_some_and(|b| b.kind == BodyKind::Dynamic);
    !moving
        && scene.get::<NavigationAgent>(id).is_none()
        && scene.get::<CharacterBody>(id).is_none()
        && scene.get::<CharacterBody2d>(id).is_none()
        && scene.get::<NavigationObstacle>(id).is_none()
}

/// The scene's Navigation Obstacles where they are now, standing still (the caller works out how
/// fast they go from where they were).
pub fn obstacles(scene: &Scene) -> Vec<(StableId, Obstacle)> {
    scene
        .world_matrices()
        .into_iter()
        .filter_map(|(id, world)| {
            let o = scene.get::<NavigationObstacle>(id)?;
            let (scale, rotation, _) = world.to_scale_rotation_translation();
            let obstacle = Obstacle {
                centre: world.transform_point3(DVec3::ZERO),
                half: DVec3::from(o.size.map(f64::from)) * scale.abs() * 0.5,
                rotation: rotation.normalize(),
                round: o.shape == ObstacleShape::Round,
                velocity: DVec3::ZERO,
                cuts: o.cut_paths,
            };
            Some((id, obstacle))
        })
        .collect()
}

/// What colliders' shapes are read from besides the scene: the models Mesh and Convex Colliders
/// take their shapes from, and Tile Maps' tile sets by the path the maps give them.
#[derive(Clone, Default)]
pub struct Sources {
    pub models: ColliderModels,
    pub tile_sets: HashMap<String, Arc<TileSet>>,
}

/// The shapes baking takes for an area: 3D colliders' triangles on the ground; flat, 2D colliders
/// and Tile Maps' solid tiles (on their layers that collide, as 2D physics makes them).
pub fn geometry(scene: &Scene, area: &PlacedArea, sources: &Sources) -> Geometry {
    let mut out = Geometry::default();
    for (id, world) in scene.world_matrices() {
        if !still(scene, id) {
            continue;
        }
        if area.settings.flat {
            if let Some(c) = scene.get::<Collider2d>(id).filter(|c| !c.trigger) {
                // One-way and facing up (within about 45 degrees): stood on, passed through.
                let side = c.solid_side();
                let up = world.transform_vector3(DVec3::new(side[0], side[1], 0.0)).normalize_or_zero();
                if c.one_way && up.y > 0.7 { out.one_way.push(shape_2d(c, world)) } else { out.shapes.push(shape_2d(c, world)) }
            }
            if let Some(map) = scene.get::<TileMap>(id)
                && let Some(set) = sources.tile_sets.get(&map.tile_set)
            {
                for (piece, one_way) in solid_parts(map, set) {
                    // One-way tiles facing up are stood on and passed through, as one-way colliders.
                    let up = one_way.map(|o| o.solid_side()).map(|[x, y]| world.transform_vector3(DVec3::new(x, y, 0.0)).normalize_or_zero());
                    if up.is_some_and(|up| up.y > 0.7) { out.one_way.push(tile_shape(piece, world)) } else { out.shapes.push(tile_shape(piece, world)) }
                }
            }
        } else if let Some(c) = scene.get::<Collider>(id).filter(|c| !c.trigger) {
            collider_triangles(c, scene.get::<Mesh>(id), world, &sources.models, &mut out.triangles);
        }
    }
    out
}

/// A solid piece of a Tile Map in world space, on the XY plane.
fn tile_shape(piece: SolidPiece, world: DMat4) -> Shape2 {
    let corners = match piece {
        SolidPiece::Box(lo, hi) => vec![lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]],
        SolidPiece::Outline(corners) => corners,
    };
    Shape2::Polygon(
        corners
            .into_iter()
            .map(|[x, y]| {
                let p = world.transform_point3(DVec3::new(x, y, 0.0));
                DVec2::new(p.x, p.y)
            })
            .collect(),
    )
}

/// A 2D collider's shape in world space, on the XY plane.
fn shape_2d(c: &Collider2d, world: DMat4) -> Shape2 {
    let at = |x: f64, y: f64| {
        let p = world.transform_point3(DVec3::new(x + f64::from(c.offset[0]), y + f64::from(c.offset[1]), 0.0));
        DVec2::new(p.x, p.y)
    };
    let (scale, _, _) = world.to_scale_rotation_translation();
    let grow = scale.x.abs().max(scale.y.abs());
    let (w, h) = (f64::from(c.size[0]), f64::from(c.size[1]));
    match c.shape {
        ColliderShape2d::Box => Shape2::Polygon(vec![at(-w / 2.0, -h / 2.0), at(w / 2.0, -h / 2.0), at(w / 2.0, h / 2.0), at(-w / 2.0, h / 2.0)]),
        ColliderShape2d::Circle => Shape2::Circle(at(0.0, 0.0), w / 2.0 * grow),
        ColliderShape2d::Capsule => {
            let r = w / 2.0;
            let half = (h / 2.0 - r).max(0.0);
            Shape2::Capsule(at(0.0, -half), at(0.0, half), r * grow)
        }
        ColliderShape2d::Polygon => Shape2::Polygon(c.points.iter().map(|p| at(f64::from(p[0]), f64::from(p[1]))).collect()),
    }
}

/// A 3D collider's triangles in world space; a model's shape when it has one, else a box.
fn collider_triangles(c: &Collider, mesh: Option<&Mesh>, world: DMat4, models: &ColliderModels, out: &mut Vec<[DVec3; 3]>) {
    if let Some(model) = c.model_key(mesh).and_then(|key| models.get(&key)) {
        let offset = DVec3::from(c.offset.map(f64::from));
        let point = |i: u32| model.positions.get(i as usize).map(|p| world.transform_point3(DVec3::from(p.map(f64::from)) + offset));
        out.extend(model.triangles.iter().filter_map(|t| Some([point(t[0])?, point(t[1])?, point(t[2])?])));
        return;
    }
    let (scale, rotation, translation) = world.to_scale_rotation_translation();
    let pose = DMat4::from_rotation_translation(rotation, translation);
    let offset = DVec3::from(c.offset.map(f64::from)) * scale;
    let mut size = DVec3::from(c.size.map(f64::from)) * scale.abs();
    let local = match c.shape {
        ColliderShape::Sphere => round(size.max_element() * 0.5, 0.0),
        ColliderShape::Capsule => {
            let r = size.x.max(size.z) * 0.5;
            round(r, (size.y * 0.5 - r).max(0.0))
        }
        ColliderShape::Plane => {
            size[c.plane.normal()] = 0.0;
            cuboid(size * 0.5)
        }
        _ => cuboid(size * 0.5),
    };
    out.extend(local.into_iter().map(|t| t.map(|p| pose.transform_point3(p + offset))));
}

/// A box's twelve triangles, facing out.
pub(crate) fn cuboid(h: DVec3) -> Vec<[DVec3; 3]> {
    let c = |i: usize| DVec3::new(if i & 1 == 0 { -h.x } else { h.x }, if i & 2 == 0 { -h.y } else { h.y }, if i & 4 == 0 { -h.z } else { h.z });
    const FACES: [[usize; 4]; 6] = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
    FACES.iter().flat_map(|f| [[c(f[0]), c(f[1]), c(f[2])], [c(f[0]), c(f[2]), c(f[3])]]).collect()
}

/// A ball of radius `r`, or a capsule when its halves are `half` above and below the middle.
fn round(r: f64, half: f64) -> Vec<[DVec3; 3]> {
    const AROUND: usize = 12;
    const UP: usize = 4;
    // Rings from the bottom to the top: (height, radius).
    let mut rings: Vec<(f64, f64)> = Vec::new();
    for i in 0..=UP {
        let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::FRAC_PI_2 * i as f64 / UP as f64;
        rings.push((r * a.sin() - half, r * a.cos()));
    }
    for i in 0..=UP {
        let a = std::f64::consts::FRAC_PI_2 * i as f64 / UP as f64;
        rings.push((r * a.sin() + half, r * a.cos()));
    }
    let at = |(y, rr): (f64, f64), k: usize| {
        let a = std::f64::consts::TAU * k as f64 / AROUND as f64;
        DVec3::new(rr * a.cos(), y, rr * a.sin())
    };
    let mut out = Vec::new();
    for pair in rings.windows(2) {
        for k in 0..AROUND {
            let (a, b, c, d) = (at(pair[0], k), at(pair[0], k + 1), at(pair[1], k + 1), at(pair[1], k));
            out.push([a, b, c]);
            out.push([a, c, d]);
        }
    }
    out
}

/// The scene's open Navigation Links, in world space.
pub fn links(scene: &Scene) -> Vec<Link> {
    scene
        .world_matrices()
        .into_iter()
        .filter_map(|(id, world)| {
            let link = scene.get::<NavigationLink>(id).filter(|l| l.open)?;
            Some(Link {
                from: world.transform_point3(DVec3::ZERO),
                to: world.transform_point3(DVec3::from(link.end.map(f64::from))),
                both_ways: link.both_ways,
                kind: match link.kind {
                    bayleaf_scene::components::LinkKind::Jump => LinkKind::Jump,
                    bayleaf_scene::components::LinkKind::Door => LinkKind::Door,
                },
            })
        })
        .collect()
}

/// How a Navigation Agent moves.
pub fn agent_params(agent: &NavigationAgent) -> AgentParams {
    AgentParams {
        speed: f64::from(agent.speed),
        acceleration: f64::from(agent.acceleration),
        radius: f64::from(agent.radius),
        stopping_distance: f64::from(agent.stopping_distance),
        avoid_others: agent.avoid_others,
    }
}

/// The turn about Y, in degrees, that faces an object along `velocity` (its forward is -Z).
pub fn facing(velocity: DVec3) -> Option<f64> {
    let flat = DVec2::new(velocity.x, velocity.z);
    (flat.length() > 0.05).then(|| (-flat.x).atan2(-flat.y).to_degrees())
}
