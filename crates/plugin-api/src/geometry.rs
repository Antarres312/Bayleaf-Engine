//! Shapes a plugin gives its objects from its own data (`docs/plugins.md`, "Geometry"): a mesh the
//! views draw like a model, and a collider physics uses, made by the plugin's code for one of its
//! components ([`crate::Plugin::geometry`]).
//!
//! The engine asks for an object's geometry when the object gains the component, when the
//! component's value changes, and when the plugin asks it to ([`crate::Ctx::rebuild`], after it
//! wrote a file the geometry is made from). What it gives is checked here ([`Geometry::from_json`])
//! before the engine keeps it.
//!
//! Its JSON form keeps lists flat (`positions` is `[x, y, z, x, y, z, ...]`), so a large mesh
//! crosses the sandbox as few values as it can.

use serde_json::{Map, Value, json};

/// Most vertices a plugin's mesh or triangle collider may have.
pub const MAX_VERTICES: usize = 1 << 19;
/// Most indices (three for each triangle) a plugin's mesh or triangle collider may have.
pub const MAX_INDICES: usize = 3 << 19;
/// Most samples along each side of a plugin's height field.
pub const MAX_SAMPLES: u32 = 1025;
/// Most upright colliders one object's collider may have; a playing world takes this many in
/// all, its objects together.
pub const MAX_UPRIGHTS: usize = 50_000;
/// Largest size, in metres along any axis, of a height field.
const MAX_SIZE: f32 = 1.0e6;
/// Longest material path.
const MAX_PATH: usize = 1024;

/// What a plugin gives one object: a mesh to draw, a collider, or both.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geometry {
    pub mesh: Option<Mesh>,
    pub collider: Option<Collider>,
}

/// A mesh in its object's own space, drawn like a model: lit, casting shadows, picked.
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    /// One for each position; the engine works them out from the triangles when empty.
    pub normals: Vec<[f32; 3]>,
    /// Texture coordinates, one for each position; all zero when empty.
    pub uvs: Vec<[f32; 2]>,
    /// Three for each triangle, counter-clockwise seen from its front.
    pub indices: Vec<u32>,
    /// A material of the project (`.bmaterial`, from the project folder); `color`, `metallic` and
    /// `roughness` when empty.
    pub material: String,
    /// Red, green, blue and alpha, each 0 to 1.
    pub color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
}

impl Default for Mesh {
    fn default() -> Self {
        Self {
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            material: String::new(),
            color: [1.0; 4],
            metallic: 0.0,
            roughness: 0.6,
        }
    }
}

/// A fixed collider in its object's own space, which physics uses in place of the object's own.
#[derive(Clone, Debug, PartialEq)]
pub enum Collider {
    /// A grid of `samples` by `samples` heights, each 0 to 1 (rows along Z, each of samples along
    /// X), centred on the object: `size[0]` wide along X, `size[2]` deep along Z, a height of 1
    /// standing `size[1]` high. `holes` are cells (column along X, row along Z) nothing meets.
    Heights { heights: Vec<f32>, samples: u32, size: [f32; 3], holes: Vec<[u32; 2]> },
    /// Triangles: positions and three indices for each.
    Triangles { positions: Vec<[f32; 3]>, indices: Vec<u32> },
    /// Upright cylinders (API 0.1.7), many for one object: the trunks and stones a plugin scatters
    /// over its ground, each standing on its foot. An object may have these from one of its
    /// plugin components and a height field from another.
    Uprights(Vec<Upright>),
}

/// An upright cylinder standing on `foot` (its object's own space), `radius` wide and `height`
/// tall, before the object's scale.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Upright {
    pub foot: [f32; 3],
    pub radius: f32,
    pub height: f32,
}

fn flat<const N: usize>(items: &[[f32; N]]) -> Value {
    Value::Array(items.iter().flatten().map(|v| json!(v)).collect())
}

fn numbers(value: &Value, what: &str) -> Result<Vec<f32>, String> {
    let Some(items) = value.as_array() else {
        return if value.is_null() { Ok(Vec::new()) } else { Err(format!("{what} takes a list of numbers")) };
    };
    items
        .iter()
        .map(|v| v.as_f64().map(|n| n as f32).filter(|n| n.is_finite()).ok_or_else(|| format!("{what} holds {v}, which is not a finite number")))
        .collect()
}

