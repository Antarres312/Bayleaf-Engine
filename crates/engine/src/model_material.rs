//! `scene.mesh.materialGraph`: a model's own material as a material graph to edit further. Its
//! images are written as PNG files beside the model (those inside a `.glb` have no file of their
//! own), the ones that hold plain numbers with import settings that say so. What a material graph
//! cannot do yet is named in the result, not dropped in silence.

use std::path::{Path, PathBuf};

use bayleaf_core::StableId;
use bayleaf_graph::{Graph, GraphError, Link, PinRef};
use bayleaf_render::assets::{AlphaMode, Image, ModelMaterial};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::import::{free_path, relative};
use crate::{CommandError, Session, parse};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    id: StableId,
    #[serde(default)]
    part: usize,
}

pub(crate) fn mesh_material_graph(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: Params = parse(params)?;
    let mut mesh = session.scene.component(p.id, "mesh").map_err(|_| CommandError::BadParams("the object has no mesh".to_owned()))?;
    let named = mesh["model"].as_str().unwrap_or_default().to_owned();
    if named.is_empty() {
        return Err(CommandError::BadParams("the object's mesh draws no model".to_owned()));
    }
    let model = session.allowed(&session.script_dir().join(&named), Access::Read)?;
    let data = bayleaf_render::assets::load_model(&model).map_err(|e| CommandError::Said(crate::msg!("{e}", e = e)))?;
    let parts = data.parts.len();
    let own = data
        .parts
        .get(p.part)
        .ok_or_else(|| CommandError::BadParams(format!("the model has {parts} parts; part {} is not one of them", p.part)))?
        .material
        .clone()
        .ok_or_else(|| CommandError::Said(crate::msg!("that part of the model has no material of its own")))?;
    let folder = model.parent().unwrap_or(Path::new(".")).to_path_buf();
    let stem = model.file_stem().map_or_else(|| "Model".to_owned(), |s| s.to_string_lossy().into_owned());
    let stem = if parts > 1 { format!("{stem} part {}", p.part + 1) } else { stem };

    let mut written: Vec<PathBuf> = Vec::new();
    let mut images = Images::default();
    let result = (|| {
        if let Some(image) = &own.image {
            images.base = Some(write_image(session, (&folder, &stem), image, "base colour", &mut written)?);
        }
        if let Some(image) = &own.metal_roughness {
            images.metal_roughness = Some(write_image(session, (&folder, &stem), image, "metallic roughness", &mut written)?);
        }
        if let Some(image) = &own.emissive_image {
            images.emission = Some(write_image(session, (&folder, &stem), image, "emission", &mut written)?);
        }
        let (graph, left_out) = material_graph(&own, &images).map_err(|e| CommandError::Said(crate::msg!("cannot make the material: {e}", e = e)))?;
        let material = session.allowed(&free_path(&folder, &stem, Some(bayleaf_render::material::CATALOG.extension))?, Access::Write)?;
        std::fs::write(&material, graph.to_json())
            .map_err(|e| CommandError::Said(crate::msg!("cannot write {material}: {e}", material = material.display(), e = e)))?;
        written.push(material.clone());
        let material_named = relative(session, &material);
        mesh["material"] = json!(material_named);
        session.scene.set_component(p.id, "mesh", mesh.clone())?;
        if !left_out.is_empty() {
            // Said where the editor shows it too: the graph looks different from the model.
            session.say(crate::Level::Info, crate::msg!("{material}: the graph leaves out {what}", material = material_named, what = left_out.join("; ")));
        }
        let images: Vec<String> = [&images.base, &images.metal_roughness, &images.emission].into_iter().flatten().cloned().collect();
        Ok(json!({ "material": material_named, "images": images, "leftOut": left_out }))
    })();
    // Nothing is left behind when a step fails.
    if result.is_err() {
        for path in &written {
            let _ = std::fs::remove_file(path);
        }
    }
    result
}

/// `image` as a PNG file of the project beside the model (`at`: its folder and name), with import
/// settings saying it holds plain numbers when it does; returns its name as scenes give it.
fn write_image(session: &Session, at: (&Path, &str), image: &Image, what: &str, written: &mut Vec<PathBuf>) -> Result<String, CommandError> {
    use bayleaf_render::assets::import;
    let (folder, stem) = at;
    let path = session.allowed(&free_path(folder, &format!("{stem} {what}"), Some("png"))?, Access::Write)?;
    bayleaf_render::Image { width: image.width, height: image.height, pixels: image.rgba.clone() }
        .write_png(&path)
        .map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))?;
    written.push(path.clone());
    if image.data {
        let settings = import::ImportSettings {
            format: import::FORMAT.to_owned(),
            version: import::VERSION,
            model: None,
            image: Some(import::ImageImport { color_space: import::ColorSpace::Data, ..Default::default() }),
            sound: None,
            font: None,
            plugin: None,
        };
        let settings_path = session.allowed(&import::settings_path(&path), Access::Write)?;
        std::fs::write(&settings_path, settings.to_text())
            .map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = settings_path.display(), e = e)))?;
        written.push(settings_path);
    }
    Ok(relative(session, &path))
}

