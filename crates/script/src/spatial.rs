//! Where the colliders scripts' rays and areas meet are ([`Spatial`]): each object's world matrix
//! and a tree of boxes around the colliders, so a ray or an area looks only at the colliders near
//! its way. The tree only picks which colliders to test; each is then tested exactly as it would be
//! on its own, so what a query finds does not depend on it.

use bayleaf_core::math::{DMat4, DVec3};

use crate::{Layout, RayShape, transform_from};

/// Colliders kept in one leaf of the tree.
const LEAF: usize = 4;

/// No node, item or place.
const NONE: u32 = u32::MAX;

/// A box from its smallest to its largest corner; either may be endless along an axis (2D shapes
/// are endless along Z), never NaN.
#[derive(Clone, Copy, Debug)]
struct Aabb {
    lo: DVec3,
    hi: DVec3,
}

impl Aabb {
    fn union(self, other: Aabb) -> Aabb {
        Aabb { lo: self.lo.min(other.lo), hi: self.hi.max(other.hi) }
    }

    fn grown(self, by: f64) -> Aabb {
        Aabb { lo: self.lo - DVec3::splat(by), hi: self.hi + DVec3::splat(by) }
    }

    fn meets(&self, other: &Aabb) -> bool {
        self.lo.cmple(other.hi).all() && other.lo.cmple(self.hi).all()
    }

    /// Whether the part of the ray `o + t d` with `0 <= t <= max` passes through the box.
    fn meets_segment(&self, o: DVec3, d: DVec3, max: f64) -> bool {
        let (mut near, mut far) = (0.0f64, max);
        for axis in 0..3 {
            if d[axis] == 0.0 {
                if o[axis] < self.lo[axis] || o[axis] > self.hi[axis] {
                    return false;
                }
            } else {
                let (a, b) = ((self.lo[axis] - o[axis]) / d[axis], (self.hi[axis] - o[axis]) / d[axis]);
                near = near.max(a.min(b));
                far = far.min(a.max(b));
                if near > far {
                    return false;
                }
            }
        }
        true
    }

    /// The largest size of a corner's coordinates that is not endless: what rounding errors scale
    /// with.
    fn size(&self) -> f64 {
        self.lo.abs().max(self.hi.abs()).to_array().into_iter().filter(|v| v.is_finite()).fold(0.0, f64::max)
    }
}

/// The box around `shape` in the space of its pose; `None` for one that bounds nothing.
fn local_box(shape: &RayShape) -> Option<Aabb> {
    let endless_z = |lo: DVec3, hi: DVec3| Aabb { lo: lo.with_z(f64::NEG_INFINITY), hi: hi.with_z(f64::INFINITY) };
    Some(match *shape {
        RayShape::Box(lo, hi) => Aabb { lo: lo.min(hi), hi: lo.max(hi) },
        RayShape::Sphere(r) => Aabb { lo: DVec3::splat(-r.abs()), hi: DVec3::splat(r.abs()) },
        RayShape::Capsule(half, r) => {
            let (half, r) = (half.abs(), r.abs());
            Aabb { lo: DVec3::new(-r, -half - r, -r), hi: DVec3::new(r, half + r, r) }
        }
        RayShape::Disc(center, r) => endless_z(center - DVec3::splat(r.abs()), center + DVec3::splat(r.abs())),
        RayShape::Stadium(center, half, r) => {
            let reach = DVec3::new(r.abs(), half.abs() + r.abs(), 0.0);
            endless_z(center - reach, center + reach)
        }
        RayShape::Polygon(ref corners) => {
            let (mut lo, mut hi) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
            for c in corners.iter() {
                let p = DVec3::new(c[0], c[1], 0.0);
                (lo, hi) = (lo.min(p), hi.max(p));
            }
            if corners.is_empty() {
                return None;
            }
            endless_z(lo, hi)
        }
        RayShape::Pieces(ref pieces) => pieces.iter().filter_map(local_box).reduce(Aabb::union)?,
        RayShape::Model(ref model, scale) => {
            let (lo, hi) = crate::model_box(model, scale);
            Aabb { lo, hi }
        }
    })
}

