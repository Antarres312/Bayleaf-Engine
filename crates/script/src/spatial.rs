//! Where the colliders scripts' rays and areas meet are ([`Spatial`]): each object's world matrix
//! and a tree of boxes around the colliders, so a ray or an area looks only at the colliders near
//! its way. The tree only picks which colliders to test; each is then tested exactly as it would be
//! on its own, so what a query finds does not depend on it. It is made once a few rays or areas
//! were asked for: where most objects move each step, testing every collider for one ray costs less
//! than making the tree anew.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use bayleaf_core::math::{DMat4, DVec3};

use crate::{Layout, RayShape, transform_from};

/// Colliders kept in one leaf of the tree.
const LEAF: usize = 4;

/// Queries that test every collider before the tree is made: making it costs about as much.
const DIRECT: u32 = 2;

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

/// How many queries found no tree. Threads count together, so which of them makes the tree can
/// differ from run to run; what each finds cannot.
#[derive(Debug, Default)]
struct Asked(AtomicU32);

impl Clone for Asked {
    fn clone(&self) -> Self {
        Self(AtomicU32::new(self.0.load(Ordering::Relaxed)))
    }
}

/// Every object's world matrix, by its place, and the tree of boxes around the colliders once made.
#[derive(Clone, Debug, Default)]
pub(crate) struct Spatial {
    worlds: Vec<DMat4>,
    tree: OnceLock<Tree>,
    asked: Asked,
}

/// The tree of boxes around the colliders.
#[derive(Clone, Debug, Default)]
struct Tree {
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
    // As `WorldView::collider` tells: also not a number, as of an object scaled to nothing.
    let size = pose.determinant().abs();
    if size.is_nan() || size < 1e-12 {
        return None;
    }
    Some(world_box(pose, &shape))
}

impl Spatial {
    /// The world matrices of the objects of `layout` with these transforms.
    pub(crate) fn of(layout: &Layout, transforms: &[[f32; 9]], positions: &[[f64; 3]]) -> Self {
        let mut worlds: Vec<DMat4> = Vec::with_capacity(transforms.len());
        for (i, (values, position)) in transforms.iter().zip(positions).enumerate() {
            worlds.push(world_at(layout, &worlds, i, values, *position));
        }
        Self { worlds, ..Self::default() }
    }

    pub(crate) fn worlds(&self) -> &[DMat4] {
        &self.worlds
    }

    /// The tree, made when enough queries asked for it; `None` when this one tests every collider.
    fn tree(&self, layout: &Layout) -> Option<&Tree> {
        if self.tree.get().is_none() && self.asked.0.fetch_add(1, Ordering::Relaxed) < DIRECT {
            return None;
        }
        Some(self.tree.get_or_init(|| Tree::of(layout, &self.worlds)))
    }

    /// The places of `layout` changed in the hierarchy: `from` gives each new place's old one, if
    /// its object was there. World matrices and colliders follow their objects; what is gone leaves
    /// the tree. The places that are new are left for [`Spatial::settle`].
    pub(crate) fn reorder(&mut self, from: &[Option<usize>]) {
        let old = self.worlds.len();
        self.worlds = from.iter().map(|b| b.and_then(|b| self.worlds.get(b)).copied().unwrap_or(DMat4::IDENTITY)).collect();
        if let Some(tree) = self.tree.get_mut() {
            tree.reorder(from, old);
        }
    }