fn grouped<const N: usize>(value: &Value, what: &str, most: usize) -> Result<Vec<[f32; N]>, String> {
    let flat = numbers(value, what)?;
    if flat.len() % N != 0 {
        return Err(format!("{what} takes {N} numbers for each vertex, but has {}", flat.len()));
    }
    if flat.len() / N > most {
        return Err(format!("{what} has {} vertices; a plugin's shape has at most {most}", flat.len() / N));
    }
    Ok(flat.as_chunks::<N>().0.to_vec())
}

fn indices(value: &Value, vertices: usize) -> Result<Vec<u32>, String> {
    let items = value.as_array().ok_or("indices takes a list of whole numbers")?;
    if items.len() > MAX_INDICES {
        return Err(format!("it has {} indices; a plugin's shape has at most {MAX_INDICES}", items.len()));
    }
    if items.len() % 3 != 0 {
        return Err(format!("indices takes three for each triangle, but has {}", items.len()));
    }
    items
        .iter()
        .map(|v| {
            v.as_u64()
                .and_then(|i| u32::try_from(i).ok())
                .filter(|i| (*i as usize) < vertices)
                .ok_or_else(|| format!("index {v} is not a vertex of the {vertices} it has"))
        })
        .collect()
}

fn unit(value: &Value, default: f32) -> f32 {
    value.as_f64().map(|n| n as f32).filter(|n| n.is_finite()).map_or(default, |n| n.clamp(0.0, 1.0))
}

/// Whether `path` is a path inside the project: from its folder, `/` between folders.
fn project_path(path: &str) -> bool {
    path.len() <= MAX_PATH
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(':')
        && !path.chars().any(char::is_control)
        && path.split('/').all(|p| !p.is_empty() && p != ".." && p != ".")
}

impl Mesh {
    /// Its JSON form (see the module).
    pub fn to_json(&self) -> Value {
        json!({
            "positions": flat(&self.positions), "normals": flat(&self.normals), "uvs": flat(&self.uvs),
            "indices": self.indices, "material": self.material, "color": self.color,
            "metallic": self.metallic, "roughness": self.roughness,
        })
    }

    /// The mesh `value` holds, checked: every list as long as it should be, indices inside it,
    /// numbers finite, within the limits, the material a path inside the project.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let map = value.as_object().ok_or("a mesh is a map of positions, normals, uvs, indices and its look")?;
        known(map, &["positions", "normals", "uvs", "indices", "material", "color", "metallic", "roughness"], "a mesh")?;
        let positions = grouped::<3>(&value["positions"], "positions", MAX_VERTICES)?;
        let normals = grouped::<3>(&value["normals"], "normals", MAX_VERTICES)?;
        let uvs = grouped::<2>(&value["uvs"], "uvs", MAX_VERTICES)?;
        if !normals.is_empty() && normals.len() != positions.len() {
            return Err(format!("it has {} normals for {} positions; give one for each, or none", normals.len(), positions.len()));
        }
        if !uvs.is_empty() && uvs.len() != positions.len() {
            return Err(format!("it has {} uvs for {} positions; give one for each, or none", uvs.len(), positions.len()));
        }
        let indices = indices(&value["indices"], positions.len())?;
        let material = value["material"].as_str().unwrap_or_default().to_owned();
        if !material.is_empty() && !project_path(&material) {
            return Err(format!("its material {material:?} is not a path inside the project (from its folder, / between folders)"));
        }
        let color = match value["color"].as_array() {
            Some(c) if c.len() == 4 => [unit(&c[0], 1.0), unit(&c[1], 1.0), unit(&c[2], 1.0), unit(&c[3], 1.0)],
            None if value["color"].is_null() => [1.0; 4],
            _ => return Err("its color takes four numbers from 0 to 1".to_owned()),
        };
        Ok(Self { positions, normals, uvs, indices, material, color, metallic: unit(&value["metallic"], 0.0), roughness: unit(&value["roughness"], 0.6) })
    }

    /// The box around its positions: its lowest and highest corners.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        bounds(&self.positions)
    }
}

