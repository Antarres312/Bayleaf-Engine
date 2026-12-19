//! The vertices the GPU draws, and the basic shapes as it draws them where a project lacks their
//! files: unit size, centred on the origin.

use bayleaf_scene::components::Shape;
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// Texture coordinates: 0..1 across a face, (0, 0) at the top left of an image.
    pub uv: [f32; 2],
    /// The second set of texture coordinates: the first again when the model has none.
    pub uv2: [f32; 2],
    /// A skinned model's vertex: the four bindings it follows (indices into its skin's matrices)
    /// and their weights. Unused (zero weights) for shapes and models drawn as they are.
    pub joints: [u16; 4],
    pub weights: [f32; 4],
    /// Times the item's colour (linear RGBA): white unless the model has vertex colours.
    pub color: [f32; 4],
}

impl Vertex {
    /// A white vertex that follows no joints, with one set of texture coordinates.
    pub fn new(position: [f32; 3], normal: [f32; 3], uv: [f32; 2]) -> Self {
        Self { position, normal, uv, uv2: uv, joints: [0; 4], weights: [0.0; 4], color: [1.0; 4] }
    }
}

/// Which vertices stand at one place: for each vertex, the index of the first vertex at its
/// position. A hard-edged model (a cube) has a vertex for each face meeting at a corner, each with
/// its face's normal; these name the corner they share.
pub(crate) fn welded(vertices: &[Vertex]) -> Vec<u32> {
    let mut first: std::collections::HashMap<[u32; 3], u32> = std::collections::HashMap::with_capacity(vertices.len());
    vertices
        .iter()
        .enumerate()
        .map(|(i, v)| {
            // -0.0 and 0.0 are one place.
            let key = v.position.map(|c| (c + 0.0).to_bits());
            *first.entry(key).or_insert(i as u32)
        })
        .collect()
}

/// The directions a material's outline grows its vertices in: at each place, the mean of the
/// different normals of the vertices there (`weld`, from [`welded`]). Grown along their own
/// normals, a hard-edged model's faces would part at its edges, leaving gaps in the outline; grown
/// along these, the faces meeting at a corner move together and the outline stays closed.
pub(crate) fn outline_normals(vertices: &[Vertex], weld: &[u32]) -> Vec<[f32; 3]> {
    let mut sums: Vec<([f32; 3], Vec<[f32; 3]>)> = vec![([0.0; 3], Vec::new()); vertices.len()];
    for (v, &at) in vertices.iter().zip(weld) {
        let (sum, seen) = &mut sums[at as usize];
        let n = v.normal;
        // A normal counts once at a place, however many vertices carry it (a seam in the
        // texture coordinates repeats a vertex with the same normal).
        if seen.iter().any(|s| s[0] * n[0] + s[1] * n[1] + s[2] * n[2] > 0.9999) {
            continue;
        }
        seen.push(n);
        for k in 0..3 {
            sum[k] += n[k];
        }
    }
    vertices
        .iter()
        .zip(weld)
        .map(|(v, &at)| {
            let s = sums[at as usize].0;
            let length = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
            // Normals that cancel out (both sides of a flat card) keep the vertex's own.
            if length > 1e-4 { s.map(|c| c / length) } else { v.normal }
        })
        .collect()
}

pub(crate) struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// A basic shape as the GPU draws it: the engine's own copy (`bayleaf_assets::shapes`), which
/// stands in where a project lacks the shape's file.
pub(crate) fn build(shape: Shape) -> MeshData {
    let made = shape_mesh(shape);
    let vertices = made.positions.iter().zip(&made.normals).zip(&made.uvs).map(|((p, n), uv)| Vertex::new(*p, *n, *uv)).collect();
    MeshData { vertices, indices: made.indices.clone() }
}

/// A basic shape as a model's mesh data (`bayleaf_assets::shapes::mesh`), the same each time,
/// its id included.
pub(crate) fn shape_mesh(shape: Shape) -> std::sync::Arc<bayleaf_assets::MeshData> {
    // Every shape's label is one of the assets' names (see the test below).
    bayleaf_assets::shapes::mesh(shape.label()).unwrap_or_else(bayleaf_assets::shapes::cube)
}

#[cfg(test)]
mod tests {
    use bayleaf_scene::components::Shape;

    /// The scene's shapes and the assets' are the same four, named by the same files.
    #[test]
    fn each_shape_is_the_assets_shape_of_its_file() {
        for shape in Shape::ALL {
            assert_eq!(bayleaf_assets::shapes::name_of(&shape.model()), Some(shape.label()));
            assert_eq!(Shape::of_model(&bayleaf_assets::shapes::path_of(shape.label())), Some(shape));
            assert!(!super::build(shape).indices.is_empty(), "{shape:?}");
        }
        assert_eq!(bayleaf_assets::shapes::NAMES.len(), Shape::ALL.len());
    }
}