/// The box around a shape whose pose (only moves and turns) is `pose`, in the world; `None` when it
/// cannot be told (numbers that are not finite), so the collider is always tested. Grown a little,
/// past what rounding moves a shape's surface: a model's triangles are met in single precision.
fn world_box(pose: DMat4, shape: &RayShape) -> Option<Aabb> {
    let local = local_box(shape)?;
    if !pose.is_finite() || local.lo.is_nan() || local.hi.is_nan() {
        return None;
    }
    let (mut lo, mut hi) = (pose.w_axis.truncate(), pose.w_axis.truncate());
    for k in 0..3 {
        let axis = pose.col(k).truncate();
        let (a, b) = (local.lo[k], local.hi[k]);
        for j in 0..3 {
            let m = axis[j];
            // An axis the pose does not turn into this one adds nothing, also when it is endless.
            if m == 0.0 {
                continue;
            }
            let (x, y) = (m * a, m * b);
            lo[j] += x.min(y);
            hi[j] += x.max(y);
        }
    }
    let found = Aabb { lo, hi };
    if found.lo.is_nan() || found.hi.is_nan() || found.lo.cmpgt(found.hi).any() {
        return None;
    }
    Some(found.grown(1e-6 * (1.0 + found.size())))
}

/// A collider in the tree: its object's place and the box around it (`None` while it meets nothing:
/// gone, off, or without a shape now).
#[derive(Clone, Debug)]
struct Item {
    place: u32,
    bounds: Option<Aabb>,
    /// The box's centre, where the tree was split.
    center: DVec3,
}

#[derive(Clone, Debug)]
struct Node {
    bounds: Option<Aabb>,
    parent: u32,
    /// Two children, or (`leaf`) a run of items.
    first: u32,
    second: u32,
    leaf: bool,
}

/// How a place is reached: through an item of the tree, in the list tested always, or not at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Item(u32),
    Loose,
    Out,
}

/// Every object's world matrix, by its place, and the tree of boxes around the colliders.
#[derive(Clone, Debug, Default)]
pub(crate) struct Spatial {
    worlds: Vec<DMat4>,
    items: Vec<Item>,
    nodes: Vec<Node>,
    /// Each item's leaf.
    leaf_of: Vec<u32>,
    /// Each place's slot.
    slots: Vec<Slot>,
    /// Places tested by every query: colliders whose box cannot be told, and those that came after
    /// the tree was made.
    loose: Vec<u32>,
}

/// What a place's collider looks like now: its box, or `None` when it has a shape the tree cannot
/// bound; nothing at all when it meets nothing.
fn placed_box(layout: &Layout, worlds: &[DMat4], place: usize) -> Option<Option<Aabb>> {
    if !layout.on.get(place).copied().unwrap_or(false) {
        return None;
    }
    let spec = layout.objects.get(place)?.shape.as_ref()?;
    let (pose, shape) = spec.placed(*worlds.get(place)?);
    if pose.determinant().abs() < 1e-12 {
        return None;
    }
    Some(world_box(pose, &shape))
}

impl Spatial {
    /// The world matrices and the tree for the objects of `layout` with these transforms.
    pub(crate) fn of(layout: &Layout, transforms: &[[f32; 9]], positions: &[[f64; 3]]) -> Self {
        let mut worlds: Vec<DMat4> = Vec::with_capacity(transforms.len());
        for (i, (values, position)) in transforms.iter().zip(positions).enumerate() {
            worlds.push(world_at(layout, &worlds, i, values, *position));
        }
        let mut spatial = Spatial { slots: vec![Slot::Out; worlds.len()], worlds, ..Spatial::default() };
        for place in 0..spatial.worlds.len() {
            match placed_box(layout, &spatial.worlds, place) {
                Some(Some(bounds)) => {
                    let center = DVec3::from_array(std::array::from_fn(|j| {
                        let (a, b) = (bounds.lo[j], bounds.hi[j]);
                        if a.is_finite() && b.is_finite() { (a + b) * 0.5 } else { 0.0 }
                    }));
                    spatial.slots[place] = Slot::Item(spatial.items.len() as u32);
                    spatial.items.push(Item { place: place as u32, bounds: Some(bounds), center });
                }
                Some(None) => {
                    spatial.slots[place] = Slot::Loose;
                    spatial.loose.push(place as u32);
                }
                None => {}
            }
        }
        spatial.build();
        spatial
    }