/// The box around `positions`: its lowest and highest corners; `None` for none.
pub fn bounds(positions: &[[f32; 3]]) -> Option<([f32; 3], [f32; 3])> {
    let first = *positions.first()?;
    Some(
        positions
            .iter()
            .fold((first, first), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])], [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])])),
    )
}

fn known(map: &Map<String, Value>, keys: &[&str], what: &str) -> Result<(), String> {
    match map.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(unknown) => Err(format!("{what} has no {unknown:?}; it takes {}", keys.join(", "))),
        None => Ok(()),
    }
}

impl Collider {
    /// Its JSON form (see the module): `{"heights": {...}}` or `{"triangles": {...}}`.
    pub fn to_json(&self) -> Value {
        match self {
            Collider::Heights { heights, samples, size, holes } => {
                json!({"heights": {"heights": heights, "samples": samples, "size": size, "holes": holes}})
            }
            Collider::Triangles { positions, indices } => json!({"triangles": {"positions": flat(positions), "indices": indices}}),
            Collider::Uprights(things) => {
                let feet: Vec<[f32; 3]> = things.iter().map(|t| t.foot).collect();
                let radii: Vec<f32> = things.iter().map(|t| t.radius).collect();
                let heights: Vec<f32> = things.iter().map(|t| t.height).collect();
                json!({"uprights": {"feet": flat(&feet), "radii": radii, "heights": heights}})
            }
        }
    }

    /// The collider `value` holds, checked: a height field's heights one for each sample, kept
    /// between 0 and 1, its size finite and above 0, its holes inside it; triangles as a mesh's.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let map = value.as_object().filter(|m| m.len() == 1).ok_or(KINDS)?;
        if let Some(field) = map.get("heights") {
            let inner = field.as_object().ok_or("heights takes a map of heights, samples, size and holes")?;
            known(inner, &["heights", "samples", "size", "holes"], "a height field")?;
            let samples = field["samples"]
                .as_u64()
                .and_then(|s| u32::try_from(s).ok())
                .filter(|s| (2..=MAX_SAMPLES).contains(s))
                .ok_or_else(|| format!("a height field has 2 to {MAX_SAMPLES} samples along each side"))?;
            let count = samples as usize * samples as usize;
            let heights = numbers(&field["heights"], "heights")?;
            if heights.len() != count {
                return Err(format!("a height field of {samples} samples a side has {count} heights, not {}", heights.len()));
            }
            let size = numbers(&field["size"], "size")?;
            let size: [f32; 3] = size
                .try_into()
                .ok()
                .filter(|s: &[f32; 3]| s.iter().all(|v| *v > 0.0 && *v <= MAX_SIZE))
                .ok_or_else(|| format!("a height field's size takes three numbers above 0 and at most {MAX_SIZE}"))?;
            let mut holes = Vec::new();
            for hole in field["holes"].as_array().into_iter().flatten() {
                let cell =
                    hole.as_array().filter(|c| c.len() == 2).and_then(|c| Some([u32::try_from(c[0].as_u64()?).ok()?, u32::try_from(c[1].as_u64()?).ok()?]));
                match cell {
                    Some(cell) if cell[0] < samples - 1 && cell[1] < samples - 1 => holes.push(cell),
                    _ => return Err(format!("a hole {hole} is not a cell of the height field")),
                }
            }
            return Ok(Collider::Heights { heights: heights.into_iter().map(|h| h.clamp(0.0, 1.0)).collect(), samples, size, holes });
        }
        if let Some(field) = map.get("triangles") {
            let inner = field.as_object().ok_or("triangles takes a map of positions and indices")?;
            known(inner, &["positions", "indices"], "a triangle collider")?;
            let positions = grouped::<3>(&field["positions"], "positions", MAX_VERTICES)?;
            let indices = indices(&field["indices"], positions.len())?;
            if indices.is_empty() {
                return Err("a triangle collider has at least one triangle".to_owned());
            }
            return Ok(Collider::Triangles { positions, indices });
        }
        if let Some(field) = map.get("uprights") {
            let inner = field.as_object().ok_or("uprights takes a map of feet, radii and heights")?;
            known(inner, &["feet", "radii", "heights"], "upright colliders")?;
            let feet = grouped::<3>(&field["feet"], "feet", MAX_UPRIGHTS)?;
            let radii = numbers(&field["radii"], "radii")?;
            let heights = numbers(&field["heights"], "heights")?;
            if feet.is_empty() || radii.len() != feet.len() || heights.len() != feet.len() {
                return Err(format!(
                    "upright colliders take a foot, a radius and a height for each, at least one; it has {} feet, {} radii and {} heights",
                    feet.len(),
                    radii.len(),
                    heights.len()
                ));
            }
            if feet.iter().flatten().any(|v| v.abs() > MAX_SIZE) {
                return Err(format!("an upright's foot is at most {MAX_SIZE} metres from its object"));
            }
            if radii.iter().chain(&heights).any(|v| *v <= 0.0 || *v > MAX_SIZE) {
                return Err(format!("an upright's radius and height are above 0 and at most {MAX_SIZE}"));
            }
            let things = feet.into_iter().zip(radii).zip(heights).map(|((foot, radius), height)| Upright { foot, radius, height }).collect();
            return Ok(Collider::Uprights(things));
        }
        Err(KINDS.to_owned())
    }
}

