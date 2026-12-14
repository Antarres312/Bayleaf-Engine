//! The basic shapes every project holds as model files: a cube, a sphere, a plane and a quad, each
//! one unit across and centred on the origin. A new project gets them in its `shapes` folder,
//! written as glTF binary files ([`glb`]) from the meshes made here, and a Mesh names one of them
//! like any other model. Where a project lacks the file (a scene outside any project, a deleted
//! file), the engine draws, collides and navigates with [`mesh`], the same mesh made in code.

use std::sync::{Arc, OnceLock};

use crate::{MeshData, MeshPart};

/// The folder of a project the shapes are in.
pub const FOLDER: &str = "shapes";

/// The shapes, each one unit across: a cube; a sphere; a plane, a flat square in the XZ plane
/// facing +Y; and a quad, a flat square in the XY plane facing +Z.
pub const NAMES: [&str; 4] = ["Cube", "Sphere", "Plane", "Quad"];

/// The model path of shape `name` in a project: `shapes/<name>.glb`.
pub fn path_of(name: &str) -> String {
    format!("{FOLDER}/{name}.glb")
}

/// The shape a model path names when it is one of the shapes' files (`shapes/Cube.glb`; letter
/// case and `\` for `/` aside), else `None`.
pub fn name_of(path: &str) -> Option<&'static str> {
    let path = path.replace('\\', "/");
    let path = path.strip_prefix("./").unwrap_or(&path);
    NAMES.into_iter().find(|name| path.eq_ignore_ascii_case(&path_of(name)))
}

/// Shape `name`'s mesh as made in code, the same each time (its id included); `None` for a name
/// that is not one of [`NAMES`].
pub fn mesh(name: &str) -> Option<Arc<MeshData>> {
    let index = NAMES.iter().position(|n| *n == name)?;
    Some(made()[index].clone())
}

/// The cube's mesh, as [`mesh`] gives it: what draws where a model cannot.
pub fn cube() -> Arc<MeshData> {
    made()[0].clone()
}

fn made() -> &'static [Arc<MeshData>; 4] {
    static MADE: OnceLock<[Arc<MeshData>; 4]> = OnceLock::new();
    MADE.get_or_init(|| std::array::from_fn(|index| Arc::new(build(index, NAMES[index]))))
}

/// Shape `name` as a glTF 2.0 binary file (`.glb`); `None` for a name that is not one of [`NAMES`].
pub fn glb(name: &str) -> Option<Vec<u8>> {
    mesh(name).map(|mesh| write_glb(&mesh, name))
}

/// Positions, normals and texture coordinates (0 to 1 across a face, (0, 0) at the top left of an
/// image) with counter-clockwise triangles.
struct Made {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl Made {
    fn new() -> Self {
        Self { positions: Vec::new(), normals: Vec::new(), uvs: Vec::new(), indices: Vec::new() }
    }

    fn vertex(&mut self, position: [f32; 3], normal: [f32; 3], uv: [f32; 2]) {
        self.positions.push(position);
        self.normals.push(normal);
        self.uvs.push(uv);
    }
}

fn build(index: usize, name: &str) -> MeshData {
    let made = match name {
        "Sphere" => sphere(32, 16),
        "Plane" => square([0.0, 1.0, 0.0], |u, v| [u, 0.0, -v]),
        "Quad" => square([0.0, 0.0, 1.0], |u, v| [u, v, 0.0]),
        _ => made_cube(),
    };
    let count = made.indices.len() as u32;
    let min = made.positions.iter().fold([f32::MAX; 3], |m, p| [m[0].min(p[0]), m[1].min(p[1]), m[2].min(p[2])]);
    let max = made.positions.iter().fold([f32::MIN; 3], |m, p| [m[0].max(p[0]), m[1].max(p[1]), m[2].max(p[2])]);
    MeshData {
        // Their own ids, apart from every file's (whose lowest bit is set too, but are hashes).
        id: 0x5a4e_0000_0000_0000 | ((index as u64) << 1) | 1,
        positions: made.positions,
        normals: made.normals,
        uvs: made.uvs,
        uvs2: Vec::new(),
        colors: Vec::new(),
        indices: made.indices,
        min,
        max,
        material: None,
        parts: vec![MeshPart { first: 0, count, material: None }],
        warnings: Vec::new(),
        skeleton: None,
        version: 0,
        morphs: Vec::new(),
        morph_weights: Vec::new(),
        bound_positions: Vec::new(),
        bound_normals: Vec::new(),
        levels: Vec::new(),
        detail_size: 0.0,
    }
}

/// One square face of side 1 with normal `normal`; `place` maps (u, v) in −0.5..0.5 to a position.
fn square(normal: [f32; 3], place: impl Fn(f32, f32) -> [f32; 3]) -> Made {
    let mut made = Made::new();
    for (u, v) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
        made.vertex(place(u, v), normal, [u + 0.5, 0.5 - v]);
    }
    made.indices = vec![0, 1, 2, 0, 2, 3];
    made
}