    pub(crate) fn worlds(&self) -> &[DMat4] {
        &self.worlds
    }

    /// Makes the tree over the items, splitting each run at the middle of the longest spread of
    /// their centres.
    fn build(&mut self) {
        self.nodes.clear();
        self.leaf_of = vec![NONE; self.items.len()];
        if self.items.is_empty() {
            return;
        }
        let mut stack = vec![(0usize, self.items.len(), NONE, false)];
        while let Some((start, end, parent, second)) = stack.pop() {
            let at = self.nodes.len() as u32;
            if parent != NONE {
                let p = &mut self.nodes[parent as usize];
                if second {
                    p.second = at;
                } else {
                    p.first = at;
                }
            }
            if end - start <= LEAF {
                self.nodes.push(Node { bounds: None, parent, first: start as u32, second: (end - start) as u32, leaf: true });
                self.leaf_of[start..end].fill(at);
                self.refit_leaf(at);
                continue;
            }
            let run = &mut self.items[start..end];
            let (lo, hi) = run.iter().fold((DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)), |(lo, hi), i| (lo.min(i.center), hi.max(i.center)));
            let spread = hi - lo;
            let axis = if spread.x >= spread.y && spread.x >= spread.z {
                0
            } else if spread.y >= spread.z {
                1
            } else {
                2
            };
            let middle = run.len() / 2;
            run.select_nth_unstable_by(middle, |a, b| a.center[axis].total_cmp(&b.center[axis]));
            self.nodes.push(Node { bounds: None, parent, first: NONE, second: NONE, leaf: false });
            stack.push((start + middle, end, at, true));
            stack.push((start, start + middle, at, false));
        }
        for (index, item) in self.items.iter().enumerate() {
            if let Some(slot) = self.slots.get_mut(item.place as usize) {
                *slot = Slot::Item(index as u32);
            }
        }
        // Children come after their parents: fit the boxes from the last node back.
        for node in (0..self.nodes.len()).rev() {
            if !self.nodes[node].leaf {
                self.fit_inner(node);
            }
        }
    }

    fn refit_leaf(&mut self, node: u32) {
        let Some(n) = self.nodes.get(node as usize) else { return };
        let (start, count) = (n.first as usize, n.second as usize);
        let bounds = self.items.get(start..start + count).into_iter().flatten().filter_map(|i| i.bounds).reduce(Aabb::union);
        self.nodes[node as usize].bounds = bounds;
    }

    fn fit_inner(&mut self, node: usize) {
        let (first, second) = (self.nodes[node].first as usize, self.nodes[node].second as usize);
        let bounds = [first, second].into_iter().filter_map(|c| self.nodes.get(c).and_then(|n| n.bounds)).reduce(Aabb::union);
        self.nodes[node].bounds = bounds;
    }

    /// Gives a place's item a new box and fits the boxes above it again.
    fn refit(&mut self, item: u32, bounds: Option<Aabb>) {
        let Some(it) = self.items.get_mut(item as usize) else { return };
        it.bounds = bounds;
        let Some(&leaf) = self.leaf_of.get(item as usize) else { return };
        self.refit_leaf(leaf);
        let mut at = self.nodes.get(leaf as usize).map_or(NONE, |n| n.parent);
        while at != NONE {
            self.fit_inner(at as usize);
            at = self.nodes[at as usize].parent;
        }
    }

    /// The places of `layout` changed in the hierarchy: `from` gives each new place's old one, if
    /// its object was there. World matrices and items follow their objects; what is gone leaves the
    /// tree. The places that are new are left for [`Spatial::settle`].
    pub(crate) fn reorder(&mut self, from: &[Option<usize>]) {
        let old = self.worlds.len();
        let mut to = vec![NONE; old];
        for (new, before) in from.iter().enumerate() {
            if let Some(b) = before.filter(|b| *b < old) {
                to[b] = new as u32;
            }
        }
        self.worlds = from.iter().map(|b| b.and_then(|b| self.worlds.get(b)).copied().unwrap_or(DMat4::IDENTITY)).collect();
        let mut slots = vec![Slot::Out; from.len()];
        let mut gone = Vec::new();
        for (index, item) in self.items.iter_mut().enumerate() {
            let moved = to.get(item.place as usize).copied().unwrap_or(NONE);
            item.place = moved;
            if moved == NONE {
                if item.bounds.is_some() {
                    gone.push(index as u32);
                }
            } else {
                slots[moved as usize] = Slot::Item(index as u32);
            }
        }
        for index in gone {
            self.refit(index, None);
        }
        self.loose = self.loose.iter().filter_map(|p| to.get(*p as usize).copied().filter(|p| *p != NONE)).collect();
        for p in &self.loose {
            slots[*p as usize] = Slot::Loose;
        }
        self.slots = slots;
    }

    /// Works out again the world matrices of the places `stale` and everything under them, and
    /// their colliders' boxes. False when so much changed (or so much is loose) that making it all
    /// again is better: the caller drops it.
    pub(crate) fn settle(&mut self, layout: &Layout, transforms: &[[f32; 9]], positions: &[[f64; 3]], stale: &mut Vec<usize>) -> bool {
        if stale.is_empty() {
            return true;
        }
        if self.worlds.len() != transforms.len() || self.slots.len() != transforms.len() || stale.len() > transforms.len() / 4 + 16 {
            return false;
        }
        // The stale places and everything under them, parents before children.
        let mut dirty = vec![false; transforms.len()];
        let mut todo = std::mem::take(stale);
        while let Some(place) = todo.pop() {
            if dirty.get(place).copied().unwrap_or(true) {
                continue;
            }
            dirty[place] = true;
            todo.extend(layout.children.get(place).into_iter().flatten());
        }
        let places: Vec<usize> = dirty.iter().enumerate().filter(|(_, d)| **d).map(|(p, _)| p).collect();
        if places.len() > transforms.len() / 4 + 16 {
            return false;
        }
        for &place in &places {
            let world = world_at(layout, &self.worlds, place, &transforms[place], positions[place]);
            self.worlds[place] = world;
        }
        for &place in &places {
            let found = placed_box(layout, &self.worlds, place);
            match (self.slots[place], found) {
                (Slot::Item(item), Some(Some(bounds))) => self.refit(item, Some(bounds)),
                (Slot::Item(item), None) => self.refit(item, None),
                (Slot::Item(item), Some(None)) => {
                    self.refit(item, None);
                    self.slots[place] = Slot::Loose;
                    self.loose.push(place as u32);
                }
                (Slot::Out, Some(_)) => {
                    self.slots[place] = Slot::Loose;
                    self.loose.push(place as u32);
                }
                (Slot::Loose | Slot::Out, _) => {}
            }
        }
        self.loose.len() <= 16 + self.items.len() / 8
    }

    /// The places whose colliders the part `0..=max` of the ray `o + t d`, or a ball of `radius`
    /// along it, may meet: every collider it meets is among them.
    pub(crate) fn along(&self, o: DVec3, d: DVec3, radius: f64, max: f64) -> Vec<usize> {
        let pad = radius + 1e-6 * (1.0 + o.abs().max_element() + max * d.length());
        self.found(|bounds| bounds.grown(pad).meets_segment(o, d, max))
    }

    /// The places whose colliders may touch the box from `lo` to `hi`: every collider within it is
    /// among them.
    pub(crate) fn within(&self, lo: DVec3, hi: DVec3) -> Vec<usize> {
        let area = Aabb { lo, hi };
        self.found(|bounds| bounds.meets(&area))
    }

    fn found(&self, meets: impl Fn(&Aabb) -> bool) -> Vec<usize> {
        let mut out: Vec<usize> = self.loose.iter().map(|p| *p as usize).collect();
        let mut stack = if self.nodes.is_empty() { Vec::new() } else { vec![0u32] };
        while let Some(at) = stack.pop() {
            let node = &self.nodes[at as usize];
            if !node.bounds.is_some_and(|b| meets(&b)) {
                continue;
            }
            if node.leaf {
                let (start, count) = (node.first as usize, node.second as usize);
                for item in self.items.get(start..start + count).into_iter().flatten() {
                    if item.place != NONE && item.bounds.is_some_and(|b| meets(&b)) {
                        out.push(item.place as usize);
                    }
                }
            } else {
                stack.push(node.second);
                stack.push(node.first);
            }
        }
        out
    }
}