/// What a collider may be, for a refusal.
const KINDS: &str = "a collider is {\"heights\": {...}}, {\"triangles\": {...}} or {\"uprights\": {...}}";

impl Geometry {
    /// Its JSON form: `{"mesh": ..., "collider": ...}`, null for what it does not have.
    pub fn to_json(&self) -> Value {
        json!({"mesh": self.mesh.as_ref().map(Mesh::to_json), "collider": self.collider.as_ref().map(Collider::to_json)})
    }

    /// The geometry `value` holds, each part checked.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let map = value.as_object().ok_or("geometry is a map of mesh and collider")?;
        known(map, &["mesh", "collider"], "geometry")?;
        let mesh = match &value["mesh"] {
            Value::Null => None,
            mesh => Some(Mesh::from_json(mesh).map_err(|e| format!("its mesh: {e}"))?),
        };
        let collider = match &value["collider"] {
            Value::Null => None,
            collider => Some(Collider::from_json(collider).map_err(|e| format!("its collider: {e}"))?),
        };
        Ok(Self { mesh, collider })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Collider, Geometry, MAX_SAMPLES, MAX_UPRIGHTS, Mesh, Upright};

    fn quad() -> Mesh {
        Mesh {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            indices: vec![0, 2, 1, 0, 3, 2],
            ..Mesh::default()
        }
    }

    #[test]
    fn geometry_comes_back_from_its_json_form() {
        let made = Geometry {
            mesh: Some(Mesh { material: "looks/ground.bmaterial".to_owned(), ..quad() }),
            collider: Some(Collider::Heights { heights: vec![0.0, 0.25, 0.5, 1.0], samples: 2, size: [4.0, 2.0, 4.0], holes: vec![[0, 0]] }),
        };
        assert_eq!(Geometry::from_json(&made.to_json()).unwrap(), made);
        let triangles = Collider::Triangles { positions: quad().positions, indices: quad().indices };
        assert_eq!(Collider::from_json(&triangles.to_json()).unwrap(), triangles);
        let uprights = Collider::Uprights(vec![
            Upright { foot: [1.0, 0.5, -2.0], radius: 0.25, height: 3.0 },
            Upright { foot: [-1.0, 0.0, 2.0], radius: 1.0, height: 0.5 },
        ]);
        assert_eq!(Collider::from_json(&uprights.to_json()).unwrap(), uprights);
        assert_eq!(Geometry::from_json(&json!({})).unwrap(), Geometry::default());
    }

    #[test]
    fn geometry_that_does_not_fit_is_refused_with_the_reason() {
        let mesh = quad().to_json();
        let with = |key: &str, value: serde_json::Value| {
            let mut changed = mesh.clone();
            changed[key] = value;
            Mesh::from_json(&changed)
        };
        assert!(with("indices", json!([0, 1, 4])).is_err_and(|e| e.contains("not a vertex")), "an index past the vertices");
        assert!(with("indices", json!([0, 1])).is_err_and(|e| e.contains("three")));
        assert!(with("positions", json!([0, 0])).is_err_and(|e| e.contains("3 numbers")));
        assert!(with("positions", json!([0, 0, f64::NAN, 1, 1, 1, 2, 2, 2, 3, 3, 3])).is_err(), "a number that is not finite (null)");
        assert!(with("normals", json!([0, 1, 0])).is_err_and(|e| e.contains("normals")), "fewer normals than positions");
        assert!(with("material", json!("../outside.bmaterial")).is_err_and(|e| e.contains("inside the project")));
        assert!(with("material", json!("C:/a.bmaterial")).is_err());
        assert!(with("shine", json!(1)).is_err_and(|e| e.contains("shine")));
        assert_eq!(with("color", json!([2, -1, 0.5, 1])).unwrap().color, [1.0, 0.0, 0.5, 1.0], "colours are kept from 0 to 1");
        let heights = |samples: u64, count: usize, size: serde_json::Value| {
            Collider::from_json(&json!({"heights": {"heights": vec![0.5; count], "samples": samples, "size": size}}))
        };
        assert!(heights(2, 4, json!([1, 1, 1])).is_ok());
        assert!(heights(2, 3, json!([1, 1, 1])).is_err_and(|e| e.contains("4 heights")));
        assert!(heights(1, 1, json!([1, 1, 1])).is_err());
        assert!(heights(u64::from(MAX_SAMPLES) + 1, 0, json!([1, 1, 1])).is_err());
        assert!(heights(2, 4, json!([0, 1, 1])).is_err_and(|e| e.contains("size")));
        let hole = json!({"heights": {"heights": [0, 0, 0, 0], "samples": 2, "size": [1, 1, 1], "holes": [[1, 0]]}});
        assert!(Collider::from_json(&hole).is_err_and(|e| e.contains("hole")), "a hole past the last cell");
        assert!(Collider::from_json(&json!({"triangles": {"positions": [], "indices": []}})).is_err());
        assert!(Collider::from_json(&json!({"sphere": {}})).is_err());
        let over = json!({"heights": {"heights": [5, -5, 0, 1], "samples": 2, "size": [1, 1, 1]}});
        assert!(
            matches!(Collider::from_json(&over).unwrap(), Collider::Heights { heights, .. } if heights == [1.0, 0.0, 0.0, 1.0]),
            "heights are kept from 0 to 1"
        );
    }

    #[test]
    fn upright_colliders_that_do_not_fit_are_refused_with_the_reason() {
        let uprights = |feet: serde_json::Value, radii: serde_json::Value, heights: serde_json::Value| {
            Collider::from_json(&json!({"uprights": {"feet": feet, "radii": radii, "heights": heights}}))
        };
        assert!(uprights(json!([0, 0, 0]), json!([0.5]), json!([2])).is_ok());
        assert!(uprights(json!([]), json!([]), json!([])).is_err(), "at least one");
        assert!(uprights(json!([0, 0, 0, 1, 1, 1]), json!([0.5]), json!([2, 2])).is_err_and(|e| e.contains("radii")), "a radius for each");
        assert!(uprights(json!([0, 0]), json!([0.5]), json!([2])).is_err_and(|e| e.contains("3 numbers")));
        assert!(uprights(json!([0, 0, 0]), json!([0]), json!([2])).is_err_and(|e| e.contains("above 0")));
        assert!(uprights(json!([0, 0, 0]), json!([0.5]), json!([-1])).is_err_and(|e| e.contains("above 0")));
        assert!(uprights(json!([0, 1.0e7, 0]), json!([0.5]), json!([2])).is_err_and(|e| e.contains("foot")));
        assert!(uprights(json!([0, 0, "x"]), json!([0.5]), json!([2])).is_err());
        let many = MAX_UPRIGHTS + 1;
        assert!(uprights(json!(vec![0; many * 3]), json!(vec![1; many]), json!(vec![1; many])).is_err_and(|e| e.contains("at most")));
        assert!(Collider::from_json(&json!({"uprights": {"feet": [0, 0, 0], "radii": [1], "heights": [1], "tilt": 1}})).is_err());
    }
}