    /// Works out again the world matrices of the places `stale` and everything under them, and
    /// their colliders' boxes. False when so much changed that making it all again is better: the
    /// caller drops it.
    pub(crate) fn settle(&mut self, layout: &Layout, transforms: &[[f32; 9]], positions: &[[f64; 3]], stale: &mut Vec<usize>) -> bool {
        if stale.is_empty() {
            return true;
        }
        if self.worlds.len() != transforms.len() || stale.len() > transforms.len() / 4 + 16 {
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
        if self.tree.get_mut().is_some_and(|tree| !tree.follow(layout, &self.worlds, &places)) {
            self.tree.take();
        }
        true
    }

    /// The places whose colliders the part `0..=max` of the ray `o + t d`, or a ball of `radius`
    /// along it, may meet: every collider it meets is among them.
    pub(crate) fn along(&self, layout: &Layout, o: DVec3, d: DVec3, radius: f64, max: f64) -> Vec<usize> {
        // Room for rounding, which grows with how far out the ray starts and the shape is; the boxes
        // have the shape's part in them. Not with `max`: games cast rays without an end.
        let pad = radius + 1e-6 * (1.0 + o.abs().max_element());
        self.found(layout, |bounds| bounds.grown(pad).meets_segment(o, d, max))
    }

    /// The places whose colliders may touch the box from `lo` to `hi`: every collider within it is
    /// among them.
    pub(crate) fn within(&self, layout: &Layout, lo: DVec3, hi: DVec3) -> Vec<usize> {
        let area = Aabb { lo, hi };
        self.found(layout, |bounds| bounds.meets(&area))
    }

    fn found(&self, layout: &Layout, meets: impl Fn(&Aabb) -> bool) -> Vec<usize> {
        self.tree(layout).map_or_else(|| (0..self.worlds.len()).collect(), |tree| tree.found(meets))
    }
}

impl Tree {
    /// The tree of the colliders of `layout`, its objects standing at `worlds`.
    fn of(layout: &Layout, worlds: &[DMat4]) -> Self {
        let mut tree = Tree { slots: vec![Slot::Out; worlds.len()], ..Tree::default() };
        for place in 0..worlds.len() {
            match placed_box(layout, worlds, place) {
                Some(Some(bounds)) => {
                    let center = DVec3::from_array(std::array::from_fn(|j| {
                        let (a, b) = (bounds.lo[j], bounds.hi[j]);
                        if a.is_finite() && b.is_finite() { (a + b) * 0.5 } else { 0.0 }
                    }));
                    tree.slots[place] = Slot::Item(tree.items.len() as u32);
                    tree.items.push(Item { place: place as u32, bounds: Some(bounds), center });
                }
                Some(None) => {
                    tree.slots[place] = Slot::Loose;
                    tree.loose.push(place as u32);
                }
                None => {}
            }
        }
        tree.build();
        tree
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

    /// As [`Spatial::reorder`], of `old` places before.
    fn reorder(&mut self, from: &[Option<usize>], old: usize) {
        let mut to = vec![NONE; old];
        for (new, before) in from.iter().enumerate() {
            if let Some(b) = before.filter(|b| *b < old) {
                to[b] = new as u32;
            }
        }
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

    /// Gives the colliders of `places` their boxes again. False when so much is loose that making
    /// the tree again is better.
    fn follow(&mut self, layout: &Layout, worlds: &[DMat4], places: &[usize]) -> bool {
        for &place in places {
            let found = placed_box(layout, worlds, place);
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
    use bayleaf_core::math::{DMat4, DQuat, DVec3};
    use bayleaf_scene::Scene;
    use bayleaf_scene::components::{CharacterBody, Collider, Collider2d, ColliderShape, ColliderShape2d, TileGrid, TileLayer, TileMap, Transform};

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

        fn below(&mut self, n: usize) -> usize {
            ((self.next() * n as f64) as usize).min(n - 1)
        }

        fn chance(&mut self, share: f64) -> bool {
            self.next() < share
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

    /// The files the colliders of [`scattered`] name: a set of tiles and a pyramid's surface and
    /// convex shape.
    fn files() -> ShapeFiles {
        use bayleaf_assets::collision::ColliderMesh;
        use bayleaf_scene::tiles::TileSet;
        let tiles = TileSet { solid: vec![1], ..TileSet::cut("tiles.png", 32, 16, [16, 16]).unwrap() };
        let corners = [[-1.0, 0.0, -1.0], [1.0, 0.0, -1.0], [1.0, 0.0, 1.0], [-1.0, 0.0, 1.0], [0.0, 2.0, 0.0]];
        let sides = [0, 1, 2, 0, 2, 3, 0, 4, 1, 1, 4, 2, 2, 4, 3, 3, 4, 0];
        ShapeFiles {
            tile_sets: [("tiles.btileset".to_owned(), std::sync::Arc::new(tiles))].into(),
            models: [
                ("mesh:rock.glb".to_owned(), ColliderMesh::surface(&corners, &sides).unwrap()),
                ("convex:rock.glb".to_owned(), ColliderMesh::convex(&corners).unwrap()),
            ]
            .into(),
        }
    }

    /// A place, turn and scale: often on a grid and straight, so shapes line up, touch and lie on
    /// each other, sometimes turned any way and scaled unevenly, mirrored or to nothing.
    fn placed(dice: &mut Dice, spread: f64) -> Transform {
        let mut place = Transform { position: std::array::from_fn(|_| dice.between(-spread, spread)), ..Transform::default() };
        place.position[1] *= 0.2;
        if dice.chance(0.4) {
            place.position = place.position.map(f64::round);
        } else {
            place.rotation = std::array::from_fn(|_| dice.between(-180.0, 180.0) as f32);
            place.scale = std::array::from_fn(|_| dice.between(0.3, 2.5) as f32);
        }
        match dice.below(20) {
            0 => place.scale = [0.0; 3],
            1 => place.scale[dice.below(3)] = 0.0,
            2 => place.scale[dice.below(3)] *= -1.0,
            3 => place.scale = [1e-4; 3],
            _ => {}
        }
        place
    }

    /// Gives an object a collider of a kind the dice choose, or none.
    fn give_collider(scene: &mut Scene, id: StableId, dice: &mut Dice) {
        let size: [f32; 3] = if dice.chance(0.4) { [1.0; 3] } else { std::array::from_fn(|_| dice.between(0.001, 3.0) as f32) };
        let offset: [f32; 3] = if dice.chance(0.6) { [0.0; 3] } else { std::array::from_fn(|_| dice.between(-1.0, 1.0) as f32) };
        let solid = |shape: ColliderShape| Collider { shape, size, offset, ..Collider::default() };
        let flat = |shape: ColliderShape2d| Collider2d { shape, size: [size[0], size[1]], offset: [offset[0], offset[1]], ..Collider2d::default() };
        match dice.below(14) {
            0..=2 => scene.set(id, solid(ColliderShape::Box)).unwrap(),
            3 => scene.set(id, solid(ColliderShape::Sphere)).unwrap(),
            4 => scene.set(id, solid(ColliderShape::Capsule)).unwrap(),
            5 => scene.set(id, solid(ColliderShape::Plane)).unwrap(),
            6 => scene.set(id, Collider { model: "rock.glb".to_owned(), ..solid(ColliderShape::Mesh) }).unwrap(),
            7 => scene.set(id, Collider { model: "rock.glb".to_owned(), ..solid(ColliderShape::Convex) }).unwrap(),
            8 => scene.set(id, CharacterBody::default()).unwrap(),
            9 => scene.set(id, flat([ColliderShape2d::Box, ColliderShape2d::Circle][dice.below(2)])).unwrap(),
            10 => scene.set(id, flat([ColliderShape2d::Capsule, ColliderShape2d::Polygon][dice.below(2)])).unwrap(),
            11 => {
                let mut cells: Vec<[i32; 3]> = (0..12).map(|_| [dice.below(6) as i32, dice.below(4) as i32, dice.below(2) as i32]).collect();
                cells.sort_unstable_by_key(|c| (c[1], c[0]));
                cells.dedup_by_key(|c| (c[0], c[1]));
                let grid = [TileGrid::Square, TileGrid::HexPointyTop][dice.below(2)];
                scene
                    .set(id, TileMap { tile_set: "tiles.btileset".to_owned(), grid, tile_layers: vec![TileLayer::new("Ground", cells)], ..TileMap::default() })
                    .unwrap();
            }
            12 => scene.set(id, Collider { trigger: true, ..solid(ColliderShape::Box) }).unwrap(),
            _ => {}
        }
        if dice.chance(0.2) {
            scene.set(id, bayleaf_scene::components::Layer(dice.below(3) as u8)).unwrap();
        }
    }

    /// A scene of colliders of every kind, turned, scaled, some under others, some switched off,
    /// around `middle`.
    fn scattered(dice: &mut Dice, objects: usize, middle: DVec3) -> Scene {
        let mut scene = Scene::new();
        let mut ids: Vec<StableId> = Vec::new();
        for i in 0..objects {
            let parent = (!ids.is_empty() && dice.chance(0.3)).then(|| ids[dice.below(ids.len())]);
            let id = scene.create_object(parent, &format!("Thing {i}")).unwrap();
            let mut place = placed(dice, if parent.is_some() { 3.0 } else { 20.0 });
            if parent.is_none() {
                place.position = (DVec3::from(place.position) + middle).to_array();
            }
            scene.set(id, place).unwrap();
            give_collider(&mut scene, id, dice);
            if dice.chance(0.08) {
                scene.set_active(id, false).unwrap();
            }
            ids.push(id);
        }
        scene
    }

    /// Compares what `count` rays, balls and areas find with testing every collider; returns how
    /// many of them met something, how many began inside a shape and how many met two at once.
    fn compare(view: &WorldView, dice: &mut Dice, count: usize) -> [usize; 3] {
        let mut seen = [0; 3];
        let nobody = StableId::from_u128(0);
        let middles: Vec<DVec3> = view.spatial().worlds().iter().map(|w| w.w_axis.truncate()).filter(|p| p.is_finite()).collect();
        for _ in 0..count {
            // From in or near an object, often exactly on the grid.
            let mut origin = middles[dice.below(middles.len())];
            if dice.chance(0.7) {
                origin += DVec3::new(dice.between(-15.0, 15.0), dice.between(-4.0, 4.0), dice.between(-15.0, 15.0));
            }
            if dice.chance(0.4) {
                origin = origin.round();
            }
            let direction = match dice.below(4) {
                0 => [DVec3::X, DVec3::Y, DVec3::Z, DVec3::NEG_X, DVec3::NEG_Y, DVec3::NEG_Z][dice.below(6)],
                1 => (middles[dice.below(middles.len())] - origin).normalize_or(DVec3::X),
                _ => DVec3::new(dice.between(-1.0, 1.0), dice.between(-0.3, 0.3), dice.between(-1.0, 1.0)).normalize_or(DVec3::X),
            };
            let radius = if dice.chance(0.4) { dice.between(0.01, 2.0) } else { 0.0 };
            let max = [0.0, 1.0, dice.between(0.5, 60.0), f64::from(f32::MAX)][dice.below(4)];
            let found = view.hits(origin, direction, radius, max, nobody, u32::MAX);
            assert_eq!(found, every_hit(view, origin, direction, radius, max), "a ray from {origin} along {direction}, {radius} wide, up to {max}");
            seen[0] += usize::from(!found.is_empty());
            seen[1] += usize::from(found.first().is_some_and(|h| h.1 == 0.0));
            seen[2] += usize::from(found.windows(2).any(|w| w[0].1 == w[1].1));
            // On some layers only, and not the one that asks: as those of all of them that count.
            let (skip, layers) = (view.layout().unwrap().ids[dice.below(middles.len())], 0b101);
            let counts = |i: usize| view.layer(i) != 1 && view.layout().unwrap().ids[i] != skip;
            let some: Vec<_> = found.into_iter().filter(|h| counts(h.0)).collect();
            assert_eq!(view.hits(origin, direction, radius, max, skip, layers), some);
            let kind = match dice.below(3) {
                0 => AreaKind::Ball(dice.between(0.0, 6.0)),
                1 => AreaKind::Box(DVec3::new(dice.between(0.0, 4.0), dice.between(0.0, 4.0), dice.between(0.0, 4.0))),
                _ => AreaKind::Capsule(dice.between(0.0, 3.0), dice.between(0.0, 2.0)),
            };
            let turn = if dice.chance(0.5) { DQuat::IDENTITY } else { DQuat::from_axis_angle(direction, dice.between(0.0, 6.0)) };
            let area = Area { kind, pose: DMat4::from_rotation_translation(turn, origin) };
            assert_eq!(view.overlap(&area, nobody, u32::MAX), every_overlap(view, &area), "an area {kind:?} at {origin}");
        }
        seen
    }

    #[test]
    fn rays_and_areas_meet_what_testing_every_collider_meets_also_after_objects_move() {
        let files = files();
        let mut seen = [0; 3];
        for seed in 0..60 {
            let mut dice = Dice(seed);
            let (objects, middle) = (1 + dice.below(160), [DVec3::ZERO, DVec3::new(20_000.0, 30.0, -50_000.0)][dice.below(2)]);
            let scene = scattered(&mut dice, objects, middle);
            let mut view = WorldView::of(&scene, None, &mut None, &files);
            for _ in 0..4 {
                let now = compare(&view, &mut dice, 40);
                seen = std::array::from_fn(|i| seen[i] + now[i]);
                // Objects move (some with others under them) as a step moves them: the tree follows.
                for _ in 0..1 + dice.below(1 + objects / 10) {
                    let index = dice.below(objects);
                    let place = placed(&mut dice, 20.0);
                    let near = if view.layout().unwrap().parents[index].is_none() { middle } else { DVec3::ZERO };
                    view.set(index, crate::abi_transform(&place), (DVec3::from(place.position) + near).to_array());
                }
                view.settle();
            }
        }
        assert!(seen.iter().all(|n| *n > 100), "rays meet shapes, begin in them and meet two at once: {seen:?}");
    }

    #[test]
    fn a_shape_whose_parent_is_scaled_unevenly_is_met_at_the_world_s_distances() {
        // The parent's scale skews the turned child: its ball is still a ball where rays look for it.
        let mut scene = Scene::new();
        let parent = scene.create_object(None, "Parent").unwrap();
        scene.set(parent, Transform { scale: [1.0, 6.0, 1.0], ..Transform::default() }).unwrap();
        let child = scene.create_object(Some(parent), "Child").unwrap();
        scene.set(child, Transform { rotation: [35.0, 20.0, 50.0], ..Transform::default() }).unwrap();
        scene.set(child, Collider { shape: ColliderShape::Sphere, ..Collider::default() }).unwrap();
        let view = WorldView::of(&scene, None, &mut None, &ShapeFiles::default());
        let nobody = StableId::from_u128(0);
        let sizes: Vec<f64> = [DVec3::X, DVec3::Y, DVec3::Z, DVec3::ONE.normalize(), DVec3::new(-1.0, 1.0, 0.5).normalize()]
            .into_iter()
            .map(|way| 50.0 - view.hits(way * 50.0, -way, 0.0, 100.0, nobody, u32::MAX)[0].1)
            .collect();
        assert!(sizes.iter().all(|r| (r - sizes[0]).abs() < 1e-6), "as wide from every side: {sizes:?}");
    }

    #[test]
    fn objects_scaled_to_nothing_are_not_tested_by_every_query() {
        let mut scene = Scene::new();
        for i in 0..40 {
            let id = scene.create_object(None, &format!("Hidden {i}")).unwrap();
            scene.set(id, Transform { scale: [0.0; 3], ..Transform::default() }).unwrap();
            scene.set(id, Collider::default()).unwrap();
        }
        let view = WorldView::of(&scene, None, &mut None, &ShapeFiles::default());
        let tested: Vec<usize> = (0..=super::DIRECT).map(|_| view.spatial().along(view.layout().unwrap(), DVec3::NEG_X, DVec3::X, 0.0, 10.0).len()).collect();
        assert_eq!(tested.last(), Some(&0), "none once there is a tree: {tested:?}");
    }
}