/// The world matrix of the object at `place`, its parent's being in `worlds` already.
fn world_at(layout: &Layout, worlds: &[DMat4], place: usize, values: &[f32; 9], position: [f64; 3]) -> DMat4 {
    let local = transform_from(values, position).matrix();
    let parent = layout.parents.get(place).copied().flatten().and_then(|p| worlds.get(p)).copied();
    parent.map_or(local, |m| m * local)
}

#[cfg(test)]
mod tests {
    use bayleaf_core::StableId;
    use bayleaf_core::math::DVec3;
    use bayleaf_scene::Scene;
    use bayleaf_scene::components::{CharacterBody, Collider, Collider2d, ColliderShape, ColliderShape2d, Transform};

    use crate::{Area, AreaKind, RayShape, ShapeFiles, WorldView};

    /// A small random number generator, the same numbers every run.
    struct Dice(u64);

    impl Dice {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }

        fn between(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (hi - lo) * self.next()
        }
    }

    /// Every collider a ray (or ball) meets, testing each one, nearest first: what
    /// `WorldView::hits` finds without the tree.
    fn every_hit(view: &WorldView, origin: DVec3, direction: DVec3, radius: f64, max: f64) -> Vec<(usize, f64, DVec3)> {
        let mut hits: Vec<(usize, f64, DVec3)> = (0..view.transforms.len())
            .filter_map(|index| view.collider(index, StableId::from_u128(0), u32::MAX))
            .filter_map(|(index, inverse, pose, shape)| {
                let (o, d) = (inverse.transform_point3(origin), inverse.transform_vector3(direction));
                let t = if radius > 0.0 { shape.swept_hit(o, d, radius) } else { shape.hit(o, d) }.filter(|t| *t <= max)?;
                let point = if radius > 0.0 { pose.transform_point3(shape.closest(o + d * t)) } else { origin + direction * t };
                Some((index, t, point))
            })
            .collect();
        hits.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        hits
    }

    /// Every collider an area meets, testing each one, in hierarchy order.
    fn every_overlap(view: &WorldView, area: &Area) -> Vec<usize> {
        (0..view.transforms.len())
            .filter_map(|index| view.collider(index, StableId::from_u128(0), u32::MAX))
            .filter(|(_, inverse, _, shape)| {
                let area = area.moved(*inverse);
                match shape {
                    RayShape::Pieces(pieces) => pieces.iter().any(|piece| area.meets(piece)),
                    shape => area.meets(shape),
                }
            })
            .map(|(index, ..)| index)
            .collect()
    }

    /// A scene of colliders of every kind, turned, scaled and some under others.
    fn scattered(dice: &mut Dice) -> Scene {
        let mut scene = Scene::new();
        let mut placed: Vec<StableId> = Vec::new();
        for i in 0..300 {
            let parent = (i % 5 == 4).then(|| placed[(dice.next() * placed.len() as f64) as usize]);
            let id = scene.create_object(parent, &format!("Thing {i}")).unwrap();
            let spread = if parent.is_some() { 3.0 } else { 40.0 };
            let place = Transform {
                position: [dice.between(-spread, spread), dice.between(-5.0, 5.0), dice.between(-spread, spread)],
                rotation: [dice.between(-90.0, 90.0) as f32, dice.between(-180.0, 180.0) as f32, dice.between(-90.0, 90.0) as f32],
                scale: [dice.between(0.5, 2.0) as f32, dice.between(0.5, 2.0) as f32, dice.between(0.5, 2.0) as f32],
            };
            scene.set(id, place).unwrap();
            let size = [dice.between(0.2, 3.0) as f32, dice.between(0.2, 3.0) as f32, dice.between(0.2, 3.0) as f32];
            match i % 7 {
                0 | 1 => scene.set(id, Collider { shape: ColliderShape::Box, size, ..Collider::default() }).unwrap(),
                2 => scene.set(id, Collider { shape: ColliderShape::Sphere, size, ..Collider::default() }).unwrap(),
                3 => scene.set(id, Collider { shape: ColliderShape::Capsule, size, offset: [0.5, 0.0, 0.0], ..Collider::default() }).unwrap(),
                4 => scene.set(id, CharacterBody::default()).unwrap(),
                5 => scene.set(id, Collider2d { shape: ColliderShape2d::Circle, size: [size[0], size[1]], ..Collider2d::default() }).unwrap(),
                _ => {}
            }
            placed.push(id);
        }
        scene
    }

    fn compare(view: &WorldView, dice: &mut Dice) {
        for _ in 0..400 {
            let origin = DVec3::new(dice.between(-50.0, 50.0), dice.between(-8.0, 8.0), dice.between(-50.0, 50.0));
            let direction = DVec3::new(dice.between(-1.0, 1.0), dice.between(-0.3, 0.3), dice.between(-1.0, 1.0)).normalize();
            let radius = if dice.next() < 0.3 { dice.between(0.1, 2.0) } else { 0.0 };
            let max = dice.between(1.0, 120.0);
            let found = view.hits(origin, direction, radius, max, StableId::from_u128(0), u32::MAX);
            assert_eq!(found, every_hit(view, origin, direction, radius, max), "a ray from {origin} along {direction}");
            let kind = if dice.next() < 0.5 { AreaKind::Ball(dice.between(0.5, 6.0)) } else { AreaKind::Box(DVec3::splat(dice.between(0.5, 4.0))) };
            let area = Area { kind, pose: bayleaf_core::math::DMat4::from_translation(origin) };
            assert_eq!(view.overlap(&area, StableId::from_u128(0), u32::MAX), every_overlap(view, &area), "an area at {origin}");
        }
    }

    #[test]
    fn rays_and_areas_meet_what_testing_every_collider_meets_also_after_objects_move() {
        let mut dice = Dice(7);
        let scene = scattered(&mut dice);
        let mut view = WorldView::of(&scene, None, &mut None, &ShapeFiles::default());
        compare(&view, &mut dice);
        assert!(view.hits(DVec3::new(-60.0, 0.0, 0.0), DVec3::X, 0.0, 200.0, StableId::from_u128(0), u32::MAX).len() > 1, "the scene is in the way");
        // Objects move (some with others under them) as a step moves them: the tree follows.
        for round in 0..6 {
            for index in (round..view.transforms.len()).step_by(37) {
                let mut values = view.transforms[index];
                values[0] += dice.between(-10.0, 10.0) as f32;
                values[4] += 30.0;
                let position = [f64::from(values[0]), view.positions[index][1], view.positions[index][2]];
                view.set(index, values, position);
            }
            view.settle();
            compare(&view, &mut dice);
        }
    }
}