fn made_cube() -> Made {
    // (normal, tangent u, tangent v) per face; u × v = normal keeps the winding counter-clockwise.
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ];
    let mut made = Made::new();
    for (n, u, v) in faces {
        let base = made.positions.len() as u32;
        for (su, sv) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
            let position = [0, 1, 2].map(|i| n[i] * 0.5 + u[i] * su + v[i] * sv);
            made.vertex(position, n, [su + 0.5, 0.5 - sv]);
        }
        made.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    made
}

fn sphere(segments: u32, rings: u32) -> Made {
    let mut made = Made::new();
    for ring in 0..=rings {
        let theta = std::f32::consts::PI * ring as f32 / rings as f32;
        // Exact poles: sin(π) in f32 is not 0, which would leave sliver triangles there.
        let (sin_t, cos_t) = match ring {
            0 => (0.0, 1.0),
            r if r == rings => (0.0, -1.0),
            _ => theta.sin_cos(),
        };
        for segment in 0..=segments {
            let phi = std::f32::consts::TAU * segment as f32 / segments as f32;
            let normal = [sin_t * phi.cos(), cos_t, -sin_t * phi.sin()];
            made.vertex(normal.map(|c| c * 0.5), normal, [segment as f32 / segments as f32, ring as f32 / rings as f32]);
        }
    }
    let stride = segments + 1;
    for ring in 0..rings {
        for segment in 0..segments {
            let a = ring * stride + segment;
            let b = a + stride;
            made.indices.extend([a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    made
}

/// `mesh`'s positions, normals, first texture coordinates and triangles as a glTF 2.0 binary file
/// with one node and one mesh, both named `name`; its own material, second texture coordinates,
/// colours, skeleton and morphs are left out. Attributes the mesh lacks (or has too few or too many
/// of) are left out too.
pub fn write_glb(mesh: &MeshData, name: &str) -> Vec<u8> {
    let count = mesh.positions.len();
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut attributes = serde_json::Map::new();
    // Each run of the binary chunk starts on a multiple of 4, as glTF asks.
    let mut add = |bin: &mut Vec<u8>, bytes: Vec<u8>, target: u32| -> usize {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        views.push(serde_json::json!({ "buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len(), "target": target }));
        bin.extend(bytes);
        views.len() - 1
    };
    let floats = |values: &mut dyn Iterator<Item = f32>| values.flat_map(f32::to_le_bytes).collect::<Vec<u8>>();
    const VERTICES: u32 = 34962;
    const INDICES: u32 = 34963;
    const FLOAT: u32 = 5126;
    const UNSIGNED_INT: u32 = 5125;
    let view = add(&mut bin, floats(&mut mesh.positions.iter().flatten().copied()), VERTICES);
    attributes.insert("POSITION".to_owned(), serde_json::json!(accessors.len()));
    accessors.push(serde_json::json!({ "bufferView": view, "componentType": FLOAT, "count": count, "type": "VEC3", "min": mesh.min, "max": mesh.max }));
    if mesh.normals.len() == count {
        let view = add(&mut bin, floats(&mut mesh.normals.iter().flatten().copied()), VERTICES);
        attributes.insert("NORMAL".to_owned(), serde_json::json!(accessors.len()));
        accessors.push(serde_json::json!({ "bufferView": view, "componentType": FLOAT, "count": count, "type": "VEC3" }));
    }
    if mesh.uvs.len() == count {
        let view = add(&mut bin, floats(&mut mesh.uvs.iter().flatten().copied()), VERTICES);
        attributes.insert("TEXCOORD_0".to_owned(), serde_json::json!(accessors.len()));
        accessors.push(serde_json::json!({ "bufferView": view, "componentType": FLOAT, "count": count, "type": "VEC2" }));
    }
    let view = add(&mut bin, mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect(), INDICES);
    let indices = accessors.len();
    accessors.push(serde_json::json!({ "bufferView": view, "componentType": UNSIGNED_INT, "count": mesh.indices.len(), "type": "SCALAR" }));
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let document = serde_json::json!({
        "asset": { "version": "2.0", "generator": "Bayleaf Engine" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": name, "mesh": 0 }],
        "meshes": [{ "name": name, "primitives": [{ "attributes": attributes, "indices": indices, "mode": 4 }] }],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": views,
        "accessors": accessors,
    });
    let mut json = document.to_string().into_bytes();
    // The JSON chunk is padded with spaces to a multiple of 4.
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(json);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every triangle winds counter-clockwise seen from outside, so lighting and culling agree.
    #[test]
    fn triangles_face_the_way_their_normals_point() {
        for name in NAMES {
            let mesh = mesh(name).unwrap();
            for tri in mesh.indices.chunks(3) {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| i as usize);
                let p = |i: usize| glam::Vec3::from(mesh.positions[i]);
                let face = (p(b) - p(a)).cross(p(c) - p(a));
                if face.length() < 1e-9 {
                    continue; // degenerate triangles at the sphere poles
                }
                let normal = [a, b, c].iter().map(|&i| glam::Vec3::from(mesh.normals[i])).sum::<glam::Vec3>();
                assert!(face.dot(normal) > 0.0, "{name} has an inward-facing triangle");
            }
        }
    }

    #[test]
    fn texture_coordinates_cover_each_face_once() {
        for name in NAMES {
            let mesh = mesh(name).unwrap();
            let (min, max) = mesh
                .uvs
                .iter()
                .fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), uv| ([lo[0].min(uv[0]), lo[1].min(uv[1])], [hi[0].max(uv[0]), hi[1].max(uv[1])]));
            assert_eq!((min, max), ([0.0, 0.0], [1.0, 1.0]), "{name}");
        }
    }

    #[test]
    fn shapes_fit_in_the_unit_box() {
        for name in NAMES {
            for p in &mesh(name).unwrap().positions {
                assert!(p.iter().all(|c| c.abs() <= 0.5 + 1e-6), "{name} vertex outside the unit box");
            }
        }
    }

    /// Read back through the importer, each shape's file is the mesh made in code.
    #[test]
    fn each_shape_s_file_reads_back_as_the_shape() {
        let dir = std::env::temp_dir().join(format!("bayleaf-shapes-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(FOLDER)).unwrap();
        for name in NAMES {
            let path = dir.join(path_of(name));
            std::fs::write(&path, glb(name).unwrap()).unwrap();
            let made = mesh(name).unwrap();
            let read = crate::load_model(&path).unwrap();
            assert_eq!(read.indices, made.indices, "{name}");
            assert_eq!(read.positions, made.positions, "{name}");
            assert_eq!(read.uvs, made.uvs, "{name}");
            assert!(read.normals.iter().zip(&made.normals).all(|(a, b)| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)), "{name}");
            assert_eq!((read.min, read.max), (made.min, made.max), "{name}");
            assert!(read.material.is_none() && read.warnings.is_empty() && read.levels.is_empty(), "{name}");
            assert_eq!(crate::model_nodes(&path).unwrap().len(), 1, "{name} is placed as one object");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The examples hold the shapes' files as the engine writes them, which this test writes when
    /// `BAYLEAF_BLESS=1` is set.
    #[test]
    fn the_examples_hold_the_shapes_the_engine_writes() {
        let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let bless = std::env::var_os("BAYLEAF_BLESS").is_some_and(|v| v == "1");
        for example in ["demo", "showcase"] {
            for name in NAMES {
                let path = examples.join(example).join(path_of(name));
                let written = glb(name).unwrap();
                if bless {
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    std::fs::write(&path, &written).unwrap();
                }
                assert!(std::fs::read(&path).is_ok_and(|held| held == written), "{} is not the engine's {name}", path.display());
            }
        }
    }

    #[test]
    fn a_shape_path_names_its_shape_and_other_models_none() {
        for name in NAMES {
            assert_eq!(name_of(&path_of(name)), Some(name));
        }
        assert_eq!(name_of("Shapes\\cube.GLB"), Some("Cube"));
        assert_eq!(name_of("./shapes/Quad.glb"), Some("Quad"));
        for other in ["", "shapes/Cone.glb", "models/shapes/Cube.glb", "shapes/Cube.gltf", "Cube.glb"] {
            assert_eq!(name_of(other), None, "{other}");
        }
        assert!(mesh("Cone").is_none() && glb("Cone").is_none());
    }
}