/// The images a material graph reads, as scenes name them.
#[derive(Default)]
struct Images {
    base: Option<String>,
    metal_roughness: Option<String>,
    emission: Option<String>,
}

/// `own` as a material graph reading `images`, and what of it the graph leaves out.
fn material_graph(own: &ModelMaterial, images: &Images) -> Result<(Graph, Vec<String>), GraphError> {
    let catalog = &bayleaf_render::material::CATALOG;
    let mut graph = Graph::new(catalog);
    let output = graph.nodes.iter().find(|n| n.kind == "output").map(|n| n.id).ok_or_else(|| GraphError::Format("the material has no output".to_owned()))?;
    let mut left_out = Vec::new();
    let add = |graph: &mut Graph, kind: &str, at: [f32; 2], values: &[(&str, Value)]| -> Result<u32, GraphError> {
        let id = graph.add_node(catalog, kind, at)?;
        for (name, value) in values {
            graph.set_value(catalog, id, name, value.clone())?;
        }
        Ok(id)
    };
    let link =
        |graph: &mut Graph, from: (u32, &str), to: (u32, &str)| graph.connect(catalog, Link { from: PinRef::new(from.0, from.1), to: PinRef::new(to.0, to.1) });

    // The texture coordinates, moved, turned and scaled as the file says.
    let uv = match own.uv_transform.filter(|t| t.set == 0) {
        Some(t) => {
            let (c, s) = (t.rotation.cos(), t.rotation.sin());
            let source = add(&mut graph, "uv", [-760.0, 200.0], &[])?;
            let split = add(&mut graph, "split", [-640.0, 200.0], &[])?;
            link(&mut graph, (source, "uv"), (split, "vector"))?;
            // u' = c·sx·u − s·sy·v + ox, v' = s·sx·u + c·sy·v + oy.
            let axis = |graph: &mut Graph, row: f32, along_u: f32, along_v: f32, offset: f32| -> Result<u32, GraphError> {
                let from_u = add(graph, "multiply", [-520.0, row], &[("b", json!(along_u))])?;
                link(graph, (split, "x"), (from_u, "a"))?;
                let from_v = add(graph, "multiply", [-520.0, row + 60.0], &[("b", json!(along_v))])?;
                link(graph, (split, "y"), (from_v, "a"))?;
                let sum = add(graph, "add", [-400.0, row], &[])?;
                link(graph, (from_u, "result"), (sum, "a"))?;
                link(graph, (from_v, "result"), (sum, "b"))?;
                let moved = add(graph, "add", [-280.0, row], &[("b", json!(offset))])?;
                link(graph, (sum, "result"), (moved, "a"))?;
                Ok(moved)
            };
            let u = axis(&mut graph, 140.0, c * t.scale[0], -s * t.scale[1], t.offset[0])?;
            let v = axis(&mut graph, 260.0, s * t.scale[0], c * t.scale[1], t.offset[1])?;
            let vector = add(&mut graph, "vector", [-160.0, 200.0], &[])?;
            link(&mut graph, (u, "result"), (vector, "x"))?;
            link(&mut graph, (v, "result"), (vector, "y"))?;
            Some(vector)
        }
        None => None,
    };
    if own.uv_transform.is_some_and(|t| t.set != 0) {
        left_out.push("the moved second texture coordinates (its images read them unmoved)".to_owned());
    }
    if own.second_uvs != 0 {
        left_out.push("the second texture coordinates (its images read the first)".to_owned());
    }
    let image = |graph: &mut Graph, path: &str, row: f32| -> Result<u32, GraphError> {
        let node = add(graph, "texture", [-40.0, row], &[("image", json!(path))])?;
        if let Some(uv) = uv {
            link(graph, (uv, "vector"), (node, "uv"))?;
        }
        Ok(node)
    };

    // Base colour: the object's colour (with the model's vertex colours) times the material's,
    // times its image.
    let object = add(&mut graph, "objectColor", [-40.0, -120.0], &[])?;
    let [r, g, b, a] = own.base_color;
    let factor = add(&mut graph, "color", [-40.0, -40.0], &[("color", json!([r, g, b]))])?;
    let tinted = add(&mut graph, "multiply", [120.0, -100.0], &[])?;
    link(&mut graph, (object, "color"), (tinted, "a"))?;
    link(&mut graph, (factor, "color"), (tinted, "b"))?;
    let mut base = (tinted, "result");
    let base_image = match &images.base {
        Some(path) => {
            let node = image(&mut graph, path, 40.0)?;
            let times = add(&mut graph, "multiply", [240.0, -40.0], &[])?;
            link(&mut graph, base, (times, "a"))?;
            link(&mut graph, (node, "color"), (times, "b"))?;
            base = (times, "result");
            Some(node)
        }
        None => None,
    };
    link(&mut graph, base, (output, "baseColor"))?;

    // Opacity: blended, or cut out, by the object's, the material's and the image's alpha.
    if own.alpha != AlphaMode::Opaque {
        let alpha = add(&mut graph, "multiply", [120.0, 120.0], &[("b", json!(a))])?;
        link(&mut graph, (object, "alpha"), (alpha, "a"))?;
        let mut opacity = (alpha, "result");
        if let Some(node) = base_image {
            let times = add(&mut graph, "multiply", [240.0, 120.0], &[])?;
            link(&mut graph, opacity, (times, "a"))?;
            link(&mut graph, (node, "alpha"), (times, "b"))?;
            opacity = (times, "result");
        }
        if let AlphaMode::Mask(cutoff) = own.alpha {
            let cut = add(&mut graph, "step", [300.0, 160.0], &[("edge", json!(cutoff))])?;
            link(&mut graph, opacity, (cut, "value"))?;
            opacity = (cut, "result");
            left_out.push("cutting out by alpha (the graph blends where alpha is below the cutoff instead)".to_owned());
        }
        link(&mut graph, opacity, (output, "opacity"))?;
    }

    // Metallic and roughness: the numbers, times the image's blue and green.
    match &images.metal_roughness {
        Some(path) => {
            let node = image(&mut graph, path, 200.0)?;
            let split = add(&mut graph, "split", [120.0, 220.0], &[])?;
            link(&mut graph, (node, "color"), (split, "vector"))?;
            let metallic = add(&mut graph, "multiply", [240.0, 200.0], &[("b", json!(own.metallic))])?;
            link(&mut graph, (split, "z"), (metallic, "a"))?;
            link(&mut graph, (metallic, "result"), (output, "metallic"))?;
            let roughness = add(&mut graph, "multiply", [240.0, 260.0], &[("b", json!(own.roughness))])?;
            link(&mut graph, (split, "y"), (roughness, "a"))?;
            link(&mut graph, (roughness, "result"), (output, "roughness"))?;
        }
        None => {
            graph.set_value(catalog, output, "metallic", json!(own.metallic))?;
            graph.set_value(catalog, output, "roughness", json!(own.roughness))?;
        }
    }

    // Light given off: a colour of 0 to 1 times its strength, times its image.
    let strongest = own.emissive.iter().copied().fold(0.0f32, f32::max);
    if strongest > 0.0 {
        let colour = add(&mut graph, "color", [-40.0, 320.0], &[("color", json!(own.emissive.map(|c| c / strongest.max(1.0))))])?;
        let mut glow = (colour, "color");
        if strongest > 1.0 {
            let stronger = add(&mut graph, "multiply", [120.0, 320.0], &[("b", json!(strongest))])?;
            link(&mut graph, glow, (stronger, "a"))?;
            glow = (stronger, "result");
        }
        if let Some(path) = &images.emission {
            let node = image(&mut graph, path, 400.0)?;
            let times = add(&mut graph, "multiply", [240.0, 360.0], &[])?;
            link(&mut graph, glow, (times, "a"))?;
            link(&mut graph, (node, "color"), (times, "b"))?;
            glow = (times, "result");
        }
        link(&mut graph, glow, (output, "emissive"))?;
    }

    if own.normal.is_some() {
        left_out.push("the normal map".to_owned());
    }
    if own.occlusion.is_some() {
        left_out.push("the occlusion image".to_owned());
    }
    if !own.double_sided {
        left_out.push("hiding back faces (both sides show)".to_owned());
    }
    if own.unlit {
        left_out.push("being unlit (the graph is lit)".to_owned());
    }
    Ok((graph, left_out))
}
